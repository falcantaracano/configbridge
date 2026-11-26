//! Layered configuration for Rust, compatible with the SmallRye Config / Quarkus model.
//!
//! The behavior follows the SmallRye Config 3.17.2 documentation (the version shipped with Quarkus
//! 3.39.4) and the Quarkus configuration guide:
//!
//! - sources with an ordinal (`config_ordinal`), higher ordinal wins;
//! - environment variables with the name conversion rules;
//! - profiles (`%profile.key`, multiple profiles, `%a,b.key`, multi-level parent profile,
//!   `application-{profile}.properties` files);
//! - `${...}` expressions (defaults, composed, multiple, nested);
//! - empty values as "cleared property", `Option` and defaults;
//! - `.properties` parser compatible with `java.util.Properties`;
//! - indexed properties (`a[0]`) and maps (`a.b.c`);
//! - `@ConfigMapping`-style structs (derive) and secret keys handlers (`${handler::value}`);
//! - OpenBao / Vault source (feature `vault`).
//!
//! Not implemented yet: `quarkus.config.locations`, YAML, `${quarkus.uuid}`.
//!
//! This is an independent project. It is not affiliated with or endorsed by Red Hat, Quarkus or
//! SmallRye.

#[cfg(feature = "crypto")]
mod aes;
mod collections;
mod config;
mod convert;
mod duration;
mod error;
mod expression;
mod mapping;
pub mod properties;
mod property_name;
mod secrets;
mod source;
#[cfg(feature = "vault")]
mod vault;

#[cfg(feature = "crypto")]
pub use aes::{AesGcmNoPaddingFactory, encrypt as aes_gcm_encrypt};
pub use config::{
    Config, ConfigBuilder, ConfigValue, DEFAULT_PROFILE, QUARKUS_PROFILE_KEY,
    QUARKUS_PROFILE_PARENT_KEY, SMALLRYE_PROFILE_KEY, SMALLRYE_PROFILE_PARENT_KEY,
};
#[cfg(feature = "derive")]
pub use configbridge_derive::ConfigMapping;
pub use convert::FromConfig;
pub use error::ConfigError;
pub use mapping::{
    ConfigGroup, ConfigMapping, MappingContext, VALIDATE_UNKNOWN_KEY, join, map_path,
};
pub use secrets::{
    SECRET_HANDLERS_KEY, SecretContext, SecretKeysHandler, SecretKeysHandlerFactory,
};
pub use source::{
    CONFIG_ORDINAL_KEY, ConfigSource, DynamicSource, ORDINAL_APPLICATION_PROPERTIES,
    ORDINAL_CONFIG_DIR_APPLICATION_PROPERTIES, ORDINAL_DOT_ENV, ORDINAL_ENV,
    ORDINAL_MICROPROFILE_CONFIG, ORDINAL_SYSTEM_PROPERTIES, SourceKind, env_names,
    report_lookup_error,
};
