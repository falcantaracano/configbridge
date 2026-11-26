//! Regression tests for the behaviors checked against SmallRye Config 3.17.2 (Quarkus 3.39.4) with
//! the Java oracle (`conformance/`). Each test names the oracle case it comes from.

use configbridge::{Config, ConfigBuilder, ConfigError, ConfigSource, SourceKind};

fn props(name: &str, ordinal: i32, text: &str) -> ConfigSource {
    ConfigSource::from_properties_str(name, ordinal, SourceKind::Map, text).unwrap()
}

fn build(sys: &[(&str, &str)], files: Vec<ConfigSource>) -> Config {
    let mut b = ConfigBuilder::new().system_properties(sys.iter().map(|(k, v)| (*k, *v)));
    for f in files {
        b = b.source(f);
    }
    b.build().unwrap()
}

fn get(c: &Config, k: &str) -> String {
    c.config_value(k).unwrap().unwrap().value
}

#[test]
fn smallrye_and_microprofile_profile_aliases() {
    // 03-profile-alias, 03b-profile-mp
    let f = || vec![props("a", 250, "k=base\n%dev.k=dev\n")];
    let c = build(&[("smallrye.config.profile", "dev")], f());
    assert_eq!(
        (c.profile_chain().to_vec(), get(&c, "k")),
        (vec!["dev".to_string()], "dev".to_string())
    );
    let c = build(&[("mp.config.profile", "dev")], f());
    assert_eq!(get(&c, "k"), "dev");
}

#[test]
fn parent_with_smallrye_name() {
    // 06b-parent-smallrye
    let c = build(
        &[("quarkus.profile", "dev")],
        vec![props(
            "a",
            250,
            "smallrye.config.profile.parent=common\n%common.q=q\n",
        )],
    );
    assert_eq!(c.profile_chain(), ["dev", "common"]);
    assert_eq!(get(&c, "q"), "q");
}

#[test]
fn ordinal_tie_earlier_source_wins_even_without_profile() {
    // 07d-ordinal-tie: plain in the source loaded first vs %dev in the later one, same ordinal.
    let c = build(
        &[("quarkus.profile", "dev")],
        vec![
            props("cfg", 250, "k=plain\n"),
            props("cp", 250, "%dev.k=profile\nk=plain-cp\n"),
        ],
    );
    assert_eq!(get(&c, "k"), "plain");
    // In the same source the profile one wins.
    let c = build(
        &[("quarkus.profile", "dev")],
        vec![props("cp", 250, "%dev.k=profile\nk=plain\n")],
    );
    assert_eq!(get(&c, "k"), "profile");
}

#[test]
fn first_profile_found_loses_to_plain_without_trying_the_rest() {
    // Same logic as ProfileConfigSourceInterceptor: only the first profile with a value is compared.
    let c = build(
        &[("quarkus.profile", "dev,test")],
        vec![
            props("high", 300, "k=plain\n"),
            props("low", 100, "%test.k=t\n%dev.k=d\n"),
        ],
    );
    assert_eq!(get(&c, "k"), "plain");
}

#[test]
fn config_ordinal_in_system_and_env() {
    // 14d-config-ordinal-sysprops, 14b-config-ordinal-env
    let c = ConfigBuilder::new()
        .system_properties([("config_ordinal", "10"), ("k", "sys")])
        .source(props("cp", 250, "k=cp\n"))
        .build()
        .unwrap();
    assert_eq!(get(&c, "k"), "cp");
    let c = ConfigBuilder::new()
        .env([("CONFIG_ORDINAL", "100"), ("K", "env")])
        .source(props("cp", 250, "k=cp\n"))
        .build()
        .unwrap();
    assert_eq!(get(&c, "k"), "cp");
}

#[test]
fn double_dollar_and_backslash_dollar() {
    // 09-escapes (the .properties parser already turns `\$` into `$`; this tests the value as read)
    let c = build(
        &[],
        vec![props(
            "a",
            250,
            "x=1\nb=$${x}\nc=\\\\${x}\nd=$$$${x}\ne=a$$b\ng=cost $5\n",
        )],
    );
    assert_eq!(get(&c, "b"), "${x}");
    assert_eq!(get(&c, "c"), "${x}"); // value `\${x}`: the backslash escapes the dollar
    assert_eq!(get(&c, "d"), "$${x}");
    assert_eq!(get(&c, "e"), "a$b");
    assert_eq!(get(&c, "g"), "cost $5");
}

#[test]
fn empty_value_in_expression_is_a_value() {
    // 10-empty-in-expression
    let c = build(
        &[],
        vec![props(
            "a",
            250,
            "a=\nb=${a:def}\nc=${a}\nd=x${a}y\ng=${a:${z:fb}}\n",
        )],
    );
    assert_eq!(get(&c, "b"), "");
    assert_eq!(get(&c, "c"), "");
    assert_eq!(get(&c, "d"), "xy");
    assert_eq!(get(&c, "g"), "");
}

#[test]
fn lenient_expression_syntax() {
    // 11-malformed-expression
    let c = build(
        &[],
        vec![props(
            "a",
            250,
            "x=1\ng=${x\nb=x${\nd=${}\ne=${:x}\nl=${ x }\nm=${nope\n",
        )],
    );
    assert_eq!(get(&c, "g"), "1");
    for k in ["b", "d", "e"] {
        assert!(
            matches!(c.config_value(k), Err(ConfigError::Expression { .. })),
            "{k}"
        );
    }
    for k in ["l", "m"] {
        assert!(c.config_value(k).is_err(), "{k}"); // key without value or default
    }
}

#[test]
fn defaults_expand_expressions() {
    // 18-default-values
    let c = build(&[], vec![props("a", 250, "y=1\n")]);
    assert_eq!(c.get_with_default::<String>("d1", "${y}").unwrap(), "1");
    assert_eq!(c.get_with_default::<i64>("d1", "${y}").unwrap(), 1);
    assert_eq!(
        c.get_with_default::<String>("d5", "${nope:z}").unwrap(),
        "z"
    );
    assert!(c.get_with_default::<String>("d4", "${nope}").is_err());
    assert_eq!(
        c.get_values_with_default::<String>("d1", "${y}").unwrap(),
        ["1"]
    );
}

#[test]
fn profile_files_have_base_ordinal_plus_one() {
    // 08-profile-file-ordinal / 08c: checked with real files in a temporary directory.
    let dir = std::env::temp_dir().join(format!("configbridge-profile-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("application.properties"), "a=base\n").unwrap();
    std::fs::write(dir.join("application-dev.properties"), "a=dev\n").unwrap();
    let c = ConfigBuilder::new()
        .system_properties([("quarkus.profile", "dev")])
        .properties_file(dir.join("application.properties"), 250, true)
        .build()
        .unwrap();
    let cv = c.config_value("a").unwrap().unwrap();
    assert_eq!((cv.value.as_str(), cv.source_ordinal), ("dev", 251));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn converters_like_smallrye() {
    // 16*-converters, 17-lists
    let c = build(
        &[],
        vec![props(
            "a",
            250,
            "i= 42 \nb1=si\nb2=true \nd1=1.5d\nd2=0x1p3\nd3=inf\nl1=,\nl2=a,,b\n",
        )],
    );
    assert_eq!(c.get::<i64>("i").unwrap(), 42);
    assert!(c.get::<bool>("b1").unwrap() && c.get::<bool>("b2").unwrap());
    assert_eq!(c.get::<f64>("d1").unwrap(), 1.5);
    assert_eq!(c.get::<f64>("d2").unwrap(), 8.0);
    assert!(c.get::<f64>("d3").is_err());
    assert!(matches!(
        c.get_values::<String>("l1"),
        Err(ConfigError::Missing(_))
    ));
    assert_eq!(c.get_values::<String>("l2").unwrap(), ["a", "b"]);
}
