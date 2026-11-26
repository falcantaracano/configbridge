//! `${handler::value}`: handlers registered in the builder (the semantics are checked against SmallRye
//! in `conformance.rs`, cases 80-86).

use std::collections::BTreeMap;

use configbridge::{Config, ConfigError, SecretKeysHandler};

struct Rev;
impl SecretKeysHandler for Rev {
    fn name(&self) -> &str {
        "rev"
    }
    fn decode(&self, secret: &str) -> Result<String, String> {
        Ok(secret.chars().rev().collect())
    }
}

struct Failing;
impl SecretKeysHandler for Failing {
    fn name(&self) -> &str {
        "failing"
    }
    fn decode(&self, _: &str) -> Result<String, String> {
        Err("invalid key".into())
    }
}

fn config(props: &[(&str, &str)]) -> Config {
    let m: BTreeMap<String, String> = props
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    Config::builder()
        .system_properties(m)
        .with_secret_handler(Rev)
        .with_secret_handler(Failing)
        .build()
        .unwrap()
}

#[test]
fn decodes_inside_a_value() {
    let c = config(&[("a", "pre-${rev::abc}-post")]);
    assert_eq!(c.get::<String>("a").unwrap(), "pre-cba-post");
}

#[test]
fn unknown_and_failing_handler() {
    let c = config(&[("a", "${none::x}"), ("b", "${failing::x}")]);
    assert!(matches!(
        c.get::<String>("a"),
        Err(ConfigError::SecretHandlerNotFound(h)) if h == "none"
    ));
    assert!(matches!(
        c.get::<String>("b"),
        Err(ConfigError::SecretHandler { handler, .. }) if handler == "failing"
    ));
}

#[test]
fn filter_only_affects_discovered_handlers() {
    let m: BTreeMap<String, String> = [
        ("smallrye.config.secret-handlers", "other"),
        ("a", "${rev::ab}"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let c = Config::builder()
        .system_properties(m)
        .with_secret_handler(Rev)
        .build()
        .unwrap();
    assert_eq!(c.get::<String>("a").unwrap(), "ba");
}

/// Literal example from the Quarkus "Secrets in configuration" guide (output of
/// `quarkus config set --encrypt my.secret 1234`).
#[cfg(feature = "crypto")]
#[test]
fn quarkus_guide_example() {
    let m: BTreeMap<String, String> = [
        (
            "my.secret",
            "${aes-gcm-nopadding::DLTb_9zxThxeT5iAQqswEl5Dn1ju4FdM9hIyVip35t5V}",
        ),
        (
            "smallrye.config.secret-handler.aes-gcm-nopadding.encryption-key",
            "DDne5obnfH1RSeTg71xSZg",
        ),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let c = Config::builder()
        .system_properties(m)
        .with_aes_gcm_secret_handler()
        .build()
        .unwrap();
    assert_eq!(c.get::<String>("my.secret").unwrap(), "1234");
}
