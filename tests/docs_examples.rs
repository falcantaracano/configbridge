//! Tests derived from the examples of the SmallRye Config 3.17.2 documentation and of the Quarkus
//! configuration guide. Each test names its origin.
//!
//! Documentation typos and ambiguities are not encoded as expected behavior; the real behavior was
//! checked with the Java oracle (`conformance/`).

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use configbridge::{Config, ConfigBuilder, ConfigError, ConfigSource, SourceKind};

fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn file_src(name: &str, ordinal: i32, pairs: &[(&str, &str)]) -> ConfigSource {
    ConfigSource::new(name, ordinal, SourceKind::Map, map(pairs)).unwrap()
}

fn env_src(pairs: &[(&str, &str)]) -> ConfigSource {
    ConfigSource::env(pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())))
}

fn cfg(sources: Vec<ConfigSource>) -> Config {
    let mut b = ConfigBuilder::new();
    for s in sources {
        b = b.source(s);
    }
    b.build().unwrap()
}

/// Config with a single `application.properties` (250) and the given profile in system properties.
fn with_profile(profile: &str, props: &[(&str, &str)]) -> Config {
    cfg(vec![
        ConfigSource::system_properties([("quarkus.profile", profile)]),
        file_src("application.properties", 250, props),
    ])
}

struct TempDir(PathBuf);
impl TempDir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("srcfg-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
    fn write(&self, rel: &str, content: &str) {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// ---------------------------------------------------------------- sources and ordinals

#[test]
fn ordinal_precedence_env_beats_files() {
    // Getting Started: the environment (300) overrides application.properties (250) and
    // microprofile-config.properties (100).
    let c = cfg(vec![
        file_src(
            "microprofile-config.properties",
            100,
            &[("greeting.message", "mp"), ("only.mp", "x")],
        ),
        file_src(
            "application.properties",
            250,
            &[("greeting.message", "app")],
        ),
        env_src(&[("GREETING_MESSAGE", "env")]),
    ]);
    assert_eq!(c.get::<String>("greeting.message").unwrap(), "env");
    assert_eq!(c.get::<String>("only.mp").unwrap(), "x");
    let v = c.config_value("greeting.message").unwrap().unwrap();
    assert_eq!(v.source_ordinal, 300);
}

#[test]
fn default_source_order() {
    // 400 system > 300 environment > 295 .env > 260 config/ > 250 classpath > 100 microprofile
    let c = cfg(vec![
        file_src("mp", 100, &[("k", "100")]),
        file_src("cp", 250, &[("k", "250")]),
        file_src("config", 260, &[("k", "260")]),
        ConfigSource::from_properties_str(".env", 295, SourceKind::Env, "K=295").unwrap(),
        env_src(&[("K", "300")]),
        ConfigSource::system_properties([("k", "400")]),
    ]);
    assert_eq!(c.get::<i32>("k").unwrap(), 400);
    let c = cfg(vec![
        file_src("mp", 100, &[("k", "100")]),
        file_src("cp", 250, &[("k", "250")]),
        file_src("config", 260, &[("k", "260")]),
        ConfigSource::from_properties_str(".env", 295, SourceKind::Env, "K=295").unwrap(),
    ]);
    assert_eq!(c.get::<i32>("k").unwrap(), 295);
}

#[test]
fn config_ordinal_only_affects_its_source() {
    // Quarkus, "Locations": `config_ordinal` changes the ordinal of the source that defines it.
    let c = cfg(vec![
        file_src("a", 250, &[("k", "a")]),
        file_src("b", 100, &[("k", "b"), ("config_ordinal", "900")]),
    ]);
    assert_eq!(c.get::<String>("k").unwrap(), "b");
    assert_eq!(c.sources()[0].ordinal(), 900);
}

#[test]
fn at_equal_ordinal_first_added_source_wins() {
    let c = cfg(vec![
        file_src("first", 250, &[("k", "1")]),
        file_src("second", 250, &[("k", "2")]),
    ]);
    assert_eq!(c.get::<String>("k").unwrap(), "1");
}

// ---------------------------------------------------------------- environment variables

#[test]
fn env_lookup_exact_replaced_and_uppercase() {
    // Quarkus, "Environment variables"
    for var in ["foo.BAR.baz", "foo_BAR_baz", "FOO_BAR_BAZ"] {
        let c = cfg(vec![env_src(&[(var, "v")])]);
        assert_eq!(c.get::<String>("foo.BAR.baz").unwrap(), "v", "{var}");
    }
    // quotes, hyphens and indexes
    let c = cfg(vec![env_src(&[
        ("FOO__BAR__BAZ", "quotes"),
        ("FOO_BAR_BAZ", "hyphen"),
        ("FOO_BAR_0__BAZ", "index"),
    ])]);
    assert_eq!(c.get::<String>("foo.\"bar\".baz").unwrap(), "quotes");
    assert_eq!(c.get::<String>("foo.bar-baz").unwrap(), "hyphen");
    assert_eq!(c.get::<String>("foo.bar[0].baz").unwrap(), "index");
}

// ---------------------------------------------------------------- empty values, defaults, optionals

#[test]
fn empty_value_clears_the_property() {
    // Quarkus, "Clearing properties": `-Dremote.host=` over `remote.host=quarkus.io` => exception.
    let c = cfg(vec![
        ConfigSource::system_properties([("remote.host", "")]),
        file_src(
            "application.properties",
            250,
            &[("remote.host", "quarkus.io")],
        ),
    ]);
    assert!(matches!(
        c.get::<String>("remote.host"),
        Err(ConfigError::Missing(_))
    ));
    assert_eq!(c.get_optional::<String>("remote.host").unwrap(), None);
}

#[test]
fn defaults_and_optionals_as_in_quarkus_guide() {
    // Quarkus, "Default Values"
    let c = cfg(vec![file_src(
        "application.properties",
        250,
        &[("greeting.name", ""), ("greeting.suffix", "")],
    )]);
    // Optional + default + explicitly empty property => empty Optional (the default is not used)
    assert_eq!(
        c.get_optional_with_default::<String>("greeting.name", "x")
            .unwrap(),
        None
    );
    // Non optional + explicitly empty property => error, the default is not applied
    assert!(matches!(
        c.get_with_default::<String>("greeting.suffix", "!"),
        Err(ConfigError::Missing(_))
    ));
    // Missing property => default
    assert_eq!(
        c.get_with_default::<String>("does.not.exist", "!").unwrap(),
        "!"
    );
    assert_eq!(
        c.get_optional_with_default::<String>("does.not.exist", "!")
            .unwrap(),
        Some("!".to_string())
    );
    assert!(matches!(
        c.get::<String>("does.not.exist"),
        Err(ConfigError::Missing(_))
    ));
}

// ---------------------------------------------------------------- profiles

#[test]
fn profile_in_name_smallrye() {
    // SmallRye, "Profile aware properties"
    let props = [("http.port", "8080"), ("%dev.http.port", "8181")];
    assert_eq!(
        with_profile("dev", &props).get::<i32>("http.port").unwrap(),
        8181
    );
    assert_eq!(
        with_profile("prod", &props)
            .get::<i32>("http.port")
            .unwrap(),
        8080
    );
}

#[test]
fn profile_in_name_quarkus_bar_baz() {
    // Quarkus, 6.1
    let props = [("bar", "hello"), ("baz", "bonjour"), ("%dev.bar", "hallo")];
    let dev = with_profile("dev", &props);
    assert_eq!(dev.get::<String>("bar").unwrap(), "hallo");
    assert_eq!(dev.get::<String>("baz").unwrap(), "bonjour");
    let prod = with_profile("prod", &props);
    assert_eq!(prod.get::<String>("bar").unwrap(), "hello");
    assert_eq!(prod.get::<String>("baz").unwrap(), "bonjour");
}

#[test]
fn prod_when_no_profile_is_defined() {
    // Agreed design decision (Quarkus uses the build profile, which does not exist here).
    let c = cfg(vec![file_src(
        "a",
        250,
        &[("k", "base"), ("%prod.k", "prod"), ("%dev.k", "dev")],
    )]);
    assert_eq!(c.profiles(), ["prod"]);
    assert_eq!(c.get::<String>("k").unwrap(), "prod");
}

#[test]
fn multiple_profiles_last_one_wins() {
    // Quarkus 6.6 / SmallRye "Multiple Profiles". (The documentation writes the key as
    // `commom.prop` by mistake; `common.prop` is used here.)
    let c = with_profile(
        "common,dev",
        &[
            ("my.prop", "1234"),
            ("%common.my.prop", "1234"),
            ("%dev.my.prop", "5678"),
            ("%common.common.prop", "common"),
            ("%dev.dev.prop", "dev"),
            ("%test.test.prop", "test"),
        ],
    );
    assert_eq!(c.get::<String>("common.prop").unwrap(), "common");
    assert_eq!(c.get::<String>("dev.prop").unwrap(), "dev");
    assert_eq!(c.get::<String>("my.prop").unwrap(), "5678");
    assert!(matches!(
        c.get::<String>("test.prop"),
        Err(ConfigError::Missing(_))
    ));
}

#[test]
fn profile_list_key_and_most_specific_profile() {
    // Quarkus 6.6
    let c = with_profile(
        "dev",
        &[
            ("%prod,dev.my.prop", "1234"),
            ("%dev.my.prop", "5678"),
            ("%prod,dev.another.prop", "1234"),
        ],
    );
    assert_eq!(c.get::<String>("my.prop").unwrap(), "5678");
    assert_eq!(c.get::<String>("another.prop").unwrap(), "1234");
    // and it does not apply to other profiles
    let t = with_profile("test", &[("%prod,dev.another.prop", "1234")]);
    assert!(t.get_optional::<String>("another.prop").unwrap().is_none());
}

#[test]
fn parent_profile_quarkus_example() {
    // Quarkus 6.5
    let c = with_profile(
        "dev",
        &[
            ("quarkus.config.profile.parent", "common"),
            ("%common.quarkus.http.port", "9090"),
            ("%dev.quarkus.http.ssl-port", "9443"),
            ("quarkus.http.port", "8080"),
            ("quarkus.http.ssl-port", "8443"),
        ],
    );
    assert_eq!(c.profile_chain(), ["dev", "common"]);
    assert_eq!(c.get::<i32>("quarkus.http.port").unwrap(), 9090);
    assert_eq!(c.get::<i32>("quarkus.http.ssl-port").unwrap(), 9443);
}

#[test]
fn parent_profile_non_conflicting_properties_smallrye() {
    // SmallRye "Parent Profile": only the properties without conflict are checked
    // (the original `my.prop` example contradicts the text).
    let c = ConfigBuilder::new()
        .profile_keys("smallrye.config.profile", "smallrye.config.profile.parent")
        .source(ConfigSource::system_properties([
            ("smallrye.config.profile", "dev"),
            ("smallrye.config.profile.parent", "common"),
        ]))
        .source(file_src(
            "application.properties",
            250,
            &[
                ("%common.common.prop", "common"),
                ("%dev.dev.prop", "dev"),
                ("%test.test.prop", "test"),
            ],
        ))
        .build()
        .unwrap();
    assert_eq!(c.get::<String>("common.prop").unwrap(), "common");
    assert_eq!(c.get::<String>("dev.prop").unwrap(), "dev");
    assert!(c.get_optional::<String>("test.prop").unwrap().is_none());
}

#[test]
fn multilevel_parent_profile() {
    // SmallRye "Multi-level Hierarchy"
    let b = ConfigBuilder::new()
        .profile_keys("smallrye.config.profile", "smallrye.config.profile.parent")
        .source(ConfigSource::system_properties([(
            "smallrye.config.profile",
            "child",
        )]))
        .source(file_src(
            "application.properties",
            250,
            &[
                ("%child.smallrye.config.profile.parent", "parent"),
                ("%parent.smallrye.config.profile.parent", "grandparent"),
                (
                    "%grandparent.smallrye.config.profile.parent",
                    "greatgrandparent",
                ),
                ("%greatgrandparent.smallrye.config.profile.parent", "end"),
            ],
        ));
    let c = b.build().unwrap();
    assert_eq!(
        c.profile_chain(),
        ["child", "parent", "grandparent", "greatgrandparent", "end"]
    );
}

#[test]
fn profile_value_in_lower_ordinal_source_is_ignored() {
    // SmallRye "Priority": a profile value only counts if its source ordinal is >= that of the name
    // without profile, so a lower source cannot set a profile value that cannot be overridden.
    // (Interpretation: the text of the example mixes names.)
    let c = cfg(vec![
        ConfigSource::system_properties([("quarkus.profile", "dev")]),
        file_src("main.properties", 1000, &[("http.port", "8080")]),
        file_src("profile.properties", 100, &[("%dev.http.port", "8181")]),
    ]);
    assert_eq!(c.get::<i32>("http.port").unwrap(), 8080);
}

#[test]
fn profile_in_dot_env_and_environment() {
    // Quarkus 6.1: in `.env` profiles are written `_DEV_QUARKUS_HTTP_PORT`
    let dot_env = ConfigSource::from_properties_str(
        ".env",
        295,
        SourceKind::Env,
        "QUARKUS_HTTP_PORT=9090\n_DEV_QUARKUS_HTTP_PORT=8181\n",
    )
    .unwrap();
    let c = cfg(vec![
        ConfigSource::system_properties([("quarkus.profile", "dev")]),
        dot_env.clone(),
    ]);
    assert_eq!(c.get::<i32>("quarkus.http.port").unwrap(), 8181);
    let c = cfg(vec![
        ConfigSource::system_properties([("quarkus.profile", "prod")]),
        dot_env,
    ]);
    assert_eq!(c.get::<i32>("quarkus.http.port").unwrap(), 9090);
}

#[test]
fn plain_env_var_beats_a_file_profile() {
    // Consequence of the ordinal rule: QUARKUS_HTTP_PORT (300) > %dev.quarkus.http.port (250)
    let c = cfg(vec![
        ConfigSource::system_properties([("quarkus.profile", "dev")]),
        env_src(&[("QUARKUS_HTTP_PORT", "7000")]),
        file_src(
            "application.properties",
            250,
            &[
                ("quarkus.http.port", "9090"),
                ("%dev.quarkus.http.port", "8181"),
            ],
        ),
    ]);
    assert_eq!(c.get::<i32>("quarkus.http.port").unwrap(), 7000);
}

// ---------------------------------------------------------------- per-profile files

#[test]
fn profile_files_beat_profiles_of_the_main_file() {
    // Quarkus 6.4
    let d = TempDir::new("profile-files");
    d.write(
        "application.properties",
        "quarkus.http.port=9090\n%staging.quarkus.http.test-port=9091\n",
    );
    d.write(
        "application-staging.properties",
        "quarkus.http.port=9190\nquarkus.http.test-port=9191\n",
    );
    let build = |profile: &str| {
        ConfigBuilder::new()
            .system_properties([("quarkus.profile", profile)])
            .default_files(&d.0.join("cwd"), &[d.0.clone()])
            .build()
            .unwrap()
    };
    let staging = build("staging");
    assert_eq!(staging.get::<i32>("quarkus.http.port").unwrap(), 9190);
    assert_eq!(staging.get::<i32>("quarkus.http.test-port").unwrap(), 9191);
    let prod = build("prod");
    assert_eq!(prod.get::<i32>("quarkus.http.port").unwrap(), 9090);
    assert!(
        prod.get_optional::<i32>("quarkus.http.test-port")
            .unwrap()
            .is_none()
    );
}

#[test]
fn profile_file_requires_the_base_file() {
    // Quarkus 6.4: application.properties must exist (even if empty)
    let d = TempDir::new("profile-without-base");
    d.write("application-staging.properties", "k=profile\n");
    let c = ConfigBuilder::new()
        .system_properties([("quarkus.profile", "staging")])
        .default_files(&d.0.join("cwd"), &[d.0.clone()])
        .build()
        .unwrap();
    assert!(c.get_optional::<String>("k").unwrap().is_none());
    d.write("application.properties", "");
    let c = ConfigBuilder::new()
        .system_properties([("quarkus.profile", "staging")])
        .default_files(&d.0.join("cwd"), &[d.0.clone()])
        .build()
        .unwrap();
    assert_eq!(c.get::<String>("k").unwrap(), "profile");
}

#[test]
fn profile_file_cannot_activate_profiles() {
    // Quarkus 6.4: do not use per-profile files to set quarkus.profile
    let d = TempDir::new("profile-bootstrap");
    d.write("application.properties", "k=base\n%dev.k=dev\n");
    d.write("application-dev.properties", "quarkus.profile=dev\n");
    let c = ConfigBuilder::new()
        .default_files(&d.0.join("cwd"), &[d.0.clone()])
        .build()
        .unwrap();
    assert_eq!(c.profiles(), ["prod"]);
    assert_eq!(c.get::<String>("k").unwrap(), "base");
}

#[test]
fn default_files_config_dir_dot_env_and_microprofile() {
    let d = TempDir::new("defaults");
    d.write("cwd/.env", "FROM_ENV_FILE=dotenv\nSHARED=dotenv\n");
    d.write(
        "cwd/config/application.properties",
        "shared=config\nonly.config=1\n",
    );
    d.write(
        "res/application.properties",
        "shared=classpath\nonly.cp=1\n",
    );
    d.write(
        "res/META-INF/microprofile-config.properties",
        "shared=mp\nonly.mp=1\n",
    );
    let c = ConfigBuilder::new()
        .default_files(&d.0.join("cwd"), &[d.0.join("res")])
        .build()
        .unwrap();
    assert_eq!(c.get::<String>("from.env.file").unwrap(), "dotenv");
    assert_eq!(c.get::<String>("shared").unwrap(), "dotenv"); // .env (295) > config/ (260)
    assert_eq!(c.get::<String>("only.config").unwrap(), "1");
    assert_eq!(c.get::<String>("only.cp").unwrap(), "1");
    assert_eq!(c.get::<String>("only.mp").unwrap(), "1");
    let sources: Vec<i32> = c.sources().iter().map(|s| s.ordinal()).collect();
    assert_eq!(sources, [295, 260, 250, 100]);
}

// ---------------------------------------------------------------- expressions

#[test]
fn simple_expression() {
    // SmallRye "Property Expressions"
    let c = cfg(vec![file_src(
        "a",
        250,
        &[
            ("remote.host", "smallrye.io"),
            ("callable.url", "https://${remote.host}/"),
        ],
    )]);
    assert_eq!(
        c.get::<String>("callable.url").unwrap(),
        "https://smallrye.io/"
    );
}

#[test]
fn expression_with_default_composed_and_multiple() {
    let c = cfg(vec![file_src(
        "a",
        250,
        &[
            ("a", "1"),
            ("with.default", "${does.not.exist:fallback}"),
            ("compose", "b"),
            ("my.propb", "composed"),
            ("composed", "${my.prop${compose}}"),
            ("multiple", "${a}${a}-${a}"),
        ],
    )]);
    assert_eq!(c.get::<String>("with.default").unwrap(), "fallback");
    assert_eq!(c.get::<String>("composed").unwrap(), "composed");
    assert_eq!(c.get::<String>("multiple").unwrap(), "11-1");
}

#[test]
fn expression_without_value_or_default_fails() {
    let c = cfg(vec![file_src("a", 250, &[("x", "${does.not.exist}")])]);
    assert!(matches!(
        c.get::<String>("x"),
        Err(ConfigError::Expression { .. })
    ));
}

#[test]
fn expression_with_env_var_and_nested_default() {
    // Quarkus 7.1: `application.host=${HOST:${remote.host}}`
    let props = [
        ("remote.host", "quarkus.io"),
        ("application.host", "${HOST:${remote.host}}"),
    ];
    let sin_env = cfg(vec![file_src("a", 250, &props)]);
    assert_eq!(
        sin_env.get::<String>("application.host").unwrap(),
        "quarkus.io"
    );
    let con_env = cfg(vec![
        env_src(&[("HOST", "member")]),
        file_src("a", 250, &props),
    ]);
    assert_eq!(con_env.get::<String>("application.host").unwrap(), "member");
    // The default is lazy: if HOST exists, `remote.host` is not even evaluated.
    let lazy = cfg(vec![
        env_src(&[("HOST", "h")]),
        file_src("a", 250, &[("application.host", "${HOST:${remote.host}}")]),
    ]);
    assert_eq!(lazy.get::<String>("application.host").unwrap(), "h");
}

#[test]
fn expression_resolves_with_profile_and_across_sources() {
    // Quarkus 7: database URL per profile, with the expanded value in another source
    let c = cfg(vec![
        ConfigSource::system_properties([("quarkus.profile", "dev")]),
        file_src(
            "application.properties",
            250,
            &[
                ("%dev.application.server", "localhost"),
                ("application.server", "remotehost"),
                (
                    "quarkus.datasource.jdbc.url",
                    "jdbc:mysql://${application.server}:3306/mydatabase?useSSL=false",
                ),
            ],
        ),
        file_src(
            "microprofile-config.properties",
            100,
            &[("other", "${application.server}")],
        ),
    ]);
    assert_eq!(
        c.get::<String>("quarkus.datasource.jdbc.url").unwrap(),
        "jdbc:mysql://localhost:3306/mydatabase?useSSL=false"
    );
    assert_eq!(c.get::<String>("other").unwrap(), "localhost");
}

#[test]
fn unexpanded_value() {
    // `Expressions.withoutExpansion`
    let c = cfg(vec![file_src(
        "a",
        250,
        &[("callable.url", "https://${remote.host}/")],
    )]);
    assert_eq!(
        c.raw_config_value("callable.url").unwrap().value,
        "https://${remote.host}/"
    );
}

#[test]
fn cyclic_expressions_fail() {
    let c = cfg(vec![file_src("a", 250, &[("a", "${b}"), ("b", "${a}")])]);
    assert!(matches!(
        c.get::<String>("a"),
        Err(ConfigError::ExpressionDepth(_))
    ));
}

#[test]
fn secret_key_without_handler_fails() {
    let c = cfg(vec![file_src(
        "a",
        250,
        &[("my.secret", "${aes-gcm-nopadding::abc}")],
    )]);
    assert!(matches!(
        c.get::<String>("my.secret"),
        Err(ConfigError::SecretHandlerNotFound(h)) if h == "aes-gcm-nopadding"
    ));
}

// ---------------------------------------------------------------- types

#[test]
fn type_and_list_conversion() {
    let c = cfg(vec![file_src(
        "a",
        250,
        &[
            ("n", "42"),
            ("f", "1.5"),
            ("b", "YES"),
            ("l", "dog,cat,turtle"),
            ("bad", "abc"),
        ],
    )]);
    assert_eq!(c.get::<i64>("n").unwrap(), 42);
    assert_eq!(c.get::<f64>("f").unwrap(), 1.5);
    assert!(c.get::<bool>("b").unwrap());
    assert_eq!(
        c.get_values::<String>("l").unwrap(),
        ["dog", "cat", "turtle"]
    );
    assert!(matches!(
        c.get::<i32>("bad"),
        Err(ConfigError::Convert { .. })
    ));
}

// ---------------------------------------------------------------- operation

#[test]
fn effective_configuration_dump() {
    let c = cfg(vec![
        ConfigSource::system_properties([("quarkus.profile", "dev")]),
        env_src(&[("ONLY_ENV", "x")]),
        file_src(
            "application.properties",
            250,
            &[("k", "base"), ("%dev.k", "dev"), ("%prod.only.prod", "p")],
        ),
    ]);
    let dump = c.effective_config();
    let names: Vec<&str> = dump.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"k"));
    assert!(names.contains(&"quarkus.profile"));
    assert!(
        !names.contains(&"only.prod"),
        "an inactive profile contributes no effective name"
    );
    let k = dump
        .iter()
        .find(|(n, _)| n == "k")
        .unwrap()
        .1
        .as_ref()
        .unwrap();
    assert_eq!(
        (k.value.as_str(), k.source_name.as_str(), k.source_ordinal),
        ("dev", "application.properties", 250)
    );
}
