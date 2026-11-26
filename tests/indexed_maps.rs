//! Indexed properties and maps. Each test names the oracle case (`conformance/cases/3x..4x`)
//! that checks it against SmallRye Config 3.17.2.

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

fn list_of(c: &Config, n: &str) -> Vec<String> {
    c.get_values::<String>(n).unwrap()
}

#[test]
fn numeric_order_and_gaps() {
    // 31-indexed-order-gaps
    let c = build(
        &[],
        vec![props("a", 250, "l[2]=c\nl[0]=a\nl[10]=z\nl[1]=b\n")],
    );
    assert_eq!(list_of(&c, "l"), ["a", "b", "c", "z"]);
    assert_eq!(c.indexed_properties("l"), ["l[0]", "l[1]", "l[2]", "l[10]"]);
    assert_eq!(c.indexed_properties_indexes("l"), [0, 1, 2, 10]);
}

#[test]
fn indexed_against_commas_by_ordinal() {
    // 32a, 32b, 32c
    let c = build(
        &[],
        vec![
            props("cp", 250, "l[0]=a\nl[1]=b\n"),
            props("cfg", 260, "l=x,y,z\n"),
        ],
    );
    assert_eq!(list_of(&c, "l"), ["x", "y", "z"]);
    let c = build(
        &[],
        vec![props("cp", 250, "l=x,y,z\n"), props("cfg", 260, "l[0]=a\n")],
    );
    assert_eq!(list_of(&c, "l"), ["a"]);
    let c = build(&[], vec![props("cp", 250, "l=x,y,z\nl[0]=a\nl[1]=b\n")]);
    assert_eq!(list_of(&c, "l"), ["a", "b"]);
}

#[test]
fn indexed_with_profiles() {
    // 33-indexed-profile
    let c = build(
        &[("quarkus.profile", "dev")],
        vec![props(
            "a",
            250,
            "l[0]=base0\nl[1]=base1\n%dev.l[0]=dev0\n%dev.l[2]=dev2\n%test.l[3]=test3\n",
        )],
    );
    assert_eq!(list_of(&c, "l"), ["dev0", "base1", "dev2"]);
}

#[test]
fn empty_indexed_element_is_missing() {
    // 34-indexed-empty-spaces
    let c = build(&[], vec![props("a", 250, "l[0]=a\nl[1]=\n")]);
    assert!(matches!(
        c.get_values::<String>("l"),
        Err(ConfigError::Missing(_))
    ));
}

#[test]
fn valid_index_forms() {
    // 36, 37
    let c = build(
        &[],
        vec![props(
            "a",
            250,
            "a[x]=1\nb[0=2\nc[0]x=3\nd[]=4\ne[0].=5\nf[01]=6\ng[0][1]=7\np[0]=a\np[0].x=b\nq[0].x=1\nq[0]=2\n",
        )],
    );
    for n in ["a", "b", "c", "d", "e", "g", "g[0]"] {
        assert!(c.indexed_properties(n).is_empty(), "{n}");
    }
    assert_eq!(c.indexed_properties("f"), ["f[01]"]);
    // The simple form is kept over the nested one, whatever the order.
    assert_eq!(c.indexed_properties("p"), ["p[0]"]);
    assert_eq!(c.indexed_properties("q"), ["q[0]"]);
}

#[test]
fn indexed_beats_default() {
    // 38-indexed-with-default
    let c = build(&[], vec![props("a", 250, "l[0]=x\n")]);
    assert_eq!(
        c.get_values_with_default::<String>("l", "a,b").unwrap(),
        ["x"]
    );
    assert_eq!(
        c.get_values_with_default::<String>("d", "p,q").unwrap(),
        ["p", "q"]
    );
}

#[test]
fn map_by_prefix_and_quotes() {
    // 40-map-basic, 41-map-quotes
    let c = build(
        &[],
        vec![props(
            "a",
            250,
            "m.a=1\nm.b=2\nm.c.d=3\nm.=x\nmm.x=9\nq.\"a.b\"=1\nq.\"k\".z=3\nq.p.\"r\"=4\n",
        )],
    );
    let m = c.get_map::<String>("m").unwrap();
    assert_eq!(m.keys().collect::<Vec<_>>(), ["a", "b", "c.d"]);
    assert_eq!(c.get_map::<i32>("m.c").unwrap()["d"], 3);
    let q = c.get_map::<String>("q").unwrap();
    assert_eq!(q.keys().collect::<Vec<_>>(), ["\"k\".z", "a.b", "p.\"r\""]);
    assert!(matches!(
        c.get_map::<String>("none"),
        Err(ConfigError::Missing(_))
    ));
}

#[test]
fn legacy_map_format() {
    // 42-map-legacy, 46-map-prefix-beats-legacy
    let c = build(
        &[],
        vec![props(
            "a",
            250,
            "m=a=1;b=2\nm2=a\\\\=b=1\\\\;2;\"q\"=x\nm3=noequals\nm4=;a=1\nm5=a=1;;b=2\nm6=a=1;\nn=a=1\nn.b=2\n",
        )],
    );
    assert_eq!(c.get_map::<String>("m").unwrap()["b"], "2");
    let m2 = c.get_map::<String>("m2").unwrap();
    assert_eq!((m2["a=b"].as_str(), m2["q"].as_str()), ("1;2", "x"));
    for n in ["m3", "m4", "m5"] {
        assert!(
            matches!(c.get_map::<String>(n), Err(ConfigError::Convert { .. })),
            "{n}"
        );
    }
    assert_eq!(c.get_map::<String>("m6").unwrap().len(), 1);
    assert_eq!(
        c.get_map::<String>("n").unwrap().keys().collect::<Vec<_>>(),
        ["b"]
    );
}

#[test]
fn map_with_profiles_and_sources() {
    // 43, 47
    let c = build(
        &[("quarkus.profile", "dev"), ("m.c", "sys")],
        vec![
            props(
                "cp",
                250,
                "m.a=base\n%dev.m.a=dev\n%dev.m.b=onlydev\n%test.m.z=nope\nm.c=cp\n",
            ),
            props("cfg", 260, "m.b=cfg\n"),
        ],
    );
    let m = c.get_map::<String>("m").unwrap();
    let v: Vec<_> = m.iter().map(|(k, v)| format!("{k}={v}")).collect();
    assert_eq!(v, ["a=dev", "b=cfg", "c=sys"]);
}

#[test]
fn map_of_lists() {
    // 48-map-of-lists
    let c = build(
        &[],
        vec![props(
            "a",
            250,
            "ml.a=1,2\nml.b[0]=x\nml.b[1]=y\nml.c=z\nml2=a=1,2;b=3\n",
        )],
    );
    let m = c.get_map_lists::<String>("ml").unwrap();
    assert_eq!(m["a"], ["1", "2"]);
    assert_eq!(m["b"], ["x", "y"]);
    assert_eq!(m["c"], ["z"]);
    assert_eq!(c.get_map_lists::<String>("ml2").unwrap()["b"], ["3"]);
}
