//! OpenBao / HashiCorp Vault configuration source (feature `vault`), counterpart of
//! `io.quarkus.vault.runtime.config.VaultConfigSource` from `quarkus-vault`.
//!
//! Enabled with `ConfigBuilder::with_vault()` and the same properties as in Quarkus (Java and Rust
//! processes can share the configuration file):
//!
//! | Property | Default |
//! |---|---|
//! | `quarkus.vault.url` | (if missing, there is no source) |
//! | `quarkus.vault.authentication.client-token` | required (only supported authentication) |
//! | `quarkus.vault.secret-config-kv-path` | list of paths; the secret keys are properties as is |
//! | `quarkus.vault.secret-config-kv-path.<prefix>` | paths whose keys are published as `<prefix>.<key>` |
//! | `quarkus.vault.kv-secret-engine-mount-path` / `-version` | `secret` / `2` |
//! | `quarkus.vault.kv-secret-engine.<alias>.{mount-path,version,secret-config-kv-path…}` | named engines |
//! | `quarkus.vault.secret-config-cache-period` | `10M` |
//! | `quarkus.vault.config-ordinal` | `270` |
//! | `quarkus.vault.mp-config-initial-attempts` | `1` |
//! | `quarkus.vault.connect-timeout` / `read-timeout` | `5S` |
//! | `quarkus.vault.tls.skip-verify` | (absent = verify) |
//!
//! Behavior inherited from `quarkus-vault` (read from its source code):
//! - the source is not enumerable: it is queried by name and only if no source with a higher
//!   ordinal has the property;
//! - keys whose value is a list/object are ignored; a `null` counts as absent;
//! - the secret is cached for `secret-config-cache-period`; after that it is read again on the next
//!   query. If the refresh fails with an I/O error the last known value is reused for another
//!   period; any other failure (e.g. a 403 or a 404) is propagated;
//! - the first access retries `mp-config-initial-attempts` times. If it fails, the error is
//!   propagated but the cache keeps what was read so far (usually nothing) for one period.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::error::ConfigError;
use crate::source::{DynamicSource, report_lookup_error};

pub const DEFAULT_ORDINAL: i32 = 270;
const DEFAULT_CACHE_PERIOD: &str = "10M";
const DEFAULT_TIMEOUT: &str = "5S";
const PREFIX: &str = "quarkus.vault";

/// Error of a read against Vault.
#[derive(Debug, Clone)]
pub enum VaultError {
    /// Network or timeout failure (in Java: `IOException`).
    Io(String),
    /// Unsuccessful HTTP response.
    Http { status: u16, errors: String },
    /// Response that cannot be interpreted.
    Format(String),
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VaultError::Io(m) => write!(f, "I/O error: {m}"),
            VaultError::Http { status, errors } => {
                write!(f, "HTTP {status} {errors}")
            }
            VaultError::Format(m) => write!(f, "invalid response: {m}"),
        }
    }
}

/// A KV engine (alias, mount path and version) with the paths to read.
#[derive(Debug, Clone)]
pub(crate) struct KvSpec {
    pub mount: String,
    pub version: u8,
    /// `None`: keys are published as is; `Some(p)`: as `p.<key>`.
    pub prefix: Option<String>,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct VaultOptions {
    pub url: String,
    pub token: String,
    pub specs: Vec<KvSpec>,
    pub cache_period: Duration,
    pub ordinal: i32,
    pub initial_attempts: u32,
    pub connect_timeout: Duration,
    pub read_timeout: Duration,
    pub skip_verify: bool,
}

fn name_of(key: &str) -> String {
    format!("{PREFIX}.{key}")
}

fn opt_string(config: &Config, key: &str) -> Result<Option<String>, ConfigError> {
    config.get_optional::<String>(&name_of(key))
}

fn string_list(config: &Config, name: &str) -> Result<Vec<String>, ConfigError> {
    match config.get_values::<String>(name) {
        Ok(v) => Ok(v),
        Err(ConfigError::Missing(_)) => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

fn duration(config: &Config, key: &str, default: &str) -> Result<Duration, ConfigError> {
    config.get_with_default::<Duration>(&name_of(key), default)
}

/// `<base>.secret-config-kv-path` (base with the full prefix) plus its prefixed variants, in the
/// order `VaultConfigSource` reads them: first the paths without prefix, then the prefixed ones.
fn kv_specs(
    config: &Config,
    base: &str,
    mount: &str,
    version: u8,
    out: &mut Vec<KvSpec>,
) -> Result<(), ConfigError> {
    let plain = string_list(config, &format!("{base}.secret-config-kv-path"))?;
    if !plain.is_empty() {
        out.push(KvSpec {
            mount: mount.to_string(),
            version,
            prefix: None,
            paths: plain,
        });
    }
    for (prefix, full) in config.map_keys(&format!("{base}.secret-config-kv-path")) {
        let paths = string_list(config, &full)?;
        if !paths.is_empty() {
            out.push(KvSpec {
                mount: mount.to_string(),
                version,
                prefix: Some(prefix),
                paths,
            });
        }
    }
    Ok(())
}

fn version_of(v: i64, name: &str) -> Result<u8, ConfigError> {
    match v {
        1 => Ok(1),
        2 => Ok(2),
        _ => Err(ConfigError::Vault(format!(
            "{name}: only KV versions 1 and 2 are supported (value {v})"
        ))),
    }
}

/// Reads the `quarkus.vault.*` properties. `None` if there is no `quarkus.vault.url`.
pub(crate) fn options_from(config: &Config) -> Result<Option<VaultOptions>, ConfigError> {
    let Some(url) = opt_string(config, "url")? else {
        return Ok(None);
    };
    let token = opt_string(config, "authentication.client-token")?.ok_or_else(|| {
        ConfigError::Vault(
            "missing quarkus.vault.authentication.client-token (the only supported authentication)"
                .into(),
        )
    })?;
    let mount =
        config.get_with_default::<String>(&name_of("kv-secret-engine-mount-path"), "secret")?;
    let version = version_of(
        config.get_with_default::<i64>(&name_of("kv-secret-engine-version"), "2")?,
        "quarkus.vault.kv-secret-engine-version",
    )?;

    let mut specs = Vec::new();
    kv_specs(config, PREFIX, &mount, version, &mut specs)?;

    // Named engines, in alphabetical order of the alias (like Java's `TreeMap`).
    let engines = format!("{PREFIX}.kv-secret-engine");
    let mut aliases: Vec<String> = Vec::new();
    for (_, full) in config.map_keys(&engines) {
        let rest = &full[engines.len() + 1..];
        let alias = if let Some(r) = rest.strip_prefix('"') {
            r.split('"').next().unwrap_or("").to_string()
        } else {
            rest.split('.').next().unwrap_or("").to_string()
        };
        if !alias.is_empty() && !aliases.contains(&alias) {
            aliases.push(alias);
        }
    }
    aliases.sort();
    for alias in aliases {
        let q = if alias.contains('.') {
            format!("\"{alias}\"")
        } else {
            alias.clone()
        };
        let base = format!("{engines}.{q}");
        let a_mount = config.get_with_default::<String>(&format!("{base}.mount-path"), "secret")?;
        let a_version = version_of(
            config.get_with_default::<i64>(&format!("{base}.version"), "2")?,
            &format!("{base}.version"),
        )?;
        kv_specs(config, &base, &a_mount, a_version, &mut specs)?;
    }

    Ok(Some(VaultOptions {
        url,
        token,
        specs,
        cache_period: duration(config, "secret-config-cache-period", DEFAULT_CACHE_PERIOD)?,
        ordinal: config
            .get_with_default::<i32>(&name_of("config-ordinal"), &DEFAULT_ORDINAL.to_string())?,
        initial_attempts: config
            .get_with_default::<u32>(&name_of("mp-config-initial-attempts"), "1")?,
        connect_timeout: duration(config, "connect-timeout", DEFAULT_TIMEOUT)?,
        read_timeout: duration(config, "read-timeout", DEFAULT_TIMEOUT)?,
        skip_verify: config
            .get_optional::<bool>(&name_of("tls.skip-verify"))?
            .unwrap_or(false),
    }))
}

// ---------------------------------------------------------------------------------- client

/// KV secret reading; separated from the cache so it can be replaced in tests.
pub(crate) trait SecretReader: Send + Sync + std::fmt::Debug {
    /// Returns the secret data JSON object (`data.data` in KV v2, `data` in KV v1).
    fn read(
        &self,
        mount: &str,
        version: u8,
        path: &str,
    ) -> Result<serde_json::Map<String, serde_json::Value>, VaultError>;
}

#[derive(Debug)]
struct HttpReader {
    client: reqwest::blocking::Client,
    url: String,
    token: String,
}

impl HttpReader {
    fn new(o: &VaultOptions) -> Result<Self, ConfigError> {
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(o.connect_timeout)
            .timeout(o.connect_timeout + o.read_timeout)
            .danger_accept_invalid_certs(o.skip_verify)
            .build()
            .map_err(|e| ConfigError::Vault(format!("could not create the HTTP client: {e}")))?;
        Ok(HttpReader {
            client,
            url: o.url.trim_end_matches('/').to_string(),
            token: o.token.clone(),
        })
    }
}

impl SecretReader for HttpReader {
    fn read(
        &self,
        mount: &str,
        version: u8,
        path: &str,
    ) -> Result<serde_json::Map<String, serde_json::Value>, VaultError> {
        let mount = mount.trim_matches('/');
        let path = path.trim_start_matches('/');
        let full = if version == 1 {
            format!("{}/v1/{mount}/{path}", self.url)
        } else {
            format!("{}/v1/{mount}/data/{path}", self.url)
        };
        let resp = self
            .client
            .get(&full)
            .header("X-Vault-Token", &self.token)
            .send()
            .map_err(|e| VaultError::Io(e.without_url().to_string()))?;
        let status = resp.status();
        let body = resp
            .text()
            .map_err(|e| VaultError::Io(e.without_url().to_string()))?;
        if !status.is_success() {
            // `{"errors":["..."]}`
            let errors = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| {
                    v.get("errors").and_then(|e| e.as_array()).map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str())
                            .collect::<Vec<_>>()
                            .join("; ")
                    })
                })
                .unwrap_or_default();
            return Err(VaultError::Http {
                status: status.as_u16(),
                errors: format!("on GET {full}: {errors}"),
            });
        }
        let json: serde_json::Value =
            serde_json::from_str(&body).map_err(|e| VaultError::Format(e.to_string()))?;
        let data = if version == 1 {
            json.get("data")
        } else {
            json.get("data").and_then(|d| d.get("data"))
        };
        match data {
            Some(serde_json::Value::Object(m)) => Ok(m.clone()),
            _ => Err(VaultError::Format("the response has no data object".into())),
        }
    }
}

// ---------------------------------------------------------------------------------- source

type Secrets = HashMap<String, Option<String>>;

#[derive(Debug)]
struct Cache {
    created: Instant,
    value: Secrets,
}

#[derive(Debug)]
struct State {
    first_time: bool,
    cache: Option<Cache>,
}

/// The dynamic source registered with the configured ordinal.
#[derive(Debug)]
pub(crate) struct VaultSource {
    specs: Vec<KvSpec>,
    cache_period: Duration,
    initial_attempts: u32,
    reader: Box<dyn SecretReader>,
    state: Mutex<State>,
}

impl VaultSource {
    pub(crate) fn new(o: &VaultOptions) -> Result<Self, ConfigError> {
        Ok(Self::with_reader(o, Box::new(HttpReader::new(o)?)))
    }

    pub(crate) fn with_reader(o: &VaultOptions, reader: Box<dyn SecretReader>) -> Self {
        VaultSource {
            specs: o.specs.clone(),
            cache_period: o.cache_period,
            initial_attempts: o.initial_attempts,
            reader,
            state: Mutex::new(State {
                first_time: true,
                cache: None,
            }),
        }
    }

    fn fetch(&self, out: &mut Secrets) -> Result<(), VaultError> {
        for spec in &self.specs {
            for path in &spec.paths {
                let data = self.reader.read(&spec.mount, spec.version, path)?;
                for (k, v) in data {
                    // Lists and objects are ignored; `null` is kept as absent.
                    let value = match v {
                        serde_json::Value::Array(_) | serde_json::Value::Object(_) => continue,
                        serde_json::Value::Null => None,
                        serde_json::Value::String(s) => Some(s),
                        other => Some(other.to_string()),
                    };
                    let key = match &spec.prefix {
                        Some(p) => format!("{p}.{k}"),
                        None => k,
                    };
                    out.insert(key, value);
                }
            }
        }
        Ok(())
    }

    /// `VaultConfigSource.getSecretConfig`, including the cache and its quirks.
    fn secret_config(&self) -> Result<Secrets, VaultError> {
        let mut st = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(c) = &st.cache {
            if c.created + self.cache_period > Instant::now() {
                return Ok(c.value.clone());
            }
        }
        let mut props = Secrets::new();
        let result = if st.first_time {
            st.first_time = false;
            let mut last = None;
            let mut ok = false;
            for _ in 0..self.initial_attempts {
                props.clear();
                match self.fetch(&mut props) {
                    Ok(()) => {
                        ok = true;
                        break;
                    }
                    Err(e) => last = Some(e),
                }
            }
            if ok {
                Ok(())
            } else {
                Err(last.unwrap_or_else(|| VaultError::Format("unexpected".into())))
            }
        } else {
            match self.fetch(&mut props) {
                Ok(()) => Ok(()),
                Err(VaultError::Io(_)) if st.cache.is_some() => {
                    // Last known value for another period.
                    props = st
                        .cache
                        .as_ref()
                        .map(|c| c.value.clone())
                        .unwrap_or_default();
                    Ok(())
                }
                Err(e) => Err(e),
            }
        };
        // Like Java's `finally`: the cache is always updated, even after a failure.
        st.cache = Some(Cache {
            created: Instant::now(),
            value: props.clone(),
        });
        result.map(|()| props)
    }
}

impl DynamicSource for VaultSource {
    fn get(&self, name: &str) -> Option<String> {
        match self.secret_config() {
            Ok(m) => m.get(name).cloned().flatten(),
            Err(e) => {
                report_lookup_error(ConfigError::Vault(e.to_string()));
                None
            }
        }
    }
}
