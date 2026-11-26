//! Indexed properties (`a[0]`, `a[1].b`) and maps (`a.b.c` as `Map`), with the semantics of
//! `SmallRyeConfig` 3.17.2 (`getIndexedProperties`, `getValues(name, K, V)`, `getMapKeys`,
//! `getMapIndexedKeys`, `MapConverter`).
//!
//! Known and accepted differences with SmallRye:
//! - Only ASCII digits are recognized in indexes (Java accepts any Unicode digit).
//! - An index that overflows `i32` is ignored (Java throws `NumberFormatException` when enumerating).
//! - If two different names produce the same map key (`m."a"` and `m.a`), the last one in
//!   alphabetical order wins; in Java it depends on `HashSet` order (undefined).
//! - In the legacy format `key=` (empty value) Java stores `null`; here an empty string.
//! - With several nested properties under the same index (`a[0].x`, `a[0].y`) Java keeps one
//!   according to `HashSet` order; here the last in alphabetical order.
//! - Names that only exist as environment variables are not enumerated.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::config::Config;
use crate::convert::{FromConfig, split_values};
use crate::error::ConfigError;

const CONFIG_ORDINAL: &str = "config_ordinal";

/// `ProfileConfigSourceInterceptor.activeName`: removes the `%profile.` prefix if the profile is
/// active (or is a parent); otherwise the name is left as is.
pub(crate) fn active_name<'a>(name: &'a str, profiles: &[String]) -> &'a str {
    let Some(rest) = name.strip_prefix('%') else {
        return name;
    };
    let Some(dot) = rest.find('.') else {
        return name;
    };
    // Java: `name.indexOf('.', 1)`; commas only count before the first dot.
    let listed = &rest[..dot];
    if listed.split(',').any(|p| profiles.iter().any(|a| a == p)) {
        &rest[dot + 1..]
    } else {
        name
    }
}

fn is_numeric(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// `StringUtil.unindexed`: removes a numeric `[n]` suffix.
pub(crate) fn unindexed(name: &str) -> &str {
    if name.len() < 3 || !name.ends_with(']') {
        return name;
    }
    match name.rfind('[') {
        Some(begin) if is_numeric(&name[begin + 1..name.len() - 1]) => &name[..begin],
        _ => name,
    }
}

/// `StringUtil.unquoted(name, begin)`: removes double quotes if the text from `begin` starts and
/// ends with `"`.
pub(crate) fn unquoted(name: &str, begin: usize) -> &str {
    if name.len() < 2 || name.len() <= begin {
        return name;
    }
    let b = name.as_bytes();
    // Java throws StringIndexOutOfBounds if only one `"` remains (not verified); here it is returned as is.
    if b[begin] == b'"' && b[name.len() - 1] == b'"' && begin < name.len() - 1 {
        &name[begin + 1..name.len() - 1]
    } else {
        &name[begin..]
    }
}

/// Names → index → full name, like `PropertyNames.latest()`.
fn index_names(names: &BTreeSet<String>) -> HashMap<String, BTreeMap<i32, String>> {
    let mut indexed: HashMap<String, BTreeMap<i32, String>> = HashMap::new();
    for name in names {
        if !name.contains('[') {
            continue;
        }
        let b = name.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'[' {
                if let Some(rel) = name[i..].find(']') {
                    let end = i + rel;
                    if is_numeric(&name[i + 1..end]) {
                        if end == b.len() - 1 || (b[end + 1] == b'.' && end + 2 < b.len()) {
                            if let Ok(index) = name[i + 1..end].parse::<i32>() {
                                let slot = indexed.entry(name[..i].to_string()).or_default();
                                match slot.get(&index) {
                                    // The simple form `a[0]` is kept over `a[0].x`.
                                    Some(prev) if end == prev.len() - 1 => {}
                                    _ => {
                                        slot.insert(index, name.clone());
                                    }
                                }
                            }
                        }
                        i = end + 1;
                    }
                }
            }
            i += 1;
        }
    }
    indexed
}

/// `MapConverter` (legacy format `key=value;key2=value2`, with `\;` and `\=` escaped).
fn legacy_map(value: &str) -> Result<Vec<(String, String)>, String> {
    let bytes = value.as_bytes();
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut from = 0;
    while let Some(rel) = value[from..].find(';') {
        let idx = from + rel;
        // Java does `value.charAt(idx - 1)`: fails with `;` at position 0.
        if idx == 0 {
            return Err("index out of range (';' in the first position)".into());
        }
        if bytes[idx - 1] == b'\\' {
            cur.push_str(&value[from..=idx]);
        } else {
            cur.push_str(&value[from..idx]);
            lines.push(std::mem::take(&mut cur));
        }
        from = idx + 1;
    }
    cur.push_str(&value[from..]);
    if !cur.is_empty() {
        lines.push(cur);
    }

    let mut out = Vec::new();
    for raw in lines {
        let line = raw.replace("\\;", ";");
        let lb = line.as_bytes();
        let mut found = None;
        let mut from = 0;
        while let Some(rel) = line[from..].find('=') {
            let idx = from + rel;
            if idx == 0 {
                return Err("index out of range ('=' in the first position)".into());
            }
            if lb[idx - 1] == b'\\' {
                from = idx + 1;
                continue;
            }
            found = Some(idx);
            break;
        }
        let Some(idx) = found else {
            return Err(format!(
                "value '{value}' is not in the key=value map format"
            ));
        };
        let key = line[..idx].replace("\\=", "=");
        let key = unquoted(&key, 0).to_string();
        let val = line[idx + 1..].replace("\\=", "=");
        out.push((key, val));
    }
    Ok(out)
}

impl Config {
    /// Visible property names (like `SmallRyeConfig.getPropertyNames()`): those of the map-like
    /// sources with the active profile prefix already removed, without `config_ordinal`.
    pub fn property_names(&self) -> BTreeSet<String> {
        let chain = self.profile_chain();
        let mut names = BTreeSet::new();
        for s in self.sources() {
            if s.kind() == crate::source::SourceKind::Map {
                for k in s.keys() {
                    names.insert(active_name(k, chain).to_string());
                }
            }
        }
        names.remove(CONFIG_ORDINAL);
        names
    }

    /// `getIndexedProperties`: full names of the properties `name[0]`, `name[1]`, ... ordered by
    /// index.
    pub fn indexed_properties(&self, name: &str) -> Vec<String> {
        index_names(&self.property_names())
            .remove(name)
            .map(|m| m.into_values().collect())
            .unwrap_or_default()
    }

    /// `getIndexedPropertiesIndexes`.
    pub fn indexed_properties_indexes(&self, name: &str) -> Vec<i32> {
        index_names(&self.property_names())
            .remove(name)
            .map(|m| m.into_keys().collect())
            .unwrap_or_default()
    }

    /// Indexed values if they exist and win over the comma separated list (greater or equal
    /// ordinal, or the list does not exist). `None` if the comma form must be used.
    pub(crate) fn indexed_values<T: FromConfig>(
        &self,
        name: &str,
    ) -> Result<Option<Vec<T>>, ConfigError> {
        let props = self.indexed_properties(name);
        if props.is_empty() {
            return Ok(None);
        }
        let mut ordinal = i32::MIN;
        let mut out = Vec::with_capacity(props.len());
        for p in &props {
            let cv = match self.config_value(p)? {
                Some(cv) if !cv.value.is_empty() => cv,
                _ => return Err(ConfigError::Missing(p.clone())),
            };
            ordinal = ordinal.max(cv.source_ordinal);
            out.push(
                T::from_config(&cv.value).map_err(|reason| ConfigError::Convert {
                    name: p.clone(),
                    value: cv.value.clone(),
                    target: T::TYPE_NAME,
                    reason,
                })?,
            );
        }
        // An unresolved expression leaves the value null in SmallRye: the indexed form wins.
        let comma = self.config_value(name).ok().flatten();
        match comma {
            None => Ok(Some(out)),
            Some(c) if ordinal >= c.source_ordinal => Ok(Some(out)),
            Some(_) => Ok(None),
        }
    }

    /// `getMapKeys`: key (without prefix or quotes) → full property name.
    pub fn map_keys(&self, name: &str) -> BTreeMap<String, String> {
        self.map_keys_with(name, false)
    }

    /// `getMapIndexedKeys`: like `map_keys` but ignoring the `[n]` suffix.
    pub fn map_indexed_keys(&self, name: &str) -> BTreeMap<String, String> {
        self.map_keys_with(name, true)
    }

    fn map_keys_with(&self, name: &str, unindex: bool) -> BTreeMap<String, String> {
        let begin = if name.is_empty() { 0 } else { name.len() + 1 };
        let mut keys = BTreeMap::new();
        for prop in self.property_names() {
            if prop.len() > name.len() + 1
                && (name.is_empty() || prop.as_bytes()[name.len()] == b'.')
                && prop.starts_with(name)
            {
                let target = if unindex {
                    unindexed(&prop)
                } else {
                    prop.as_str()
                };
                let key = unquoted(target, begin).to_string();
                keys.insert(key, target.to_string());
            }
        }
        keys
    }

    /// `getValues(name, String.class, V.class)`: map with the properties under `name.`; if there is
    /// none, the value of `name` is read as `key=value;key2=value2`.
    pub fn get_map<T: FromConfig>(&self, name: &str) -> Result<BTreeMap<String, T>, ConfigError> {
        let keys = self.map_keys(name);
        if keys.is_empty() {
            let raw: String = self.get(name)?;
            let entries = legacy_map(&raw).map_err(|reason| ConfigError::Convert {
                name: name.to_string(),
                value: raw.clone(),
                target: "Map",
                reason,
            })?;
            if entries.is_empty() {
                return Err(ConfigError::Missing(name.to_string()));
            }
            let mut map = BTreeMap::new();
            for (k, v) in entries {
                let item = T::from_config(&v).map_err(|reason| ConfigError::Convert {
                    name: name.to_string(),
                    value: v.clone(),
                    target: T::TYPE_NAME,
                    reason,
                })?;
                map.insert(k, item);
            }
            return Ok(map);
        }
        let mut map = BTreeMap::new();
        for (key, prop) in keys {
            map.insert(key, self.get::<T>(&prop)?);
        }
        Ok(map)
    }

    /// `getValues(name, K, V, collectionFactory)`: map of lists (each value accepts the comma form
    /// or the indexed one).
    pub fn get_map_lists<T: FromConfig>(
        &self,
        name: &str,
    ) -> Result<BTreeMap<String, Vec<T>>, ConfigError> {
        let keys = self.map_indexed_keys(name);
        if keys.is_empty() {
            let raw: String = self.get(name)?;
            let entries = legacy_map(&raw).map_err(|reason| ConfigError::Convert {
                name: name.to_string(),
                value: raw.clone(),
                target: "Map",
                reason,
            })?;
            if entries.is_empty() {
                return Err(ConfigError::Missing(name.to_string()));
            }
            let mut map = BTreeMap::new();
            for (k, v) in entries {
                let mut list = Vec::new();
                for item in split_values(&v) {
                    list.push(
                        T::from_config(&item).map_err(|reason| ConfigError::Convert {
                            name: name.to_string(),
                            value: item.clone(),
                            target: T::TYPE_NAME,
                            reason,
                        })?,
                    );
                }
                if list.is_empty() {
                    return Err(ConfigError::Missing(name.to_string()));
                }
                map.insert(k, list);
            }
            return Ok(map);
        }
        let mut map = BTreeMap::new();
        for (key, prop) in keys {
            map.insert(key, self.get_values::<T>(&prop)?);
        }
        Ok(map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unindexed_and_unquoted() {
        assert_eq!(unindexed("a.b[12]"), "a.b");
        assert_eq!(unindexed("a.b[x]"), "a.b[x]");
        assert_eq!(unindexed("[1]"), "");
        assert_eq!(unquoted("m.\"a.b\"", 2), "a.b");
        assert_eq!(unquoted("m.\"a.b\".c", 2), "\"a.b\".c");
        assert_eq!(unquoted("m.x", 2), "x");
    }

    #[test]
    fn active_names() {
        let p = vec!["dev".to_string()];
        assert_eq!(active_name("%dev.a[0]", &p), "a[0]");
        assert_eq!(active_name("%prod.a[0]", &p), "%prod.a[0]");
        assert_eq!(active_name("%prod,dev.a", &p), "a");
        assert_eq!(active_name("%de.a", &p), "%de.a");
    }

    #[test]
    fn legacy() {
        let m = legacy_map("a=1;b=2").unwrap();
        assert_eq!(m, vec![("a".into(), "1".into()), ("b".into(), "2".into())]);
        let m = legacy_map("a\\=b=1\\;2;\"q\"=x").unwrap();
        assert_eq!(m[0], ("a=b".into(), "1;2".into()));
        assert_eq!(m[1], ("q".into(), "x".into()));
        assert!(legacy_map("noequals").is_err());
        assert!(legacy_map(";a=1").is_err());
    }
}
