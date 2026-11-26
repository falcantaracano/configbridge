//! Tests over the real files of `examples/demo`:
//!   examples/demo/.env
//!   examples/demo/resources/application.properties
//!
//! Neither system properties nor the process environment are used, so the result does not depend
//! on the machine: profile and overrides are passed explicitly.

use std::path::PathBuf;

use configbridge::{Config, ConfigBuilder, ConfigError};

fn demo_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("examples")
        .join("demo")
}

/// Config with the files of `examples/demo`, the given profile and, optionally, simulated
/// environment variables.
fn demo_config(profile: Option<&str>, env: &[(&str, &str)]) -> Config {
    let demo = demo_dir();
    let mut builder = ConfigBuilder::new();
    if let Some(p) = profile {
        builder = builder.system_properties([("quarkus.profile", p)]);
    }
    builder
        .env(env.iter().map(|(k, v)| (k.to_string(), v.to_string())))
        .default_files(&demo, &[demo.join("resources")])
        .build()
        .expect("the examples/demo files must load")
}

#[test]
fn demo_files_exist() {
    let demo = demo_dir();
    assert!(demo.join(".env").is_file(), "missing examples/demo/.env");
    assert!(
        demo.join("resources")
            .join("application.properties")
            .is_file(),
        "missing examples/demo/resources/application.properties"
    );
}

#[test]
fn prod_is_the_default_profile() {
    let c = demo_config(None, &[]);
    assert_eq!(c.profiles(), ["prod"]);
    assert_eq!(c.get::<i64>("app.risk.max-position").unwrap(), 1000);
    assert_eq!(c.get::<u32>("app.feed.timeout").unwrap(), 5);
}

#[test]
fn dev_profile_overrides_the_risk_limit() {
    let c = demo_config(Some("dev"), &[]);
    assert_eq!(c.profiles(), ["dev"]);
    assert_eq!(c.get::<i64>("app.risk.max-position").unwrap(), 10);
    // `%prod,dev.app.feed.timeout` also applies to dev
    assert_eq!(c.get::<u32>("app.feed.timeout").unwrap(), 5);
}

#[test]
fn key_with_a_profile_list_does_not_apply_to_other_profiles() {
    let c = demo_config(Some("test"), &[]);
    assert_eq!(c.get::<i64>("app.risk.max-position").unwrap(), 1000);
    assert_eq!(c.get_optional::<u32>("app.feed.timeout").unwrap(), None);
    assert!(matches!(
        c.get::<u32>("app.feed.timeout"),
        Err(ConfigError::Missing(_))
    ));
}

#[test]
fn dot_env_feeds_the_url_expression() {
    // application.properties: https://${app.feed.host:localhost}:8443/feed
    // .env: APP_FEED_HOST=feed.internal  (resolved as `app.feed.host`)
    let c = demo_config(None, &[]);
    assert_eq!(c.get::<String>("app.feed.host").unwrap(), "feed.internal");
    assert_eq!(
        c.get::<String>("app.feed.url").unwrap(),
        "https://feed.internal:8443/feed"
    );
    // the unexpanded value keeps the expression
    assert_eq!(
        c.raw_config_value("app.feed.url").unwrap().value,
        "https://${app.feed.host:localhost}:8443/feed"
    );
}

#[test]
fn environment_takes_priority_over_dot_env() {
    // environment (300) > .env (295)
    let c = demo_config(None, &[("APP_FEED_HOST", "from-environment")]);
    assert_eq!(
        c.get::<String>("app.feed.url").unwrap(),
        "https://from-environment:8443/feed"
    );
}

#[test]
fn environment_beats_the_profile_property_of_the_file() {
    // APP_RISK_MAX_POSITION (300) > %dev.app.risk.max-position (250)
    let c = demo_config(Some("dev"), &[("APP_RISK_MAX_POSITION", "7")]);
    assert_eq!(c.get::<i64>("app.risk.max-position").unwrap(), 7);
    let v = c.config_value("app.risk.max-position").unwrap().unwrap();
    assert_eq!(v.source_name, "EnvConfigSource");
    assert_eq!(v.source_ordinal, 300);
}

#[test]
fn origin_and_order_of_the_sources() {
    let c = demo_config(None, &[]);
    let ordinals: Vec<i32> = c.sources().iter().map(|s| s.ordinal()).collect();
    // .env (295) and application.properties (250); there is no config/ nor META-INF
    assert_eq!(ordinals, [300, 295, 250]);
    let v = c.config_value("app.risk.max-position").unwrap().unwrap();
    assert_eq!(v.source_ordinal, 250);
    assert!(
        v.source_name.ends_with("application.properties"),
        "{}",
        v.source_name
    );
}

#[test]
fn effective_dump_contains_keys_without_profile_prefix() {
    let c = demo_config(Some("dev"), &[]);
    let dump = c.effective_config();
    let names: Vec<&str> = dump.iter().map(|(n, _)| n.as_str()).collect();
    for expected in ["app.risk.max-position", "app.feed.url", "app.feed.timeout"] {
        assert!(names.contains(&expected), "missing {expected} in {names:?}");
    }
    assert!(
        names.iter().all(|n| !n.starts_with('%')),
        "no name should carry a profile prefix: {names:?}"
    );
}
