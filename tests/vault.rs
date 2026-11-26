//! OpenBao/Vault source against a mock HTTP server (feature `vault`).
#![cfg(feature = "vault")]

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use configbridge::{Config, ConfigError, ConfigSource, SourceKind};

#[derive(Default)]
struct MockState {
    routes: HashMap<String, (u16, String)>,
    /// (path, value of X-Vault-Token)
    hits: Vec<(String, Option<String>)>,
}

struct Mock {
    port: u16,
    state: Arc<Mutex<MockState>>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Mock {
    fn start() -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(MockState::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (st, sp) = (state.clone(), stop.clone());
        let handle = thread::spawn(move || {
            for conn in listener.incoming() {
                if sp.load(Ordering::SeqCst) {
                    break;
                }
                if let Ok(c) = conn {
                    handle(c, &st);
                }
            }
        });
        Mock {
            port,
            state,
            stop,
            handle: Some(handle),
        }
    }

    fn route(&self, path: &str, status: u16, body: &str) {
        self.state
            .lock()
            .unwrap()
            .routes
            .insert(path.to_string(), (status, body.to_string()));
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    fn hits(&self) -> Vec<(String, Option<String>)> {
        self.state.lock().unwrap().hits.clone()
    }

    /// Shuts the server down (following connections fail).
    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn handle(mut c: TcpStream, st: &Arc<Mutex<MockState>>) {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        match c.read(&mut tmp) {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
        }
    }
    let text = String::from_utf8_lossy(&buf).to_string();
    let first = text.lines().next().unwrap_or("");
    let path = first.split(' ').nth(1).unwrap_or("").to_string();
    let token = text.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.eq_ignore_ascii_case("x-vault-token")
            .then(|| v.trim().to_string())
    });
    let (status, body) = {
        let mut s = st.lock().unwrap();
        s.hits.push((path.clone(), token));
        s.routes
            .get(&path)
            .cloned()
            .unwrap_or((404, r#"{"errors":[]}"#.to_string()))
    };
    let resp = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = c.write_all(resp.as_bytes());
}

fn kv2(data: &str) -> String {
    format!(r#"{{"data":{{"data":{data},"metadata":{{"version":1}}}}}}"#)
}

fn build(mock: &Mock, extra: &[(&str, &str)]) -> Config {
    let mut m: BTreeMap<String, String> = BTreeMap::new();
    m.insert("quarkus.vault.url".into(), mock.url());
    m.insert(
        "quarkus.vault.authentication.client-token".into(),
        "s.token".into(),
    );
    for (k, v) in extra {
        m.insert(k.to_string(), v.to_string());
    }
    Config::builder()
        .system_properties(m)
        .with_vault()
        .build()
        .unwrap()
}

#[test]
fn reads_secret_keys_as_properties() {
    let mock = Mock::start();
    mock.route(
        "/v1/secret/data/trading/broker",
        200,
        &kv2(r#"{"apikey":"K1","password":"p"}"#),
    );
    let c = build(
        &mock,
        &[("quarkus.vault.secret-config-kv-path", "trading/broker")],
    );
    assert_eq!(c.get::<String>("apikey").unwrap(), "K1");
    assert_eq!(c.get::<String>("password").unwrap(), "p");
    let hits = mock.hits();
    assert_eq!(hits.len(), 1, "a single request thanks to the cache");
    assert_eq!(hits[0].1.as_deref(), Some("s.token"));
    let cv = c.config_value("apikey").unwrap().unwrap();
    assert_eq!(cv.source_ordinal, 270);
}

#[test]
fn not_enumerable_and_missing_if_absent() {
    let mock = Mock::start();
    mock.route("/v1/secret/data/a", 200, &kv2(r#"{"x":"1"}"#));
    let c = build(&mock, &[("quarkus.vault.secret-config-kv-path", "a")]);
    assert!(matches!(
        c.get::<String>("nope"),
        Err(ConfigError::Missing(_))
    ));
    assert!(c.effective_config().iter().all(|(n, _)| n != "x"));
    assert!(c.property_names().iter().all(|n| n != "x"));
}

#[test]
fn priority_by_ordinal() {
    let mock = Mock::start();
    mock.route(
        "/v1/secret/data/a",
        200,
        &kv2(r#"{"k":"vault","j":"vault"}"#),
    );
    let m: BTreeMap<String, String> = [
        ("quarkus.vault.url", mock.url().as_str()),
        ("quarkus.vault.authentication.client-token", "t"),
        ("quarkus.vault.secret-config-kv-path", "a"),
        ("k", "sysprop"), // 400 > 270
    ]
    .iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect();
    let c = Config::builder()
        .system_properties(m)
        .source(
            ConfigSource::from_properties_str("app", 250, SourceKind::Map, "j=app\nk2=app\n")
                .unwrap(),
        )
        .with_vault()
        .build()
        .unwrap();
    assert_eq!(c.get::<String>("k").unwrap(), "sysprop");
    // The lookup of `%prod.k` goes through every source (Vault included) before `k`,
    // so Vault is queried; what matters is that the highest ordinal source gives the value.
    assert!(!mock.hits().is_empty());
    // 270 > 250: Vault beats the file.
    assert_eq!(c.get::<String>("j").unwrap(), "vault");
    assert_eq!(mock.hits().len(), 1);
}

#[test]
fn prefixes_several_paths_last_one_wins() {
    let mock = Mock::start();
    mock.route(
        "/v1/secret/data/base",
        200,
        &kv2(r#"{"foo":"base","only":"b"}"#),
    );
    mock.route("/v1/secret/data/app", 200, &kv2(r#"{"foo":"app"}"#));
    mock.route("/v1/secret/data/x/y", 200, &kv2(r#"{"foo":"pref"}"#));
    let c = build(
        &mock,
        &[
            ("quarkus.vault.secret-config-kv-path", "base,app"),
            ("quarkus.vault.secret-config-kv-path.broker", "x/y"),
        ],
    );
    assert_eq!(c.get::<String>("foo").unwrap(), "app");
    assert_eq!(c.get::<String>("only").unwrap(), "b");
    assert_eq!(c.get::<String>("broker.foo").unwrap(), "pref");
}

#[test]
fn kv_v1_mount_and_named_engines() {
    let mock = Mock::start();
    mock.route("/v1/kv1/cfg", 200, r#"{"data":{"a":"one"}}"#);
    mock.route("/v1/other/data/p", 200, &kv2(r#"{"b":"two"}"#));
    let c = build(
        &mock,
        &[
            ("quarkus.vault.kv-secret-engine-mount-path", "kv1"),
            ("quarkus.vault.kv-secret-engine-version", "1"),
            ("quarkus.vault.secret-config-kv-path", "cfg"),
            ("quarkus.vault.kv-secret-engine.e2.mount-path", "other"),
            (
                "quarkus.vault.kv-secret-engine.e2.secret-config-kv-path",
                "p",
            ),
        ],
    );
    assert_eq!(c.get::<String>("a").unwrap(), "one");
    assert_eq!(c.get::<String>("b").unwrap(), "two");
}

#[test]
fn non_string_null_and_structured_values() {
    let mock = Mock::start();
    mock.route(
        "/v1/secret/data/t",
        200,
        &kv2(r#"{"n":5,"b":true,"s":"x","nul":null,"l":[1],"o":{"k":1}}"#),
    );
    let c = build(&mock, &[("quarkus.vault.secret-config-kv-path", "t")]);
    assert_eq!(c.get::<i64>("n").unwrap(), 5);
    assert_eq!(c.get::<String>("b").unwrap(), "true");
    assert!(c.get_optional::<String>("nul").unwrap().is_none());
    assert!(c.get_optional::<String>("l").unwrap().is_none());
    assert!(c.get_optional::<String>("o").unwrap().is_none());
}

#[test]
fn zero_cache_period_reads_again() {
    let mock = Mock::start();
    mock.route("/v1/secret/data/a", 200, &kv2(r#"{"k":"1"}"#));
    let c = build(
        &mock,
        &[
            ("quarkus.vault.secret-config-kv-path", "a"),
            ("quarkus.vault.secret-config-cache-period", "0"),
        ],
    );
    assert_eq!(c.get::<String>("k").unwrap(), "1");
    mock.route("/v1/secret/data/a", 200, &kv2(r#"{"k":"2"}"#));
    assert_eq!(c.get::<String>("k").unwrap(), "2");
    // each property read queries `%prod.k` and `k`: with period 0 each one reads again
    assert!(mock.hits().len() >= 2);
}

#[test]
fn http_error_does_not_leak_the_token_and_cache_stays_empty() {
    let mock = Mock::start();
    mock.route(
        "/v1/secret/data/a",
        403,
        r#"{"errors":["permission denied"]}"#,
    );
    let c = build(&mock, &[("quarkus.vault.secret-config-kv-path", "a")]);
    let e = c.get::<String>("k").unwrap_err().to_string();
    assert!(e.contains("403") && e.contains("permission denied"), "{e}");
    assert!(!e.contains("s.token"), "{e}");
    // Like `quarkus-vault`: after the first failure the cache stays empty for the period.
    assert!(matches!(c.get::<String>("k"), Err(ConfigError::Missing(_))));
    assert_eq!(mock.hits().len(), 1);
}

#[test]
fn initial_retries() {
    let mock = Mock::start();
    // no route -> always 404; 3 attempts make 3 requests
    let c = build(
        &mock,
        &[
            ("quarkus.vault.secret-config-kv-path", "a"),
            ("quarkus.vault.mp-config-initial-attempts", "3"),
        ],
    );
    assert!(c.get::<String>("k").is_err());
    assert_eq!(mock.hits().len(), 3);
}

#[test]
fn last_value_reused_if_refresh_fails_on_network() {
    let mut mock = Mock::start();
    mock.route("/v1/secret/data/a", 200, &kv2(r#"{"k":"1"}"#));
    let c = build(
        &mock,
        &[
            ("quarkus.vault.secret-config-kv-path", "a"),
            ("quarkus.vault.secret-config-cache-period", "0"),
        ],
    );
    assert_eq!(c.get::<String>("k").unwrap(), "1");
    mock.shutdown();
    assert_eq!(c.get::<String>("k").unwrap(), "1");
}

#[test]
fn no_source_without_url_or_with_vault() {
    let mock = Mock::start();
    let c = Config::builder()
        .system_properties([("quarkus.vault.secret-config-kv-path", "a")])
        .with_vault()
        .build()
        .unwrap();
    assert!(c.sources().iter().all(|s| s.name() != "VaultConfigSource"));
    let c = Config::builder()
        .system_properties([
            ("quarkus.vault.url", mock.url().as_str()),
            ("quarkus.vault.authentication.client-token", "t"),
        ])
        .build()
        .unwrap();
    assert!(c.sources().iter().all(|s| s.name() != "VaultConfigSource"));
    assert!(mock.hits().is_empty());
}

#[test]
fn missing_token() {
    let r = Config::builder()
        .system_properties([("quarkus.vault.url", "http://127.0.0.1:1")])
        .with_vault()
        .build();
    assert!(matches!(r, Err(ConfigError::Vault(m)) if m.contains("client-token")));
}

#[test]
fn token_can_come_from_an_expression() {
    let mock = Mock::start();
    mock.route("/v1/secret/data/a", 200, &kv2(r#"{"k":"1"}"#));
    let c = Config::builder()
        .env([("VAULT_TOKEN", "s.fromenv")])
        .system_properties([
            ("quarkus.vault.url", mock.url().as_str()),
            (
                "quarkus.vault.authentication.client-token",
                "${VAULT_TOKEN}",
            ),
            ("quarkus.vault.secret-config-kv-path", "a"),
        ])
        .with_vault()
        .build()
        .unwrap();
    assert_eq!(c.get::<String>("k").unwrap(), "1");
    assert_eq!(mock.hits()[0].1.as_deref(), Some("s.fromenv"));
}

#[test]
#[ignore = "manual: needs `bao server -dev` at http://127.0.0.1:8200; export VAULT_TOKEN and BAO_URL"]
fn against_real_openbao() {
    let url = std::env::var("BAO_URL").unwrap_or_else(|_| "http://127.0.0.1:8200".into());
    let token = std::env::var("VAULT_TOKEN").expect("set VAULT_TOKEN to the root token");
    let c = Config::builder()
        .system_properties([
            ("quarkus.vault.url", url.as_str()),
            ("quarkus.vault.authentication.client-token", token.as_str()),
            ("quarkus.vault.secret-config-kv-path", "trading/broker"),
        ])
        .with_vault()
        .build()
        .unwrap();
    let apikey: String = c.get("apikey").unwrap();
    assert!(!apikey.is_empty());
    println!("apikey read ({} characters)", apikey.len());
}

/// The `aes-gcm-nopadding` encryption key can live in OpenBao: the handler is initialized
/// lazily with the whole configuration (like `LazySecretKeysHandler`).
#[cfg(feature = "crypto")]
#[test]
fn aes_key_stored_in_openbao() {
    let mock = Mock::start();
    mock.route(
        "/v1/secret/data/app",
        200,
        &kv2(r#"{"smallrye.config.secret-handler.aes-gcm-nopadding.encryption-key":"TestKey-1"}"#),
    );
    let m: BTreeMap<String, String> = [
        ("quarkus.vault.url", mock.url().as_str()),
        ("quarkus.vault.authentication.client-token", "t"),
        ("quarkus.vault.secret-config-kv-path", "app"),
    ]
    .iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect();
    let secret = configbridge::aes_gcm_encrypt("TestKey-1", false, "1234").unwrap();
    let c = Config::builder()
        .system_properties(m)
        .source(
            ConfigSource::from_properties_str(
                "app",
                250,
                SourceKind::Map,
                &format!("pwd=${{aes-gcm-nopadding::{secret}}}\n"),
            )
            .unwrap(),
        )
        .with_aes_gcm_secret_handler()
        .with_vault()
        .build()
        .unwrap();
    assert_eq!(c.get::<String>("pwd").unwrap(), "1234");
}

/// If OpenBao is queried while building the configuration (here, reading `smallrye.config.secret-handlers`
/// because there is a discovered handler) and fails, `build()` returns the error instead of losing it.
#[cfg(feature = "crypto")]
#[test]
fn http_error_during_build_is_propagated() {
    let mock = Mock::start();
    mock.route(
        "/v1/secret/data/a",
        403,
        r#"{"errors":["permission denied"]}"#,
    );
    let m: BTreeMap<String, String> = [
        ("quarkus.vault.url", mock.url()),
        (
            "quarkus.vault.authentication.client-token",
            "s.token".into(),
        ),
        ("quarkus.vault.secret-config-kv-path", "a".into()),
    ]
    .into_iter()
    .map(|(a, b)| (a.to_string(), b))
    .collect();
    let e = Config::builder()
        .system_properties(m)
        .with_aes_gcm_secret_handler()
        .with_vault()
        .build()
        .err()
        .expect("build must fail")
        .to_string();
    assert!(e.contains("403") && e.contains("permission denied"), "{e}");
}
