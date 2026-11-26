//! Conformance of this crate against a real SmallRye (Quarkus 3.39.4 / SmallRye Config 3.17.2).
//!
//! 1. Runs every case of `conformance/cases/*` with this library and writes `conformance/rust.tsv`.
//! 2. If `conformance/java.tsv` exists (written by the Java oracle), compares both and writes
//!    `conformance/report.txt`. Differences are shown but do not fail the test, except with
//!    `CONFORMANCE_STRICT=1`.
//!
//!   cargo test --test conformance -- --nocapture

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use configbridge::{Config, ConfigBuilder, ConfigError, ConfigMapping, SecretKeysHandler};

const LIST_SEP: char = '\u{1f}';
const ITEM_SEP: char = '\u{1e}';

struct Case {
    topic: String,
    sys: Vec<(String, String)>,
    env: Vec<(String, String)>,
    defaults: Vec<(String, String)>,
    mappings: Vec<(String, String)>,
    queries: Vec<String>,
}

fn read_case(path: &Path) -> Case {
    let text = fs::read_to_string(path).unwrap();
    let mut c = Case {
        topic: String::new(),
        sys: vec![],
        env: vec![],
        defaults: vec![],
        mappings: vec![],
        queries: vec![],
    };
    for line in text.lines() {
        if let Some(p) = line.strip_prefix("# topic: ") {
            c.topic = p.to_string();
            continue;
        }
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let (cmd, rest) = line.split_once(' ').unwrap();
        let kv = |r: &str| {
            let (k, v) = r.split_once('=').unwrap();
            (k.to_string(), v.to_string())
        };
        match cmd {
            "sys" => c.sys.push(kv(rest)),
            "env" => c.env.push(kv(rest)),
            "default" => c.defaults.push(kv(rest)),
            "mapping" => {
                let (n, p) = rest.split_once(' ').unwrap();
                c.mappings.push((n.to_string(), p.to_string()));
            }
            "q" => c.queries.push(rest.to_string()),
            _ => panic!("unknown directive: {line}"),
        }
    }
    c
}

/// Same escaping as the Java oracle.
fn escape(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\x{:02x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o
}

fn row(spec: &str, status: &str, value: &str, ordinal: &str, source: &str) -> String {
    format!(
        "{spec}\t{status}\t{}\t{ordinal}\t{}\n",
        escape(value),
        escape(source)
    )
}

fn error(spec: &str, e: &ConfigError) -> String {
    match e {
        ConfigError::Missing(_) => row(spec, "MISSING", "", "", ""),
        other => row(spec, "ERROR", &other.to_string(), "", ""),
    }
}

fn run(config: &Config, case: &Case, spec: &str) -> String {
    if spec == "profiles" {
        return row(spec, "OK", &config.profile_chain().join(","), "", "");
    }
    let (kind, name) = spec.split_once(' ').unwrap();
    let fallback = case
        .defaults
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str());

    macro_rules! typed {
        ($t:ty, $fmt:expr) => {{
            let r: Result<$t, ConfigError> = match fallback {
                Some(d) => config.get_with_default(name, d),
                None => config.get(name),
            };
            match r {
                Ok(v) => row(spec, "OK", &$fmt(v), "", ""),
                Err(e) => error(spec, &e),
            }
        }};
    }

    match kind {
        "s" | "raw" => {
            let r = if kind == "raw" {
                Ok(config.raw_config_value(name))
            } else {
                config.config_value(name)
            };
            match r {
                Ok(Some(cv)) => row(
                    spec,
                    "OK",
                    &cv.value,
                    &cv.source_ordinal.to_string(),
                    &cv.source_name,
                ),
                Ok(None) => match fallback {
                    // Like @ConfigProperty(defaultValue=...): only used if the property does not exist.
                    Some(d) => match config.get_with_default::<String>(name, d) {
                        // Like SmallRye: the default lives in `DefaultValuesConfigSource`
                        // with ordinal Integer.MIN_VALUE.
                        Ok(v) => row(spec, "OK", &v, "-2147483648", "DefaultValuesConfigSource"),
                        Err(e) => error(spec, &e),
                    },
                    None => row(spec, "MISSING", "", "", ""),
                },
                Err(e) => error(spec, &e),
            }
        }
        "long" => typed!(i64, |v: i64| v.to_string()),
        "double" => typed!(f64, |v: f64| format!("{v:?}")),
        "bool" => typed!(bool, |v: bool| v.to_string()),
        "dur" => typed!(std::time::Duration, |v: std::time::Duration| v
            .as_nanos()
            .to_string()),
        "list" => {
            let r: Result<Vec<String>, ConfigError> = match fallback {
                Some(d) => config.get_values_with_default(name, d),
                None => config.get_values(name),
            };
            match r {
                Ok(v) => row(spec, "OK", &v.join(&LIST_SEP.to_string()), "", ""),
                Err(e) => error(spec, &e),
            }
        }
        "dump" => {
            let (mapping_kind, prefix) = name.split_once(' ').unwrap();
            match dump_mapping(config, mapping_kind, prefix) {
                Some(v) => row(spec, "OK", &v, "", ""),
                None => row(spec, "ERROR", "mapping-not-registered", "", ""),
            }
        }
        "idx" => row(
            spec,
            "OK",
            &config.indexed_properties(name).join(&LIST_SEP.to_string()),
            "",
            "",
        ),
        "map" => match config.get_map::<String>(name) {
            Ok(m) => {
                let l: Vec<String> = m.iter().map(|(k, v)| format!("{k}={v}")).collect();
                row(spec, "OK", &l.join(&LIST_SEP.to_string()), "", "")
            }
            Err(e) => error(spec, &e),
        },
        "mapl" => match config.get_map_lists::<String>(name) {
            Ok(m) => {
                let l: Vec<String> = m
                    .iter()
                    .map(|(k, v)| format!("{k}={}", v.join(&ITEM_SEP.to_string())))
                    .collect();
                row(spec, "OK", &l.join(&LIST_SEP.to_string()), "", "")
            }
            Err(e) => error(spec, &e),
        },
        _ => row(spec, "ERROR", "unknown-kind", "", ""),
    }
}

fn run_case(dir: &Path) -> String {
    let case = read_case(&dir.join("case.txt"));
    let cwd = dir.join("cwd");
    let mut resources: Vec<PathBuf> = vec![];
    for sub in ["classpath", "classpath2"] {
        let p = dir.join(sub);
        if p.is_dir() {
            resources.push(p);
        }
    }
    let mut builder = ConfigBuilder::new()
        .system_properties(case.sys.clone())
        .env(case.env.clone())
        .default_files(&cwd, &resources);
    // Mirror of `java-oracle/.../Handlers.java` (Java discovers them through `ServiceLoader`).
    for (name, f) in HANDLERS {
        builder = builder.with_discovered_secret_handler(Handler { name, f: *f });
    }
    // Java discovers it through `ServiceLoader` (`smallrye-config-crypto` dependency).
    builder = builder.with_aes_gcm_secret_handler();
    for (k, v) in &case.defaults {
        if k == configbridge::VALIDATE_UNKNOWN_KEY {
            builder = builder.validate_unknown(v == "true");
        }
    }
    for (name, prefix) in &case.mappings {
        builder = register_mapping(builder, name, prefix);
    }
    let built = builder.build();
    let mut out = String::new();
    match built {
        Err(e) => {
            for q in &case.queries {
                out.push_str(&row(q, "ERROR", &format!("build: {e}"), "", ""));
            }
        }
        Ok(config) => {
            for q in &case.queries {
                out.push_str(&run(&config, &case, q));
            }
        }
    }
    out
}

// ------------------------------------------------------------------ secret handlers
type Decode = fn(&str) -> Result<String, String>;

const HANDLERS: &[(&str, Decode)] = &[
    ("rev", |s| Ok(s.chars().rev().collect())),
    ("up", |s| Ok(s.to_uppercase())),
    ("echo", |s| Ok(s.to_string())),
    ("empty", |_| Ok(String::new())),
    ("boom", |_| Err("boom".to_string())),
];

struct Handler {
    name: &'static str,
    f: Decode,
}

impl SecretKeysHandler for Handler {
    fn name(&self) -> &str {
        self.name
    }
    fn decode(&self, secret: &str) -> Result<String, String> {
        (self.f)(secret)
    }
}

// ------------------------------------------------------------------ mapping catalog
// Mirror of `java-oracle/.../Mappings.java`: same fields (snake_case) and canonical dump with the
// Java method names in alphabetical order.

#[derive(ConfigMapping)]
struct Basic {
    host: String,
    #[config(default = "8080")]
    port: i32,
    api_key: Option<String>,
    #[config(name = "max-retries", default = "3")]
    retries: i32,
    tags: Vec<String>,
    nums: Option<Vec<i32>>,
    labels: BTreeMap<String, String>,
    #[config(default = "a,b")]
    dl: Vec<String>,
    ratio: Option<f64>,
    flag: Option<bool>,
}

#[derive(ConfigMapping)]
struct Tls {
    enabled: bool,
    #[config(default = "TLSv1.3")]
    protocol: String,
}

#[derive(ConfigMapping)]
struct Proxy {
    host: String,
    port: Option<i32>,
}

#[derive(ConfigMapping)]
struct Endpoint {
    url: String,
    #[config(default = "30")]
    timeout: i32,
}

#[derive(ConfigMapping)]
struct Hook {
    name: String,
}

#[derive(ConfigMapping)]
struct Common {
    #[config(default = "x")]
    label: String,
}

#[derive(ConfigMapping)]
struct Defaulted {
    host: String,
    #[config(default = "3128")]
    port: i32,
}

#[derive(ConfigMapping)]
struct Nested {
    #[config(group)]
    tls: Tls,
    #[config(group)]
    proxy: Option<Proxy>,
    #[config(group)]
    endpoints: BTreeMap<String, Endpoint>,
    #[config(group)]
    hooks: Vec<Hook>,
    #[config(group, parent_name)]
    common: Common,
}

#[derive(ConfigMapping)]
struct OptionalDefault {
    #[config(group)]
    cd: Option<Defaulted>,
}

#[derive(ConfigMapping)]
#[config_mapping(naming = "snake")]
struct Snake {
    max_retries: i32,
    by_name: BTreeMap<String, Vec<i32>>,
    two_words: Option<String>,
}

#[derive(ConfigMapping)]
#[config_mapping(naming = "verbatim")]
struct Verb {
    #[config(name = "maxRetries")]
    max_retries: i32,
}

fn register_mapping(b: ConfigBuilder, name: &str, prefix: &str) -> ConfigBuilder {
    match name {
        "Basic" => b.with_mapping_prefix::<Basic>(prefix),
        "Nested" => b.with_mapping_prefix::<Nested>(prefix),
        "OptionalDefault" => b.with_mapping_prefix::<OptionalDefault>(prefix),
        "Snake" => b.with_mapping_prefix::<Snake>(prefix),
        "Verb" => b.with_mapping_prefix::<Verb>(prefix),
        _ => panic!("unknown mapping: {name}"),
    }
}

fn v_opt<T>(v: &Option<T>, f: impl Fn(&T) -> String) -> String {
    match v {
        Some(x) => format!("Optional[{}]", f(x)),
        None => "Optional.empty".to_string(),
    }
}

fn v_list<T>(v: &[T], f: impl Fn(&T) -> String) -> String {
    format!("[{}]", v.iter().map(f).collect::<Vec<_>>().join(","))
}

fn v_map<T>(m: &BTreeMap<String, T>, f: impl Fn(&T) -> String) -> String {
    format!(
        "{{{}}}",
        m.iter()
            .map(|(k, v)| format!("{k}={}", f(v)))
            .collect::<Vec<_>>()
            .join(",")
    )
}

fn d_tls(t: &Tls) -> String {
    format!("Tls{{enabled={},protocol={}}}", t.enabled, t.protocol)
}
fn d_proxy(p: &Proxy) -> String {
    format!(
        "Proxy{{host={},port={}}}",
        p.host,
        v_opt(&p.port, |x| x.to_string())
    )
}
fn d_endpoint(e: &Endpoint) -> String {
    format!("Endpoint{{timeout={},url={}}}", e.timeout, e.url)
}
fn d_hook(h: &Hook) -> String {
    format!("Hook{{name={}}}", h.name)
}
fn d_common(c: &Common) -> String {
    format!("Common{{label={}}}", c.label)
}
fn d_defaulted(c: &Defaulted) -> String {
    format!("Defaulted{{host={},port={}}}", c.host, c.port)
}

fn dump_mapping(config: &Config, name: &str, prefix: &str) -> Option<String> {
    let s = |x: &String| x.clone();
    Some(match name {
        "Basic" => {
            let b = config.mapping_with_prefix::<Basic>(prefix)?;
            format!(
                "Basic{{apiKey={},dl={},flag={},host={},labels={},nums={},port={},ratio={},retries={},tags={}}}",
                v_opt(&b.api_key, s),
                v_list(&b.dl, s),
                v_opt(&b.flag, |x| x.to_string()),
                b.host,
                v_map(&b.labels, s),
                v_opt(&b.nums, |l| v_list(l, |x| x.to_string())),
                b.port,
                v_opt(&b.ratio, |x| format!("{x:?}")),
                b.retries,
                v_list(&b.tags, s),
            )
        }
        "Nested" => {
            let a = config.mapping_with_prefix::<Nested>(prefix)?;
            format!(
                "Nested{{common={},endpoints={},hooks={},proxy={},tls={}}}",
                d_common(&a.common),
                v_map(&a.endpoints, d_endpoint),
                v_list(&a.hooks, d_hook),
                v_opt(&a.proxy, d_proxy),
                d_tls(&a.tls),
            )
        }
        "OptionalDefault" => {
            let c = config.mapping_with_prefix::<OptionalDefault>(prefix)?;
            format!("OptionalDefault{{cd={}}}", v_opt(&c.cd, d_defaulted))
        }
        "Snake" => {
            let c = config.mapping_with_prefix::<Snake>(prefix)?;
            format!(
                "Snake{{byName={},maxRetries={},twoWords={}}}",
                v_map(&c.by_name, |l| v_list(l, |x| x.to_string())),
                c.max_retries,
                v_opt(&c.two_words, s),
            )
        }
        "Verb" => {
            let c = config.mapping_with_prefix::<Verb>(prefix)?;
            format!("Verb{{maxRetries={}}}", c.max_retries)
        }
        _ => return None,
    })
}

// ------------------------------------------------------------------ comparison

#[derive(Debug, Clone, PartialEq)]
struct Row {
    status: String,
    value: String,
    ordinal: String,
    source: String,
}

type Table = BTreeMap<String, Vec<(String, Row)>>; // case -> [(query, row)] en order

fn read_tsv(path: &Path) -> Table {
    let mut t: Table = BTreeMap::new();
    let text = fs::read_to_string(path).unwrap();
    for l in text.lines() {
        let c: Vec<&str> = l.split('\t').collect();
        if c.len() < 6 {
            continue;
        }
        t.entry(c[0].to_string()).or_default().push((
            c[1].to_string(),
            Row {
                status: c[2].to_string(),
                value: c[3].to_string(),
                ordinal: c[4].to_string(),
                source: c[5].to_string(),
            },
        ));
    }
    t
}

fn equivalent(spec: &str, j: &Row, r: &Row) -> bool {
    if j.status != r.status {
        return false;
    }
    if j.status != "OK" {
        return true; // error messages are not compared
    }
    let value_ok = if spec.starts_with("double ") {
        match (j.value.parse::<f64>(), r.value.parse::<f64>()) {
            (Ok(a), Ok(b)) => a == b || (a.is_nan() && b.is_nan()),
            _ => j.value == r.value,
        }
    } else {
        j.value == r.value
    };
    let ordinal_ok =
        !(spec.starts_with("s ") || spec.starts_with("raw ")) || j.ordinal == r.ordinal;
    value_ok && ordinal_ok
}

fn describe(f: &Row) -> String {
    match f.status.as_str() {
        "OK" if f.ordinal.is_empty() => format!("OK '{}'", f.value),
        "OK" => format!("OK '{}' (ordinal {})", f.value, f.ordinal),
        "ERROR" => format!("ERROR [{}]", f.value),
        other => other.to_string(),
    }
}

#[test]
fn conformance() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("conformance");
    let cases = root.join("cases");
    assert!(cases.is_dir(), "{} does not exist", cases.display());

    let mut dirs: Vec<PathBuf> = fs::read_dir(&cases)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();

    let mut rust_tsv = String::new();
    for d in &dirs {
        let name = d.file_name().unwrap().to_string_lossy().to_string();
        for line in run_case(d).lines() {
            rust_tsv.push_str(&format!("{name}\t{line}\n"));
        }
    }
    fs::write(root.join("rust.tsv"), &rust_tsv).unwrap();
    println!(
        "rust.tsv written: {} rows, {} cases",
        rust_tsv.lines().count(),
        dirs.len()
    );

    let java_path = root.join("java.tsv");
    if !java_path.exists() {
        println!("(no conformance/java.tsv: run the Java oracle first)");
        return;
    }

    let java = read_tsv(&java_path);
    let rust = read_tsv(&root.join("rust.tsv"));
    let mut report = String::new();
    let (mut total, mut diffs) = (0usize, 0usize);
    for d in &dirs {
        let name = d.file_name().unwrap().to_string_lossy().to_string();
        let case = read_case(&d.join("case.txt"));
        let jf = java.get(&name);
        let rf = rust.get(&name).cloned().unwrap_or_default();
        let Some(jf) = jf else {
            let _ = writeln!(report, "[{name}] NO JAVA RESULTS");
            diffs += rf.len();
            total += rf.len();
            continue;
        };
        let mut lines = String::new();
        for (spec, j) in jf {
            total += 1;
            match rf.iter().find(|(s, _)| s == spec) {
                None => {
                    diffs += 1;
                    let _ = writeln!(lines, "    {spec}: missing in Rust");
                }
                Some((_, r)) if !equivalent(spec, j, r) => {
                    diffs += 1;
                    let _ = writeln!(
                        lines,
                        "    {spec}\n        Java: {}\n        Rust: {}",
                        describe(j),
                        describe(r)
                    );
                }
                _ => {}
            }
        }
        if !lines.is_empty() {
            let _ = writeln!(report, "[{name}]  (topic: {})", case.topic);
            report.push_str(&lines);
        }
    }
    let summary = format!("{total} queries, {diffs} differences\n");
    report.push_str(&summary);
    fs::write(root.join("report.txt"), &report).unwrap();
    println!("{report}");
    if std::env::var("CONFORMANCE_STRICT").is_ok() {
        assert_eq!(
            diffs, 0,
            "there are differences with SmallRye (see conformance/report.txt)"
        );
    }
}
