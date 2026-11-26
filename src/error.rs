use std::fmt;
use std::path::PathBuf;

/// Configuration errors.
#[derive(Debug)]
pub enum ConfigError {
    /// The property does not exist or is explicitly empty (counterpart of
    /// `NoSuchElementException: SRCFG02004: Required property X not found`).
    Missing(String),
    /// The value could not be converted to the requested type.
    Convert {
        name: String,
        value: String,
        target: &'static str,
        reason: String,
    },
    /// `${...}` expression that is malformed, has no value (and no default) or is not supported.
    Expression { name: String, reason: String },
    /// Error from the OpenBao/Vault source (feature `vault`).
    Vault(String),
    /// `${handler::value}` with an unregistered handler (`SRCFG00046`).
    SecretHandlerNotFound(String),
    /// The secret handler failed to decode.
    SecretHandler { handler: String, reason: String },
    /// Cycle (or excessive depth) while expanding expressions.
    ExpressionDepth(String),
    /// I/O error while reading a configuration file.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// One or more problems while building the config mappings (counterpart of
    /// `ConfigValidationException`).
    Mapping(Vec<String>),
    /// Syntax error in a `.properties` / `.env` file.
    Parse {
        origin: String,
        line: usize,
        reason: String,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Missing(name) => {
                write!(f, "SRCFG02004: Required property {name} not found")
            }
            ConfigError::Convert {
                name,
                value,
                target,
                reason,
            } => write!(
                f,
                "could not convert value '{value}' of '{name}' to {target}: {reason}"
            ),
            ConfigError::Expression { name, reason } => {
                write!(f, "invalid expression in '{name}': {reason}")
            }
            ConfigError::Vault(m) => write!(f, "vault: {m}"),
            ConfigError::SecretHandlerNotFound(h) => {
                write!(f, "SRCFG00046: Could not find a secret key handler for {h}")
            }
            ConfigError::SecretHandler { handler, reason } => {
                write!(f, "secret handler '{handler}' failed: {reason}")
            }
            ConfigError::ExpressionDepth(name) => write!(
                f,
                "maximum depth exceeded while expanding '{name}' (cyclic expressions?)"
            ),
            ConfigError::Io { path, source } => {
                write!(f, "error reading {}: {source}", path.display())
            }
            ConfigError::Parse {
                origin,
                line,
                reason,
            } => write!(f, "{origin}:{line}: {reason}"),
            ConfigError::Mapping(problems) => {
                write!(f, "SRCFG00027: Failed to load configuration mappings:")?;
                for p in problems {
                    write!(f, "\n  - {p}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ConfigError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}
