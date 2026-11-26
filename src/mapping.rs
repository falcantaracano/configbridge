//! Counterpart of SmallRye Config 3.17.2 `@ConfigMapping`: Rust types (normally generated with
//! `#[derive(ConfigMapping)]`) that are filled from the configuration.
//!
//! Semantics ported from `ConfigMappingContext` / `SmallRyeConfig.buildMappings`:
//! - all errors are accumulated (it does not stop at the first one) and returned together;
//! - `validate-unknown` (enabled by default): a property under a registered prefix that no field
//!   has consumed is an error (SRCFG00050); those that win from the environment are ignored;
//! - `@WithDefault` values are registered as a default values source (minimum ordinal), so they
//!   also count as present property names;
//! - mapping maps never use the legacy `k=v;k2=v2` format and are empty when there are no keys;
//! - `Option<Group>` is only created if some existing property matches a property of the group.

use std::any::{Any, TypeId};
use std::collections::{BTreeMap, BTreeSet};

use crate::collections::unindexed;
use crate::config::Config;
use crate::convert::FromConfig;
use crate::error::ConfigError;
use crate::property_name::property_name_equals;
use crate::source::SourceKind;

/// Property that enables or disables the validation of unknown properties.
pub const VALIDATE_UNKNOWN_KEY: &str = "smallrye.config.mapping.validate-unknown";

/// A group of properties (root of a mapping or nested group).
pub trait ConfigGroup: Sized {
    /// Builds the group at `path` (the prefix already includes the full path). `None` if some field
    /// failed (the problem is recorded in the context).
    fn load(ctx: &mut MappingContext<'_>, path: &str) -> Option<Self>;

    /// Name patterns of all the group properties (with `*` for map keys and `[*]` for indexes),
    /// relative to `prefix`.
    fn mapped_properties(prefix: &str, out: &mut Vec<String>);

    /// Default values (`@WithDefault`) with their full name, relative to `prefix`.
    fn default_values(prefix: &str, out: &mut Vec<(String, String)>);
}

/// Root group that can be registered with `ConfigBuilder::with_mapping`.
pub trait ConfigMapping: ConfigGroup + Send + Sync + 'static {
    /// Default prefix (`@ConfigMapping(prefix = ...)`).
    const PREFIX: &'static str;
}

/// Joins prefix and name with a dot; either of them may be empty (`@WithParentName`).
pub fn join(prefix: &str, name: &str) -> String {
    match (prefix.is_empty(), name.is_empty()) {
        (true, _) => name.to_string(),
        (_, true) => prefix.to_string(),
        _ => format!("{prefix}.{name}"),
    }
}

/// Path of the elements of a map under `prefix` (`prefix.*`, or `*` if the prefix is empty).
#[doc(hidden)]
pub fn map_path(prefix: &str) -> String {
    if prefix.is_empty() {
        "*".to_string()
    } else {
        format!("{prefix}.*")
    }
}

/// State of a mappings construction.
pub struct MappingContext<'a> {
    config: &'a Config,
    used: BTreeSet<String>,
    problems: Vec<String>,
}

impl<'a> MappingContext<'a> {
    pub(crate) fn new(config: &'a Config) -> Self {
        MappingContext {
            config,
            used: BTreeSet::new(),
            problems: Vec::new(),
        }
    }

    pub fn config(&self) -> &Config {
        self.config
    }

    pub fn problem(&mut self, message: impl Into<String>) {
        self.problems.push(message.into());
    }

    fn rec<T>(&mut self, r: Result<T, ConfigError>) -> Option<T> {
        match r {
            Ok(v) => Some(v),
            Err(e) => {
                self.problems.push(e.to_string());
                None
            }
        }
    }

    // ---- leaves -----------------------------------------------------------------------------

    /// Required `T` (`getValue`), with an optional `@WithDefault`. The default is applied here (and
    /// not only through the default values source) so that it also works under map keys.
    pub fn leaf<T: FromConfig>(&mut self, name: &str, default: Option<&str>) -> Option<T> {
        self.used.insert(name.to_string());
        let r = match default {
            Some(d) => self.config.get_with_default::<T>(name, d),
            None => self.config.get::<T>(name),
        };
        self.rec(r)
    }

    /// `Optional<T>` (`getOptionalValue`).
    pub fn opt_leaf<T: FromConfig>(
        &mut self,
        name: &str,
        default: Option<&str>,
    ) -> Option<Option<T>> {
        self.used.insert(name.to_string());
        let r = match default {
            Some(d) => self.config.get_optional_with_default::<T>(name, d),
            None => self.config.get_optional::<T>(name),
        };
        self.rec(r)
    }

    /// Required `List<T>`: comma form or indexed form.
    pub fn leaf_list<T: FromConfig>(
        &mut self,
        name: &str,
        default: Option<&str>,
    ) -> Option<Vec<T>> {
        self.mark_list(name);
        let r = match default {
            Some(d) => self.config.get_values_with_default::<T>(name, d),
            None => self.config.get_values::<T>(name),
        };
        self.rec(r)
    }

    /// `Optional<List<T>>`: empty if missing (or the list has no items).
    pub fn opt_leaf_list<T: FromConfig>(
        &mut self,
        name: &str,
        default: Option<&str>,
    ) -> Option<Option<Vec<T>>> {
        self.mark_list(name);
        let r = match default {
            Some(d) => self.config.get_values_with_default::<T>(name, d),
            None => self.config.get_values::<T>(name),
        };
        let r = match r {
            Ok(v) => Ok(Some(v)),
            Err(ConfigError::Missing(n)) if n == name => Ok(None),
            Err(e) => Err(e),
        };
        self.rec(r)
    }

    fn mark_list(&mut self, name: &str) {
        self.used.insert(name.to_string());
        let idx = self.config.indexed_properties(name);
        self.used.extend(idx);
    }

    /// `Map<K, V>` of leaves: keys = first segment under `name`; empty if there are no keys.
    pub fn leaf_map<K, V>(&mut self, name: &str) -> Option<BTreeMap<K, V>>
    where
        K: FromConfig + Ord,
        V: FromConfig,
    {
        let keys = self.config.map_keys(name);
        self.used.insert(name.to_string());
        self.used.extend(keys.values().cloned());
        let mut out = BTreeMap::new();
        let mut ok = true;
        for (k, prop) in keys {
            let key = self.convert_key::<K>(name, &k);
            let value = self.config.get::<V>(&prop);
            let value = self.rec(value);
            match (key, value) {
                (Some(k), Some(v)) => {
                    out.insert(k, v);
                }
                _ => ok = false,
            }
        }
        ok.then_some(out)
    }

    /// `Map<K, List<V>>` of leaves.
    pub fn leaf_map_list<K, V>(&mut self, name: &str) -> Option<BTreeMap<K, Vec<V>>>
    where
        K: FromConfig + Ord,
        V: FromConfig,
    {
        let keys = self.config.map_indexed_keys(name);
        self.used.insert(name.to_string());
        self.used.extend(keys.values().cloned());
        self.used.extend(self.config.map_keys(name).into_values());
        let mut out = BTreeMap::new();
        let mut ok = true;
        for (k, prop) in keys {
            let key = self.convert_key::<K>(name, &k);
            self.mark_list(&prop);
            let value = self.config.get_values::<V>(&prop);
            let value = self.rec(value);
            match (key, value) {
                (Some(k), Some(v)) => {
                    out.insert(k, v);
                }
                _ => ok = false,
            }
        }
        ok.then_some(out)
    }

    fn convert_key<K: FromConfig>(&mut self, name: &str, key: &str) -> Option<K> {
        match K::from_config(key) {
            Ok(k) => Some(k),
            Err(reason) => {
                self.problems.push(format!(
                    "could not convert key '{key}' of '{name}' to {}: {reason}",
                    K::TYPE_NAME
                ));
                None
            }
        }
    }

    // ---- groups -----------------------------------------------------------------------------

    pub fn group<G: ConfigGroup>(&mut self, path: &str) -> Option<G> {
        G::load(self, path)
    }

    /// `Optional<G>`: the group only exists if some present property matches one of the group.
    pub fn opt_group<G: ConfigGroup>(&mut self, path: &str) -> Option<Option<G>> {
        if self.create_required::<G>(path) {
            G::load(self, path).map(Some)
        } else {
            Some(None)
        }
    }

    /// `List<G>`: one element for each present index (`path[0]`, `path[1]`...).
    pub fn group_list<G: ConfigGroup>(&mut self, path: &str) -> Option<Vec<G>> {
        let mut out = Vec::new();
        let mut ok = true;
        for index in self.config.indexed_properties_indexes(path) {
            match G::load(self, &format!("{path}[{index}]")) {
                Some(g) => out.push(g),
                None => ok = false,
            }
        }
        ok.then_some(out)
    }

    /// `Map<K, G>`: one key for each distinct first segment under `path`.
    pub fn group_map<K, G>(&mut self, path: &str) -> Option<BTreeMap<K, G>>
    where
        K: FromConfig + Ord,
        G: ConfigGroup,
    {
        let mut keys: BTreeMap<String, String> = BTreeMap::new();
        for prop in self.config.property_names() {
            if prop.len() > path.len() + 1
                && (path.is_empty() || prop.as_bytes()[path.len()] == b'.')
                && prop.starts_with(path)
            {
                let un = unindexed(&prop);
                let start = if path.is_empty() { 0 } else { path.len() + 1 };
                if un.len() < start {
                    continue;
                }
                let (segment, end) = first_segment(un, start);
                keys.entry(unindexed(&segment).to_string())
                    .or_insert_with(|| unindexed(&prop[..end]).to_string());
            }
        }
        let mut out = BTreeMap::new();
        let mut ok = true;
        for (k, key_path) in keys {
            let key = self.convert_key::<K>(path, &k);
            let group = G::load(self, &key_path);
            match (key, group) {
                (Some(k), Some(g)) => {
                    out.insert(k, g);
                }
                _ => ok = false,
            }
        }
        ok.then_some(out)
    }

    /// `ConfigMappingContext.createRequired`.
    fn create_required<G: ConfigGroup>(&self, path: &str) -> bool {
        let mut candidates = Vec::new();
        for name in self.config.property_names() {
            if name.starts_with(path) {
                let candidate = if name.len() > path.len() && name.as_bytes()[path.len()] == b'.' {
                    name[path.len() + 1..].to_string()
                } else {
                    name[path.len()..].to_string()
                };
                candidates.push(candidate);
            }
        }
        if candidates.is_empty() {
            return false;
        }
        let mut mapped = Vec::new();
        G::mapped_properties("", &mut mapped);
        mapped
            .iter()
            .any(|m| candidates.iter().any(|c| property_name_equals(c, m)))
    }

    pub(crate) fn into_problems(self) -> (BTreeSet<String>, Vec<String>) {
        (self.used, self.problems)
    }
}

/// First segment of `name` starting at `start` (honors quotes and `\`): returns the segment without
/// quotes and the position of the `.` (or of the end) that terminates it.
fn first_segment(name: &str, start: usize) -> (String, usize) {
    let mut seg = String::new();
    let mut quoted = false;
    let mut escaped = false;
    for (off, ch) in name[start..].char_indices() {
        if escaped {
            seg.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            quoted = !quoted;
        } else if ch == '.' && !quoted {
            return (seg, start + off);
        } else {
            seg.push(ch);
        }
    }
    (seg, name.len())
}

fn is_property_in_root(property: &str, root: &str) -> bool {
    if property == root {
        return true;
    }
    if property.len() <= root.len() {
        return false;
    }
    let c = property.as_bytes()[root.len()];
    (c == b'.' || c == b'[') && property.starts_with(root)
}

/// A pending registration of `ConfigBuilder::with_mapping`.
pub(crate) struct MappingReg {
    pub type_id: TypeId,
    pub prefix: String,
    pub defaults: Vec<(String, String)>,
    pub load: fn(&mut MappingContext<'_>, &str) -> Option<Box<dyn Any + Send + Sync>>,
}

impl MappingReg {
    pub(crate) fn new<T: ConfigMapping>(prefix: &str) -> Self {
        let mut defaults = Vec::new();
        T::default_values(prefix, &mut defaults);
        MappingReg {
            type_id: TypeId::of::<T>(),
            prefix: prefix.to_string(),
            defaults,
            load: |ctx, path| T::load(ctx, path).map(|v| Box::new(v) as Box<dyn Any + Send + Sync>),
        }
    }
}

pub(crate) type Built = std::collections::HashMap<(TypeId, String), Box<dyn Any + Send + Sync>>;

/// `SmallRyeConfig.buildMappings`.
pub(crate) fn build_mappings(config: &Config, regs: &[MappingReg]) -> Result<Built, ConfigError> {
    let mut ctx = MappingContext::new(config);
    let mut built = Built::new();
    for reg in regs {
        if let Some(obj) = (reg.load)(&mut ctx, &reg.prefix) {
            built.insert((reg.type_id, reg.prefix.clone()), obj);
        }
    }

    let validate = config
        .get_optional::<bool>(VALIDATE_UNKNOWN_KEY)
        .ok()
        .flatten()
        .unwrap_or(true);
    let (used, mut problems) = ctx.into_problems();
    if validate {
        let mut prefixes: BTreeSet<&str> = regs.iter().map(|r| r.prefix.as_str()).collect();
        if prefixes.contains("") {
            prefixes.clear();
        }
        for name in config.property_names() {
            if used.contains(&name) {
                continue;
            }
            for prefix in &prefixes {
                if is_property_in_root(&name, prefix) {
                    let cv = config.config_value(&name).ok().flatten();
                    let from_env = cv.as_ref().is_some_and(|cv| {
                        config
                            .sources()
                            .iter()
                            .any(|s| s.name() == cv.source_name && s.kind() == SourceKind::Env)
                    });
                    if from_env {
                        continue;
                    }
                    let location = cv.map(|c| c.source_name).unwrap_or_default();
                    problems.push(format!(
                        "SRCFG00050: {name} in {location} does not map to any root"
                    ));
                }
            }
        }
    }
    if problems.is_empty() {
        Ok(built)
    } else {
        Err(ConfigError::Mapping(problems))
    }
}
