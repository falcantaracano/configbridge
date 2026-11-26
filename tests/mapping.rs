//! `#[derive(ConfigMapping)]`.

use std::collections::{BTreeMap, HashMap};

use configbridge::{ConfigBuilder, ConfigError, ConfigMapping, ConfigSource, SourceKind};

#[derive(ConfigMapping, Debug, PartialEq)]
struct Tls {
    enabled: bool,
    #[config(default = "TLSv1.3")]
    protocol: String,
}

#[derive(ConfigMapping, Debug, PartialEq)]
struct Proxy {
    host: String,
    port: Option<u16>,
}

#[derive(ConfigMapping, Debug, PartialEq)]
struct ConDefault {
    host: String,
    #[config(default = "3128")]
    port: u16,
}

#[derive(ConfigMapping, Debug, PartialEq)]
struct Endpoint {
    url: String,
    #[config(default = "30")]
    timeout: u32,
}

#[derive(ConfigMapping, Debug, PartialEq)]
struct Hook {
    name: String,
}

#[derive(ConfigMapping, Debug, PartialEq)]
#[config_mapping(prefix = "trading.broker")]
struct Broker {
    host: String,
    #[config(default = "8080")]
    port: u16,
    api_key: Option<String>,
    #[config(name = "max-retries", default = "3")]
    retries: u32,
    tags: Vec<String>,
    labels: BTreeMap<String, String>,
    #[config(group)]
    tls: Tls,
    #[config(group)]
    proxy: Option<Proxy>,
    #[config(group)]
    endpoints: BTreeMap<String, Endpoint>,
    #[config(group)]
    hooks: Vec<Hook>,
}

fn cfg(text: &str) -> Result<configbridge::Config, ConfigError> {
    ConfigBuilder::new()
        .source(ConfigSource::from_properties_str("t", 250, SourceKind::Map, text).unwrap())
        .with_mapping::<Broker>()
        .build()
}

const BASE: &str =
    "trading.broker.host=h\ntrading.broker.tags=a,b\ntrading.broker.tls.enabled=true\n";

#[test]
fn basic_fields_and_defaults() {
    let c = cfg(BASE).unwrap();
    let b = c.mapping::<Broker>().unwrap();
    assert_eq!(b.host, "h");
    assert_eq!(b.port, 8080);
    assert_eq!(b.api_key, None);
    assert_eq!(b.retries, 3);
    assert_eq!(b.tags, ["a", "b"]);
    assert!(b.labels.is_empty() && b.endpoints.is_empty() && b.hooks.is_empty());
    assert_eq!(
        b.tls,
        Tls {
            enabled: true,
            protocol: "TLSv1.3".into()
        }
    );
    assert_eq!(b.proxy, None);
}

#[test]
fn lists_maps_and_groups() {
    let text = format!(
        "{BASE}trading.broker.api-key=k\ntrading.broker.max-retries=5\n\
         trading.broker.labels.env=prod\ntrading.broker.labels.\"a.b\"=x\n\
         trading.broker.proxy.host=p\n\
         trading.broker.endpoints.main.url=u1\ntrading.broker.endpoints.\"x.y\".url=u2\n\
         trading.broker.endpoints.\"x.y\".timeout=5\n\
         trading.broker.hooks[0].name=h0\ntrading.broker.hooks[1].name=h1\n"
    );
    let c = cfg(&text).unwrap();
    let b = c.mapping::<Broker>().unwrap();
    assert_eq!(b.api_key.as_deref(), Some("k"));
    assert_eq!(b.retries, 5);
    assert_eq!(b.labels["env"], "prod");
    assert_eq!(b.labels["a.b"], "x");
    assert_eq!(
        b.proxy,
        Some(Proxy {
            host: "p".into(),
            port: None
        })
    );
    assert_eq!(
        b.endpoints["main"],
        Endpoint {
            url: "u1".into(),
            timeout: 30
        }
    );
    assert_eq!(
        b.endpoints["x.y"],
        Endpoint {
            url: "u2".into(),
            timeout: 5
        }
    );
    assert_eq!(
        b.hooks,
        [Hook { name: "h0".into() }, Hook { name: "h1".into() }]
    );
}

#[test]
fn indexed_list() {
    let c = cfg(&BASE.replace("tags=a,b", "tags[0]=a\ntrading.broker.tags[1]=b")).unwrap();
    assert_eq!(c.mapping::<Broker>().unwrap().tags, ["a", "b"]);
}

#[test]
fn accumulates_all_errors() {
    let e = cfg("trading.broker.port=abc\ntrading.broker.tls.enabled=true\n")
        .err()
        .unwrap();
    let ConfigError::Mapping(p) = e else {
        panic!("{e}")
    };
    // host, tags (missing) and port (not convertible)
    assert_eq!(p.len(), 3, "{p:?}");
}

#[test]
fn unknown_properties() {
    let e = cfg(&format!("{BASE}trading.broker.nope=1\n"))
        .err()
        .unwrap();
    let ConfigError::Mapping(p) = e else {
        panic!("{e}")
    };
    assert_eq!(p.len(), 1);
    assert!(
        p[0].contains("trading.broker.nope") && p[0].contains("SRCFG00050"),
        "{p:?}"
    );
    // Nothing outside the prefix is validated.
    assert!(cfg(&format!("{BASE}other.thing=1\ntrading.brokerx=1\n")).is_ok());
    // Disabled through the API.
    let c = ConfigBuilder::new()
        .source(
            ConfigSource::from_properties_str(
                "t",
                250,
                SourceKind::Map,
                &format!("{BASE}trading.broker.nope=1\n"),
            )
            .unwrap(),
        )
        .validate_unknown(false)
        .with_mapping::<Broker>()
        .build();
    assert!(c.is_ok());
}

#[derive(ConfigMapping, Debug, PartialEq)]
#[config_mapping(prefix = "app", naming = "snake")]
struct Snake {
    max_retries: u32,
    #[config(group, parent_name)]
    common: Common,
    #[config(name = "Verbatim")]
    v: Option<String>,
    by_name: HashMap<String, Vec<u32>>,
}

#[derive(ConfigMapping, Debug, PartialEq)]
struct Common {
    #[config(default = "x")]
    label: String,
}

#[test]
fn naming_parent_name_and_maps_of_lists() {
    let c = ConfigBuilder::new()
        .source(
            ConfigSource::from_properties_str(
                "t",
                250,
                SourceKind::Map,
                "app.max_retries=2\napp.Verbatim=z\napp.by_name.a=1,2\napp.by_name.b[0]=3\n",
            )
            .unwrap(),
        )
        .with_mapping::<Snake>()
        .build()
        .unwrap();
    let s = c.mapping::<Snake>().unwrap();
    assert_eq!(s.max_retries, 2);
    assert_eq!(s.common.label, "x");
    assert_eq!(s.v.as_deref(), Some("z"));
    assert_eq!(s.by_name["a"], [1, 2]);
    assert_eq!(s.by_name["b"], [3]);
}

#[derive(ConfigMapping, Debug)]
#[config_mapping(prefix = "x")]
#[allow(dead_code)] // the field only exists so the derive generates the loading
struct Parent {
    #[config(group)]
    child: Option<ConDefault>,
}

#[test]
fn optional_group_with_default_is_always_created() {
    // Like SmallRye: @WithDefault counts as a present property.
    let e = ConfigBuilder::new()
        .with_mapping::<Parent>()
        .build()
        .err()
        .unwrap();
    let ConfigError::Mapping(p) = e else {
        panic!("{e}")
    };
    assert_eq!(p.len(), 1);
    assert!(p[0].contains("x.child.host"), "{p:?}");
}
