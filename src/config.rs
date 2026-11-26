use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use crate::convert::{FromConfig, split_values};
use crate::error::ConfigError;
use crate::expression::{self, Node};
use crate::source::{
    ConfigSource, ORDINAL_APPLICATION_PROPERTIES, ORDINAL_CONFIG_DIR_APPLICATION_PROPERTIES,
    ORDINAL_DOT_ENV, ORDINAL_MICROPROFILE_CONFIG, SourceKind,
};

/// Property that activates profiles in Quarkus (comma separated list).
pub const QUARKUS_PROFILE_KEY: &str = "quarkus.profile";
/// Parent profile in Quarkus.
pub const QUARKUS_PROFILE_PARENT_KEY: &str = "quarkus.config.profile.parent";
/// Equivalent plain SmallRye names.
pub const SMALLRYE_PROFILE_KEY: &str = "smallrye.config.profile";
pub const SMALLRYE_PROFILE_PARENT_KEY: &str = "smallrye.config.profile.parent";
/// MicroProfile Config name of the profile (alias of `smallrye.config.profile`).
pub const MP_PROFILE_KEY: &str = "mp.config.profile";
/// Profile activated when none is given (in Quarkus it is the one used when building; Rust has no
/// build phase, so `prod` is used).
pub const DEFAULT_PROFILE: &str = "prod";

const MAX_EXPANSION_DEPTH: usize = 32;

/// Resolved value together with its origin (useful for operation and diagnostics).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigValue {
    pub name: String,
    pub value: String,
    pub source_name: String,
    pub source_ordinal: i32,
}

struct Found<'a> {
    value: std::borrow::Cow<'a, str>,
    ordinal: i32,
    source: &'a str,
    /// Position of the source (tie break at equal ordinal: lower = earlier = higher priority).
    order: (usize, i32),
}

impl Found<'_> {
    /// `true` if `self` beats `other` according to SmallRye's `ConfigValue.CONFIG_SOURCE_COMPARATOR`:
    /// higher ordinal and, at equal ordinal, earlier source (the same source does not win: it ties).
    fn beats(&self, other: &Found<'_>) -> bool {
        self.ordinal > other.ordinal || (self.ordinal == other.ordinal && self.order < other.order)
    }
}

struct MultiEntry {
    profiles: Vec<String>,
    source_idx: usize,
    key: String,
}

/// Immutable, already built configuration.
pub struct Config {
    /// Sorted by descending ordinal and, at equal ordinal, by load order.
    sources: Vec<ConfigSource>,
    /// Active profiles as they were listed (`common,dev`).
    active: Vec<String>,
    /// Profiles in lookup priority order (the first one wins): active ones in reverse order
    /// followed by the parents.
    chain: Vec<String>,
    /// `%a,b.name` keys indexed by `name`.
    multi: HashMap<String, Vec<MultiEntry>>,
    /// Built mappings (`ConfigBuilder::with_mapping`), by type and prefix.
    mappings: crate::mapping::Built,
    /// `${handler::value}` handlers by name.
    handlers: HashMap<String, std::sync::Arc<crate::secrets::Registered>>,
}

fn find_in<'a>(sources: &'a [ConfigSource], name: &str) -> Option<Found<'a>> {
    sources.iter().find_map(|s| {
        s.get(name).map(|value| Found {
            value,
            ordinal: s.ordinal(),
            source: s.name(),
            order: s.order,
        })
    })
}

fn split_profiles(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(String::from)
        .collect()
}

/// Looks up the first of several equivalent keys; if they exist in several sources the one with the
/// highest ordinal wins (like SmallRye's Relocate/Fallback interceptors: `quarkus.profile`,
/// `smallrye.config.profile` and `mp.config.profile` are the same property).
fn find_any<'a>(sources: &'a [ConfigSource], keys: &[String]) -> Option<Found<'a>> {
    let mut best: Option<Found<'a>> = None;
    for k in keys {
        if let Some(f) = find_in(sources, k) {
            if best.as_ref().map_or(true, |b| f.beats(b)) {
                best = Some(f);
            }
        }
    }
    best
}

fn resolve_profiles(
    sources: &[ConfigSource],
    profile_key: &str,
    parent_key: &str,
    default_profile: &str,
) -> (Vec<String>, Vec<String>) {
    let mut profile_keys = vec![profile_key.to_string()];
    for alias in [SMALLRYE_PROFILE_KEY, MP_PROFILE_KEY] {
        if !profile_keys.iter().any(|k| k == alias) {
            profile_keys.push(alias.to_string());
        }
    }
    let mut parent_keys = vec![parent_key.to_string()];
    if !parent_keys.iter().any(|k| k == SMALLRYE_PROFILE_PARENT_KEY) {
        parent_keys.push(SMALLRYE_PROFILE_PARENT_KEY.to_string());
    }

    let mut active = find_any(sources, &profile_keys)
        .map(|f| split_profiles(&f.value))
        .unwrap_or_default();
    if active.is_empty() {
        active = vec![default_profile.to_string()];
    }
    // With several profiles the last of the list wins.
    let mut chain: Vec<String> = active.iter().rev().cloned().collect();

    let push_unique = |chain: &mut Vec<String>, list: Vec<String>| {
        // Verified against SmallRye: with `p1,p2` the priority order is active, p2, p1.
        for p in list.into_iter().rev() {
            if !chain.contains(&p) {
                chain.push(p);
            }
        }
    };

    if let Some(f) = find_any(sources, &parent_keys) {
        push_unique(&mut chain, split_profiles(&f.value));
    }
    // Multi-level hierarchy: `%child.<parent_key>=parent`, `%parent.<parent_key>=grandparent`, ...
    let mut i = 0;
    while i < chain.len() {
        let keys: Vec<String> = parent_keys
            .iter()
            .map(|k| format!("%{}.{}", chain[i], k))
            .collect();
        if let Some(f) = find_any(sources, &keys) {
            push_unique(&mut chain, split_profiles(&f.value));
        }
        i += 1;
    }
    (active, chain)
}

impl Config {
    pub fn builder() -> ConfigBuilder {
        ConfigBuilder::new()
    }

    /// Mapping registered with its default prefix (`getConfigMapping(Class)`).
    pub fn mapping<T: crate::mapping::ConfigMapping>(&self) -> Option<&T> {
        self.mapping_with_prefix::<T>(T::PREFIX)
    }

    /// Mapping registered with a given prefix (`getConfigMapping(Class, prefix)`).
    pub fn mapping_with_prefix<T: crate::mapping::ConfigMapping>(
        &self,
        prefix: &str,
    ) -> Option<&T> {
        self.mappings
            .get(&(std::any::TypeId::of::<T>(), prefix.to_string()))
            .and_then(|b| b.downcast_ref::<T>())
    }

    /// Active profiles as they were listed.
    pub fn profiles(&self) -> &[String] {
        &self.active
    }

    /// Profiles in lookup order (active ones by priority + parents).
    pub fn profile_chain(&self) -> &[String] {
        &self.chain
    }

    /// Sources in lookup order.
    pub fn sources(&self) -> &[ConfigSource] {
        &self.sources
    }

    fn find_plain(&self, name: &str) -> Option<Found<'_>> {
        find_in(&self.sources, name)
    }

    /// Resolution of a name, like SmallRye's `ProfileConfigSourceInterceptor`: the value of the
    /// first profile (by priority) that has it in any source is taken and compared with the value
    /// without profile: the highest ordinal wins and, at equal ordinal, the source loaded first (in
    /// the same source the profile one wins). If the first profile found loses, the following
    /// profiles are not tried.
    fn lookup_raw(&self, name: &str) -> Option<Found<'_>> {
        let plain = self.find_plain(name);
        for p in &self.chain {
            let exact = self.find_plain(&format!("%{p}.{name}"));
            // `%a,b.name`: at equal source the more specific profile wins (`%a.name`).
            let mut multi: Option<Found<'_>> = None;
            if let Some(entries) = self.multi.get(name) {
                for e in entries {
                    if e.profiles.iter().any(|x| x == p) {
                        let s = &self.sources[e.source_idx];
                        if let Some(value) = s.get(&e.key) {
                            let f = Found {
                                value,
                                ordinal: s.ordinal(),
                                source: s.name(),
                                order: s.order,
                            };
                            if multi.as_ref().map_or(true, |m| f.beats(m)) {
                                multi = Some(f);
                            }
                        }
                    }
                }
            }
            let cand = match (exact, multi) {
                (Some(e), Some(m)) => Some(if m.beats(&e) { m } else { e }),
                (e, m) => e.or(m),
            };
            if let Some(c) = cand {
                return match plain {
                    Some(pl) if pl.beats(&c) => Some(pl),
                    _ => Some(c),
                };
            }
        }
        plain
    }

    fn eval_nodes(&self, owner: &str, nodes: &[Node], depth: usize) -> Result<String, ConfigError> {
        let mut out = String::new();
        for node in nodes {
            match node {
                Node::Text(t) => out.push_str(t),
                Node::Expr { key, default } => {
                    let k = self.eval_nodes(owner, key, depth)?;
                    // Like SmallRye: if the resolved key contains `::` it is a handler (the default,
                    // if any, is ignored and an unknown handler is an error).
                    if let Some(i) = k.find("::") {
                        let name = &k[..i];
                        let h = self
                            .handlers
                            .get(name)
                            .ok_or_else(|| ConfigError::SecretHandlerNotFound(name.to_string()))?;
                        // Lazy initialization context: expanded values of the whole configuration.
                        let ctx = |key: &str| {
                            let f = self.lookup_raw(key)?;
                            self.expand_value(key, &f.value, depth + 1).ok()
                        };
                        let decoded = h.decode(&k[i + 2..], &ctx).map_err(|reason| {
                            ConfigError::SecretHandler {
                                handler: name.to_string(),
                                reason,
                            }
                        })?;
                        out.push_str(&decoded);
                        continue;
                    }
                    // Verified against SmallRye: an empty value is a value (the default is not used).
                    let resolved = match self.lookup_raw(&k) {
                        Some(f) => Some(self.expand_value(&k, &f.value, depth + 1)?),
                        None => None,
                    };
                    match (resolved, default) {
                        (Some(v), _) => out.push_str(&v),
                        (None, Some(d)) => out.push_str(&self.eval_nodes(owner, d, depth)?),
                        (None, None) => {
                            return Err(ConfigError::Expression {
                                name: owner.to_string(),
                                reason: format!(
                                    "could not expand ${{{k}}} and there is no default value"
                                ),
                            });
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    fn expand_value(&self, name: &str, value: &str, depth: usize) -> Result<String, ConfigError> {
        // Like SmallRye: without `$` there is nothing to do; with `$` escapes are processed even without `${`.
        if !value.contains('$') {
            return Ok(value.to_string());
        }
        if depth > MAX_EXPANSION_DEPTH {
            return Err(ConfigError::ExpressionDepth(name.to_string()));
        }
        // MicroProfile Config escape: `\$` -> `$$` (which the parser reads as a literal `$`).
        let escaped = value.replace("\\$", "$$");
        let nodes = expression::parse(&escaped).map_err(|reason| ConfigError::Expression {
            name: name.to_string(),
            reason,
        })?;
        self.eval_nodes(name, &nodes, depth)
    }

    /// Value without expanding expressions (counterpart of `Expressions.withoutExpansion`).
    pub fn raw_config_value(&self, name: &str) -> Option<ConfigValue> {
        self.lookup_raw(name).map(|f| ConfigValue {
            name: name.to_string(),
            value: f.value.to_string(),
            source_name: f.source.to_string(),
            source_ordinal: f.ordinal,
        })
    }

    /// Value with expressions expanded. `None` if no source has it; `Some` with an empty value if
    /// it is explicitly empty (cleared).
    pub fn config_value(&self, name: &str) -> Result<Option<ConfigValue>, ConfigError> {
        // Dynamic sources (e.g. OpenBao) report failures through a side channel, because they are
        // queried inside the priority lookup; they are collected here.
        crate::source::take_lookup_error();
        let result = match self.lookup_raw(name) {
            None => Ok(None),
            Some(f) => self.expand_value(name, &f.value, 0).map(|value| {
                Some(ConfigValue {
                    name: name.to_string(),
                    value,
                    source_name: f.source.to_string(),
                    source_ordinal: f.ordinal,
                })
            }),
        };
        match crate::source::take_lookup_error() {
            Some(e) => Err(e),
            None => result,
        }
    }

    fn convert<T: FromConfig>(name: &str, value: &str) -> Result<T, ConfigError> {
        T::from_config(value).map_err(|reason| ConfigError::Convert {
            name: name.to_string(),
            value: value.to_string(),
            target: T::TYPE_NAME,
            reason,
        })
    }

    /// Required property: error if it does not exist or is empty.
    pub fn get<T: FromConfig>(&self, name: &str) -> Result<T, ConfigError> {
        match self.config_value(name)? {
            Some(cv) if !cv.value.is_empty() => Self::convert(name, &cv.value),
            _ => Err(ConfigError::Missing(name.to_string())),
        }
    }

    /// Optional property: `None` if it does not exist or is empty.
    pub fn get_optional<T: FromConfig>(&self, name: &str) -> Result<Option<T>, ConfigError> {
        match self.config_value(name)? {
            Some(cv) if !cv.value.is_empty() => Self::convert(name, &cv.value).map(Some),
            _ => Ok(None),
        }
    }

    /// Like `@ConfigProperty(defaultValue=...)` on a non optional type: the default is used only if
    /// the property does not exist; if it is explicitly empty it is an error.
    pub fn get_with_default<T: FromConfig>(
        &self,
        name: &str,
        default: &str,
    ) -> Result<T, ConfigError> {
        match self.config_value(name)? {
            // Default values also expand expressions (verified against SmallRye).
            None => {
                let expanded = self.expand_value(name, default, 0)?;
                Self::convert(name, &expanded)
            }
            Some(cv) if !cv.value.is_empty() => Self::convert(name, &cv.value),
            Some(_) => Err(ConfigError::Missing(name.to_string())),
        }
    }

    /// Like `Optional<T>` with a default: if the property does not exist the default is used; if it
    /// is explicitly empty the result is `None` (the default is not used).
    pub fn get_optional_with_default<T: FromConfig>(
        &self,
        name: &str,
        default: &str,
    ) -> Result<Option<T>, ConfigError> {
        match self.config_value(name)? {
            None => {
                let expanded = self.expand_value(name, default, 0)?;
                Self::convert(name, &expanded).map(Some)
            }
            Some(cv) if !cv.value.is_empty() => Self::convert(name, &cv.value).map(Some),
            Some(_) => Ok(None),
        }
    }

    /// Comma separated list (`\,` = literal comma). Error if the property is missing.
    pub fn get_values<T: FromConfig>(&self, name: &str) -> Result<Vec<T>, ConfigError> {
        if let Some(v) = self.indexed_values::<T>(name)? {
            return Ok(v);
        }
        let v: String = self.get(name)?;
        let items = split_values(&v);
        // Verified: a value without items (e.g. `,`) becomes null -> missing property.
        if items.is_empty() {
            return Err(ConfigError::Missing(name.to_string()));
        }
        items.iter().map(|s| Self::convert(name, s)).collect()
    }

    /// List with a default value (which also expands expressions and is split on commas).
    pub fn get_values_with_default<T: FromConfig>(
        &self,
        name: &str,
        default: &str,
    ) -> Result<Vec<T>, ConfigError> {
        if let Some(v) = self.indexed_values::<T>(name)? {
            return Ok(v);
        }
        match self.config_value(name)? {
            None => {
                let expanded = self.expand_value(name, default, 0)?;
                let items = split_values(&expanded);
                if items.is_empty() {
                    return Err(ConfigError::Missing(name.to_string()));
                }
                items.iter().map(|s| Self::convert(name, s)).collect()
            }
            Some(_) => self.get_values(name),
        }
    }

    /// Dump of the effective configuration for operation/diagnostics: every name present in `Map`
    /// sources (without the profile prefix) with its resolved value and origin. Names that only
    /// exist as environment variables are not enumerated (the reverse conversion `FOO_BAR` ->
    /// `foo.bar` is ambiguous, see the SmallRye documentation).
    pub fn effective_config(&self) -> Vec<(String, Result<ConfigValue, ConfigError>)> {
        let mut names = BTreeSet::new();
        for s in &self.sources {
            if s.kind() == SourceKind::Map {
                for k in s.keys() {
                    names.insert(strip_profile(k).to_string());
                }
            }
        }
        names
            .into_iter()
            .filter_map(|n| match self.config_value(&n) {
                Ok(Some(cv)) => Some((n, Ok(cv))),
                Ok(None) => None,
                Err(e) => Some((n, Err(e))),
            })
            .collect()
    }
}

/// `%dev.a.b` -> `a.b`; `%prod,dev.a.b` -> `a.b`; anything else unchanged.
fn strip_profile(key: &str) -> &str {
    if let Some(rest) = key.strip_prefix('%') {
        if let Some(dot) = rest.find('.') {
            return &rest[dot + 1..];
        }
    }
    key
}

enum Pending {
    Ready(ConfigSource),
    File {
        path: PathBuf,
        ordinal: i32,
        kind: SourceKind,
        profile_aware: bool,
    },
}

pub struct ConfigBuilder {
    pending: Vec<Pending>,
    profile_key: String,
    parent_key: String,
    default_profile: String,
    mappings: Vec<crate::mapping::MappingReg>,
    validate_unknown: Option<bool>,
    /// (handler, discovered): discovered ones are filtered by `smallrye.config.secret-handlers`.
    handlers: Vec<(std::sync::Arc<crate::secrets::Registered>, bool)>,
    #[cfg(feature = "vault")]
    vault: bool,
}

impl Default for ConfigBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl ConfigBuilder {
    pub fn new() -> Self {
        ConfigBuilder {
            pending: Vec::new(),
            profile_key: QUARKUS_PROFILE_KEY.to_string(),
            parent_key: QUARKUS_PROFILE_PARENT_KEY.to_string(),
            default_profile: DEFAULT_PROFILE.to_string(),
            mappings: Vec::new(),
            handlers: Vec::new(),
            #[cfg(feature = "vault")]
            vault: false,
            validate_unknown: None,
        }
    }

    /// Registers a config mapping with its default prefix.
    pub fn with_mapping<T: crate::mapping::ConfigMapping>(self) -> Self {
        self.with_mapping_prefix::<T>(T::PREFIX)
    }

    /// Registers a config mapping with another prefix.
    pub fn with_mapping_prefix<T: crate::mapping::ConfigMapping>(mut self, prefix: &str) -> Self {
        self.mappings
            .push(crate::mapping::MappingReg::new::<T>(prefix));
        self
    }

    /// `withValidateUnknown`: it is a default value for `smallrye.config.mapping.validate-unknown`,
    /// so any source can change it.
    pub fn validate_unknown(mut self, validate: bool) -> Self {
        self.validate_unknown = Some(validate);
        self
    }

    /// Changes the names of the profile properties (Quarkus ones by default).
    pub fn profile_keys(mut self, profile_key: &str, parent_key: &str) -> Self {
        self.profile_key = profile_key.to_string();
        self.parent_key = parent_key.to_string();
        self
    }

    /// Profile activated when none is defined (`prod` by default).
    pub fn default_profile(mut self, profile: &str) -> Self {
        self.default_profile = profile.to_string();
        self
    }

    /// Adds an already built source. At equal ordinal, the ones added earlier take priority.
    pub fn source(mut self, source: ConfigSource) -> Self {
        self.pending.push(Pending::Ready(source));
        self
    }

    /// System properties (ordinal 400).
    pub fn system_properties<I, K, V>(self, pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        self.source(ConfigSource::system_properties(pairs))
    }

    /// System properties taken from `-Dkey=value` arguments (or `-Dkey`, empty value).
    pub fn system_properties_from_args<I, S>(self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let pairs: Vec<(String, String)> = args
            .into_iter()
            .filter_map(|a| {
                let a = a.as_ref();
                a.strip_prefix("-D").map(|rest| match rest.split_once('=') {
                    Some((k, v)) => (k.to_string(), v.to_string()),
                    None => (rest.to_string(), String::new()),
                })
            })
            .collect();
        self.system_properties(pairs)
    }

    /// Environment variables (ordinal 300).
    pub fn env<I, K, V>(self, pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        self.source(ConfigSource::env(pairs))
    }

    /// Environment variables of the process.
    pub fn env_from_process(self) -> Self {
        self.env(std::env::vars())
    }

    /// `.properties` file (optional: ignored if it does not exist). With `profile_aware` the
    /// `name-{profile}.properties` files of the same directory are also loaded, as long as the base
    /// file exists.
    pub fn properties_file(
        mut self,
        path: impl Into<PathBuf>,
        ordinal: i32,
        profile_aware: bool,
    ) -> Self {
        self.pending.push(Pending::File {
            path: path.into(),
            ordinal,
            kind: SourceKind::Map,
            profile_aware,
        });
        self
    }

    /// `.env` file (ordinal 295). Its keys follow the environment variable rules.
    pub fn dot_env_file(mut self, path: impl Into<PathBuf>) -> Self {
        self.pending.push(Pending::File {
            path: path.into(),
            ordinal: ORDINAL_DOT_ENV,
            kind: SourceKind::Env,
            profile_aware: false,
        });
        self
    }

    /// Documented default sources (without system properties and environment, which are added
    /// separately). `working_dir` acts as the current directory (`.env` and
    /// `config/application.properties`) and `resource_dirs` as the "classpath"
    /// (`application.properties` and `META-INF/microprofile-config.properties`); the first
    /// directories take priority.
    pub fn default_files(mut self, working_dir: &Path, resource_dirs: &[PathBuf]) -> Self {
        self = self.dot_env_file(working_dir.join(".env"));
        self = self.properties_file(
            working_dir.join("config").join("application.properties"),
            ORDINAL_CONFIG_DIR_APPLICATION_PROPERTIES,
            true,
        );
        for dir in resource_dirs {
            self = self.properties_file(
                dir.join("application.properties"),
                ORDINAL_APPLICATION_PROPERTIES,
                true,
            );
        }
        for dir in resource_dirs {
            self = self.properties_file(
                dir.join("META-INF").join("microprofile-config.properties"),
                ORDINAL_MICROPROFILE_CONFIG,
                true,
            );
        }
        self
    }

    /// Registers a `${name::value}` handler (like `SmallRyeConfigBuilder.withSecretKeysHandlers`).
    pub fn with_secret_handler(
        mut self,
        h: impl crate::secrets::SecretKeysHandler + 'static,
    ) -> Self {
        self.handlers.push((
            std::sync::Arc::new(crate::secrets::Registered::Ready(std::sync::Arc::new(h))),
            false,
        ));
        self
    }

    /// Registers a handler equivalent to one *discovered* by `ServiceLoader`: it is active only if
    /// `smallrye.config.secret-handlers` allows it (all by default). In Quarkus this is the case of
    /// extension handlers.
    pub fn with_discovered_secret_handler(
        mut self,
        h: impl crate::secrets::SecretKeysHandler + 'static,
    ) -> Self {
        self.handlers.push((
            std::sync::Arc::new(crate::secrets::Registered::Ready(std::sync::Arc::new(h))),
            true,
        ));
        self
    }

    /// Registers a lazily initialized handler factory (like
    /// `SmallRyeConfigBuilder.withSecretKeyHandlerFactories`): it is not filtered by
    /// `smallrye.config.secret-handlers`.
    pub fn with_secret_handler_factory(
        mut self,
        f: impl crate::secrets::SecretKeysHandlerFactory + 'static,
    ) -> Self {
        self.handlers.push((Self::lazy(f), false));
        self
    }

    /// Like `with_secret_handler_factory` but equivalent to a factory *discovered* by
    /// `ServiceLoader` (filtered by `smallrye.config.secret-handlers`).
    pub fn with_discovered_secret_handler_factory(
        mut self,
        f: impl crate::secrets::SecretKeysHandlerFactory + 'static,
    ) -> Self {
        self.handlers.push((Self::lazy(f), true));
        self
    }

    /// Registers the `aes-gcm-nopadding` handler of `smallrye-config-crypto` (feature `crypto`), as
    /// a discovered factory: the key is read from `smallrye.config.secret-handler.aes-gcm-nopadding.encryption-key`.
    #[cfg(feature = "crypto")]
    pub fn with_aes_gcm_secret_handler(self) -> Self {
        self.with_discovered_secret_handler_factory(crate::aes::AesGcmNoPaddingFactory)
    }

    fn lazy(
        f: impl crate::secrets::SecretKeysHandlerFactory + 'static,
    ) -> std::sync::Arc<crate::secrets::Registered> {
        std::sync::Arc::new(crate::secrets::Registered::Lazy {
            factory: std::sync::Arc::new(f),
            cell: std::sync::OnceLock::new(),
        })
    }

    /// Enables the OpenBao/Vault source (feature `vault`): if `quarkus.vault.url` is set a dynamic
    /// source with ordinal 270 (or `quarkus.vault.config-ordinal`) is added, like the
    /// `quarkus-vault` extension. See the `vault` module for the properties.
    #[cfg(feature = "vault")]
    pub fn with_vault(mut self) -> Self {
        self.vault = true;
        self
    }

    pub fn build(mut self) -> Result<Config, ConfigError> {
        crate::source::take_lookup_error();
        // Mapping default values: source with the minimum ordinal, like `DefaultValuesConfigSource`.
        let mut defaults: BTreeMap<String, String> = BTreeMap::new();
        for reg in &self.mappings {
            for (k, v) in &reg.defaults {
                defaults.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        if let Some(v) = self.validate_unknown {
            defaults.insert(
                crate::mapping::VALIDATE_UNKNOWN_KEY.to_string(),
                v.to_string(),
            );
        }
        if !defaults.is_empty() {
            self.pending.push(Pending::Ready(ConfigSource::new(
                "DefaultValuesConfigSource",
                i32::MIN,
                SourceKind::Map,
                defaults,
            )?));
        }
        let mappings = std::mem::take(&mut self.mappings);
        let sort = |v: &mut Vec<ConfigSource>| {
            v.sort_by(|a, b| b.ordinal().cmp(&a.ordinal()).then(a.order.cmp(&b.order)));
        };

        // 1) Primary sources (without per-profile files).
        let mut loaded: Vec<ConfigSource> = Vec::new();
        let mut profile_bases: Vec<(usize, PathBuf, i32)> = Vec::new();
        for (seq, p) in self.pending.into_iter().enumerate() {
            match p {
                Pending::Ready(mut s) => {
                    s.order = (seq, 0);
                    loaded.push(s);
                }
                Pending::File {
                    path,
                    ordinal,
                    kind,
                    profile_aware,
                } => {
                    if let Some(mut s) = ConfigSource::from_properties_file(&path, ordinal, kind)? {
                        s.order = (seq, 0);
                        if profile_aware {
                            profile_bases.push((seq, path, s.ordinal()));
                        }
                        loaded.push(s);
                    }
                }
            }
        }
        sort(&mut loaded);

        // 2) Profiles: determined from the primary sources only (a per-profile file cannot activate
        //    profiles, as the documentation warns).
        let (active, chain) = resolve_profiles(
            &loaded,
            &self.profile_key,
            &self.parent_key,
            &self.default_profile,
        );

        // 3) `name-{profile}.properties` files; only if the base file exists.
        for (seq, base, ordinal) in profile_bases {
            for (i, p) in chain.iter().enumerate() {
                if p.contains('/') || p.contains('\\') {
                    continue;
                }
                let (Some(stem), Some(ext)) = (
                    base.file_stem().and_then(|s| s.to_str()),
                    base.extension().and_then(|s| s.to_str()),
                ) else {
                    continue;
                };
                let path = base.with_file_name(format!("{stem}-{p}.{ext}"));
                // Verified against SmallRye: ordinal of the base file + (number of profiles -
                // position of the profile in the priority list), e.g. base+1 with a single profile. A
                // `config_ordinal` inside the profile file itself replaces it.
                let profile_ordinal = ordinal + (chain.len() - i) as i32;
                if let Some(s) =
                    ConfigSource::from_properties_file(&path, profile_ordinal, SourceKind::Map)?
                {
                    let mut s = s.with_profile_prefix(p);
                    s.order = (seq, -1);
                    loaded.push(s);
                }
            }
        }
        sort(&mut loaded);

        // 4) Index of multi-profile keys (`%a,b.name`) and secret handlers.
        let handlers = std::mem::take(&mut self.handlers);
        let assemble = |loaded: Vec<ConfigSource>| -> Config {
            let mut multi: HashMap<String, Vec<MultiEntry>> = HashMap::new();
            for (idx, s) in loaded.iter().enumerate() {
                if s.kind() != SourceKind::Map {
                    continue;
                }
                for key in s.keys() {
                    let Some(rest) = key.strip_prefix('%') else {
                        continue;
                    };
                    let Some(dot) = rest.find('.') else { continue };
                    let list = &rest[..dot];
                    if list.contains(',') {
                        multi
                            .entry(rest[dot + 1..].to_string())
                            .or_default()
                            .push(MultiEntry {
                                profiles: split_profiles(list),
                                source_idx: idx,
                                key: key.to_string(),
                            });
                    }
                }
            }
            let mut config = Config {
                sources: loaded,
                active: active.clone(),
                chain: chain.clone(),
                multi,
                mappings: Default::default(),
                handlers: Default::default(),
            };
            // Secret handlers: first the explicit ones, then the discovered ones (which override the
            // former with the same name), filtering these with `smallrye.config.secret-handlers`.
            if !handlers.is_empty() {
                let enabled: Vec<String> =
                    match config.lookup_raw(crate::secrets::SECRET_HANDLERS_KEY) {
                        Some(f) if f.value != "all" => split_values(&f.value)
                            .into_iter()
                            .map(|v| v.trim().to_string())
                            .collect(),
                        _ => Vec::new(),
                    };
                let (found, explicit): (Vec<_>, Vec<_>) =
                    handlers.iter().cloned().partition(|(_, d)| *d);
                for (h, _) in explicit {
                    config.handlers.insert(h.name().to_string(), h);
                }
                for (h, _) in found {
                    if enabled.is_empty() || enabled.iter().any(|e| e == h.name()) {
                        config.handlers.insert(h.name().to_string(), h);
                    }
                }
            }
            config
        };

        #[cfg(feature = "vault")]
        let config = {
            let mut config = assemble(loaded.clone());
            if self.vault {
                if let Some(opts) = crate::vault::options_from(&config)? {
                    let mut src = ConfigSource::dynamic(
                        "VaultConfigSource",
                        opts.ordinal,
                        crate::vault::VaultSource::new(&opts)?,
                    );
                    src.order = (usize::MAX, 0);
                    loaded.push(src);
                    sort(&mut loaded);
                    config = assemble(loaded);
                }
            }
            config
        };
        #[cfg(not(feature = "vault"))]
        let config = assemble(loaded);
        let mut config = config;
        if !mappings.is_empty() {
            config.mappings = crate::mapping::build_mappings(&config, &mappings)?;
        }
        // A dynamic source (OpenBao) may have failed when queried during construction (e.g. while
        // reading `smallrye.config.secret-handlers`): the error is propagated instead of being lost.
        if let Some(e) = crate::source::take_lookup_error() {
            return Err(e);
        }
        Ok(config)
    }
}
