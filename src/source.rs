use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use crate::error::ConfigError;
use crate::properties;

/// Name of the property that overrides the ordinal of the source itself.
pub const CONFIG_ORDINAL_KEY: &str = "config_ordinal";

/// Default ordinals (documented in SmallRye Config 3.17.2 and in the Quarkus guide).
pub const ORDINAL_SYSTEM_PROPERTIES: i32 = 400;
pub const ORDINAL_ENV: i32 = 300;
pub const ORDINAL_DOT_ENV: i32 = 295;
pub const ORDINAL_CONFIG_DIR_APPLICATION_PROPERTIES: i32 = 260;
pub const ORDINAL_APPLICATION_PROPERTIES: i32 = 250;
pub const ORDINAL_MICROPROFILE_CONFIG: i32 = 100;

/// How names are looked up in the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// Exact name lookup (system properties, `.properties` files).
    Map,
    /// Environment variables (and `.env`): the name conversion rules apply.
    Env,
}

/// Replaces every character that is not alphanumeric or `_` with `_`.
fn replace_non_alnum(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// The three environment variable names looked up for a property, in this order: exact, with `_`
/// for every non alphanumeric character, and the latter in upper case.
///
/// `foo."bar".baz` -> `FOO__BAR__BAZ`, `foo.bar-baz` -> `FOO_BAR_BAZ`,
/// `foo.bar[0].baz` -> `FOO_BAR_0__BAZ`.
pub fn env_names(name: &str) -> [String; 3] {
    let replaced = replace_non_alnum(name);
    let upper = replaced.to_ascii_uppercase();
    [name.to_string(), replaced, upper]
}

/// Source whose content is not a fixed map but is queried by name (e.g. a remote secret store with
/// a cache). Like SmallRye's `ConfigSource.getValue`: it is not enumerable.
///
/// If the query fails, the implementation calls [`report_lookup_error`] and returns `None`; the
/// error comes out of the `Result` of the read that triggered the query (`Config::get` and friends).
pub trait DynamicSource: Send + Sync + std::fmt::Debug {
    fn get(&self, name: &str) -> Option<String>;
}

thread_local! {
    static LOOKUP_ERROR: RefCell<Option<ConfigError>> = const { RefCell::new(None) };
}

/// For [`DynamicSource`] implementations: records the error of the query in progress (the first one
/// that happens wins).
pub fn report_lookup_error(e: ConfigError) {
    LOOKUP_ERROR.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = Some(e);
        }
    });
}

pub(crate) fn take_lookup_error() -> Option<ConfigError> {
    LOOKUP_ERROR.with(|slot| slot.borrow_mut().take())
}

#[derive(Debug, Clone)]
pub struct ConfigSource {
    name: String,
    ordinal: i32,
    kind: SourceKind,
    props: BTreeMap<String, String>,
    dynamic: Option<Arc<dyn DynamicSource>>,
    /// Tie break at equal ordinal: (load position, sub-position). Lower = higher priority.
    pub(crate) order: (usize, i32),
}

impl ConfigSource {
    /// Creates a source. If it contains `config_ordinal` (in environment and `.env` also
    /// `CONFIG_ORDINAL`), that value replaces `default_ordinal` (it only affects this source).
    /// Verified against SmallRye: it is read in every kind of source, system and environment included.
    pub fn new(
        name: impl Into<String>,
        default_ordinal: i32,
        kind: SourceKind,
        props: BTreeMap<String, String>,
    ) -> Result<Self, ConfigError> {
        let name = name.into();
        let ordinal = Self::ordinal_from(&name, default_ordinal, kind, &props)?;
        Ok(ConfigSource {
            name,
            ordinal,
            kind,
            props,
            dynamic: None,
            order: (0, 0),
        })
    }

    fn ordinal_from(
        name: &str,
        default_ordinal: i32,
        kind: SourceKind,
        props: &BTreeMap<String, String>,
    ) -> Result<i32, ConfigError> {
        let found = match kind {
            SourceKind::Map => props.get(CONFIG_ORDINAL_KEY),
            SourceKind::Env => props
                .get(CONFIG_ORDINAL_KEY)
                .or_else(|| props.get("CONFIG_ORDINAL")),
        };
        match found {
            Some(v) => v.trim().parse::<i32>().map_err(|e| ConfigError::Parse {
                origin: name.to_string(),
                line: 0,
                reason: format!("invalid config_ordinal '{v}': {e}"),
            }),
            None => Ok(default_ordinal),
        }
    }

    /// System properties source (`-Dkey=value`), ordinal 400 (or `config_ordinal`).
    pub fn system_properties<I, K, V>(pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        let props: BTreeMap<String, String> = pairs
            .into_iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect();
        let ordinal = Self::ordinal_from(
            "SysPropConfigSource",
            ORDINAL_SYSTEM_PROPERTIES,
            SourceKind::Map,
            &props,
        )
        .unwrap_or(ORDINAL_SYSTEM_PROPERTIES);
        ConfigSource {
            name: "SysPropConfigSource".into(),
            ordinal,
            kind: SourceKind::Map,
            props,
            dynamic: None,
            order: (0, 0),
        }
    }

    /// Environment variables source, ordinal 300 (or `config_ordinal` / `CONFIG_ORDINAL`).
    pub fn env<I, K, V>(pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        let props: BTreeMap<String, String> = pairs
            .into_iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect();
        let ordinal = Self::ordinal_from("EnvConfigSource", ORDINAL_ENV, SourceKind::Env, &props)
            .unwrap_or(ORDINAL_ENV);
        ConfigSource {
            name: "EnvConfigSource".into(),
            ordinal,
            kind: SourceKind::Env,
            props,
            dynamic: None,
            order: (0, 0),
        }
    }

    /// Parses text in `.properties` format.
    pub fn from_properties_str(
        name: impl Into<String>,
        default_ordinal: i32,
        kind: SourceKind,
        text: &str,
    ) -> Result<Self, ConfigError> {
        let name = name.into();
        let props: BTreeMap<String, String> = properties::parse(text, &name)?.into_iter().collect();
        Self::new(name, default_ordinal, kind, props)
    }

    /// Reads a `.properties` file. Returns `Ok(None)` if the file does not exist.
    pub fn from_properties_file(
        path: &Path,
        default_ordinal: i32,
        kind: SourceKind,
    ) -> Result<Option<Self>, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                Self::from_properties_str(path.display().to_string(), default_ordinal, kind, &text)
                    .map(Some)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(ConfigError::Io {
                path: path.to_path_buf(),
                source: e,
            }),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn ordinal(&self) -> i32 {
        self.ordinal
    }

    pub fn kind(&self) -> SourceKind {
        self.kind
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> {
        self.props.keys().map(String::as_str)
    }

    /// Dynamic source (query by name, no enumeration) with the given ordinal.
    pub fn dynamic(
        name: impl Into<String>,
        ordinal: i32,
        source: impl DynamicSource + 'static,
    ) -> Self {
        ConfigSource {
            name: name.into(),
            ordinal,
            kind: SourceKind::Map,
            props: BTreeMap::new(),
            dynamic: Some(Arc::new(source)),
            order: (0, 0),
        }
    }

    pub(crate) fn get(&self, name: &str) -> Option<Cow<'_, str>> {
        if let Some(d) = &self.dynamic {
            return d.get(name).map(Cow::Owned);
        }
        match self.kind {
            SourceKind::Map => self.props.get(name).map(|v| Cow::Borrowed(v.as_str())),
            SourceKind::Env => {
                let [exact, replaced, upper] = env_names(name);
                self.props
                    .get(&exact)
                    .or_else(|| self.props.get(&replaced))
                    .or_else(|| self.props.get(&upper))
                    .map(|v| Cow::Borrowed(v.as_str()))
            }
        }
    }

    /// For `application-{profile}.properties` files: every key `k` becomes `%profile.k` (except
    /// those already starting with `%`).
    pub(crate) fn with_profile_prefix(mut self, profile: &str) -> Self {
        self.props = std::mem::take(&mut self.props)
            .into_iter()
            .map(|(k, v)| {
                if k.starts_with('%') {
                    (k, v)
                } else {
                    (format!("%{profile}.{k}"), v)
                }
            })
            .collect();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_names_as_documented() {
        assert_eq!(env_names("foo.\"bar\".baz")[2], "FOO__BAR__BAZ");
        assert_eq!(env_names("foo.bar.\"baz\"")[2], "FOO_BAR__BAZ_");
        assert_eq!(env_names("foo.bar-baz")[2], "FOO_BAR_BAZ");
        assert_eq!(env_names("foo.bar[0]")[2], "FOO_BAR_0_");
        assert_eq!(env_names("foo.bar[0].baz")[2], "FOO_BAR_0__BAZ");
        let n = env_names("foo.BAR.baz");
        assert_eq!(
            n,
            ["foo.BAR.baz", "foo_BAR_baz", "FOO_BAR_BAZ"].map(String::from)
        );
        // profile in an environment variable: %dev.quarkus.http.port -> _DEV_QUARKUS_HTTP_PORT
        assert_eq!(
            env_names("%dev.quarkus.http.port")[2],
            "_DEV_QUARKUS_HTTP_PORT"
        );
    }
}
