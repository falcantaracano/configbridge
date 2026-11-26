#!/usr/bin/env python3
"""Generates conformance/cases/*. Usage: gen_cases.py <target_directory>"""
import os, shutil, sys

CASES = []
def case(name, topic, desc, files=None, sys_=None, env=None, defaults=None, q=None, maps=None):
    CASES.append(dict(name=name, topic=topic, desc=desc, files=files or {},
                      sys=sys_ or {}, env=env or {}, defaults=defaults or {}, q=q or [],
                      maps=maps or []))

CP = "classpath/application.properties"
CFG = "cwd/config/application.properties"
ENVF = "cwd/.env"

case("01-default-profile", "base", "No explicit profile: the default profile is prod.",
     {CP: "k=base\n%dev.k=dev\n%prod.k=prod\n%test.k=test\nsolo.dev=x\n%dev.only.dev=d\n"},
     q=["profiles", "s k", "s only.dev"])

case("02-profile-sysprop", "base", "quarkus.profile from a system property.",
     {CP: "k=base\n%dev.k=dev\n%test.k=test\n"},
     sys_={"quarkus.profile": "dev"}, q=["profiles", "s k"])

case("03-profile-alias", "base", "smallrye.config.profile and mp.config.profile as aliases of quarkus.profile.",
     {CP: "k=base\n%dev.k=dev\n%test.k=test\n"},
     sys_={"smallrye.config.profile": "dev"},
     q=["profiles", "s k"])

case("03b-profile-mp", "base", "mp.config.profile.",
     {CP: "k=base\n%dev.k=dev\n"},
     sys_={"mp.config.profile": "dev"}, q=["profiles", "s k"])

case("03c-profile-env", "base", "Profile from the QUARKUS_PROFILE and SMALLRYE_CONFIG_PROFILE environment variables.",
     {CP: "k=base\n%dev.k=dev\n%test.k=test\n"},
     env={"QUARKUS_PROFILE": "test"}, q=["profiles", "s k"])

case("03d-profile-in-file", "base", "quarkus.profile defined inside application.properties and in .env.",
     {CP: "quarkus.profile=dev\nk=base\n%dev.k=dev\n%test.k=test\n", ENVF: "QUARKUS_PROFILE=test\n"},
     q=["profiles", "s k"])

case("04-multiple-profiles", "base", "quarkus.profile=dev,test: the last one wins.",
     {CP: "k=base\n%dev.k=dev\n%test.k=test\nj=base\n%dev.j=dev\n"},
     sys_={"quarkus.profile": "dev,test"}, q=["profiles", "s k", "s j"])

case("05-multi-profile-key", "base", "%a,b.key: the most specific one wins.",
     {CP: "%a.k=a\n%a,b.k=ab\n%b.k=b\n%a,b.m=ab\n%a.m=a\n%b.n=b\n%a,b.n=ab\n"},
     sys_={"quarkus.profile": "a,b"}, q=["profiles", "s k", "s m", "s n"])

case("05b-multi-profile-single", "base", "%a,b.key with a single active profile.",
     {CP: "%a,b.k=ab\n%c.k=c\n"},
     sys_={"quarkus.profile": "b"}, q=["profiles", "s k"])

case("06-parent-contradiction", "1", "Docs: dev, parent common, %common.my.prop=0, %dev.my.prop=5678 (0 or 5678?).",
     {CP: "quarkus.config.profile.parent=common\n%common.my.prop=0\n%dev.my.prop=5678\n%common.only.parent=p\n"},
     sys_={"quarkus.profile": "dev"}, q=["profiles", "s my.prop", "s only.parent"])

case("06b-parent-smallrye", "1", "Parent through smallrye.config.profile.parent.",
     {CP: "smallrye.config.profile.parent=common\n%common.p=0\n%dev.p=1\n%common.q=q\n"},
     sys_={"quarkus.profile": "dev"}, q=["profiles", "s p", "s q"])

case("06c-parent-multilevel", "1,11", "Multi-level hierarchy and list of parents.",
     {CP: ("quarkus.config.profile.parent=a\n%a.quarkus.config.profile.parent=b\n"
           "%a.k=a\n%b.k=b\n%b.only=b\n%dev.k=dev\n")},
     sys_={"quarkus.profile": "dev"}, q=["profiles", "s k", "s only"])

case("06d-parent-list", "11", "Two parents: quarkus.config.profile.parent=p1,p2.",
     {CP: ("quarkus.config.profile.parent=p1,p2\n%p1.k=p1\n%p2.k=p2\n%p1.a=p1\n%p2.b=p2\n")},
     sys_={"quarkus.profile": "dev"}, q=["profiles", "s k", "s a", "s b"])

case("06e-parent-own-profile", "1", "Parent defined only for the dev profile (%dev.quarkus.config.profile.parent).",
     {CP: "%dev.quarkus.config.profile.parent=common\n%common.k=c\nk=base\n"},
     sys_={"quarkus.profile": "dev"}, q=["profiles", "s k"])

case("07-ordinal-priority", "2", "%dev.x in a file against plain x in a source with higher/equal/lower ordinal.",
     {CP: "%dev.http.port=8081\nhttp.port=9000\n%dev.other=dev250\n%dev.tie=prof250\n",
      CFG: "http.port=9001\nempate=plain260\n"},
     sys_={"quarkus.profile": "dev"}, env={"OTHER": "env300"},
     q=["s http.port", "s other", "s tie"])

case("07b-env-priority", "2", "QUARKUS_HTTP_PORT in the environment against %dev.quarkus.http.port in a file.",
     {CP: "%dev.quarkus.http.port=8081\nquarkus.http.port=9000\n"},
     sys_={"quarkus.profile": "dev"}, env={"QUARKUS_HTTP_PORT": "7000"}, q=["s quarkus.http.port"])

case("07c-profile-vs-higher-plain", "2", "%dev.k in a low source, plain k in a high one, and the reverse.",
     {"classpath/META-INF/microprofile-config.properties": "%dev.k=profile100\nj=plain100\n",
      CP: "k=plain250\n%dev.j=profile250\n"},
     sys_={"quarkus.profile": "dev"}, q=["s k", "s j"])

case("07d-ordinal-tie", "2", "Same ordinal (config_ordinal) for a source with a plain value and one with a profile value.",
     {CFG: "config_ordinal=250\nk=plain-config\n", CP: "%dev.k=profile-cp\nk=plain-cp\n"},
     sys_={"quarkus.profile": "dev"}, q=["s k"])

case("07e-first-profile-low", "2", "dev,test: %test in a low source and %dev in a high one (profile or ordinal?).",
     {"classpath/META-INF/microprofile-config.properties": "%test.k=test100\n",
      CP: "%dev.k=dev250\n"},
     sys_={"quarkus.profile": "dev,test"}, q=["s k"])

case("08-profile-file-ordinal", "3", "application-dev.properties against application.properties and config/application.properties.",
     {CP: "a=base250\nb=base250\nc=base250\nd=base250\n",
      "classpath/application-dev.properties": "a=dev251\nb=dev251\ne=only-dev\n%dev.d=profiled-in-dev-file\n",
      CFG: "b=cfg260\n"},
     sys_={"quarkus.profile": "dev"}, q=["s a", "s b", "s c", "s d", "s e"])

case("08b-profile-file-without-base", "3", "application-dev.properties without application.properties in that location.",
     {"classpath/application-dev.properties": "k=only-profile\n"},
     sys_={"quarkus.profile": "dev"}, q=["s k"])

case("08c-profile-file-config-dir", "3", "config/application-dev.properties against classpath/application.properties.",
     {CFG: "x=1\n", "cwd/config/application-dev.properties": "k=cfgdev\n", CP: "k=cp\n",
      "classpath/application-dev.properties": "k=cpdev\n"},
     sys_={"quarkus.profile": "dev"}, q=["s k"])

case("08d-profile-file-own-ordinal", "3", "config_ordinal inside application-dev.properties.",
     {CP: "k=base\nj=base\n", "classpath/application-dev.properties": "config_ordinal=500\nk=dev500\n",
      CFG: "j=cfg\n"},
     sys_={"quarkus.profile": "dev"}, q=["s k", "s j"])

case("09-escapes", "4", "Escapes of ${ in files: \\$, $$, \\\\${.",
     {CP: ("x=1\na=\\${x}\nb=$${x}\nc=\\\\${x}\nd=$$$${x}\ne=a$$b\nf=\\$x\ng=cost $5\nh=${x}\\${x}\n")},
     q=["raw a", "s a", "raw b", "s b", "raw c", "s c", "raw d", "s d", "s e", "s f", "s g", "s h"])

case("10-empty-in-expression", "5", "Empty value inside an expression.",
     {CP: "a=\nb=${a:def}\nc=${a}\nd=x${a}y\ne=${a:}\nf=${missing:}\ng=${a:${z:fallback}}\n"},
     q=["s a", "s b", "s c", "s d", "s e", "s f", "s g"])

case("11-malformed-expression", "6", "Unclosed ${ and other doubtful syntax.",
     {CP: ("a=${abc\nb=x${\nc=$\nd=${}\ne=${:x}\nf=$ {x}\ng=${x\nx=1\nh=$x\ni=}\nj=${x}}\nk=$}\nl=${ x }\nm=${x:}\nn=${x: y }\no=${x:a:b}\np=${x}${x}\n")},
     q=["s a", "s b", "s c", "s d", "s e", "s f", "s g", "s h", "s i", "s j", "s k", "s l", "s m", "s n", "s o", "s p"])

case("11b-secret-keys", "6,phase2", "${handler::value} without a registered handler.",
     {CP: "a=${base64::Zm9v}\nb=${h::v:def}\nc=x::y\nd=${a::b}\n"},
     q=["s a", "s b", "s c", "s d"])

case("12-general-expressions", "6", "Nested, cycles, across sources and with profiles.",
     {CP: ("h=host\np=8080\nurl=http://${h}:${p}/x\nn1=${n2}\nn2=${n3:z}\nn3=\ncic1=${cyc2}\ncic2=${cyc1}\n"
           "dyn=${${sel}}\nsel=h\nname.h=H\nnom=${name.${sel}}\n%dev.h=devhost\n"
           "def=${nope:${h}}\ndef2=${nope:${nope2:${h}}}\nmiss=${nope}\n"),
      CFG: "p=9090\n"},
     sys_={"quarkus.profile": "dev"},
     q=["s url", "s n1", "s cyc1", "s dyn", "s named", "s def", "s def2", "s miss", "raw url"])

case("13-properties-format", "7", "java.util.Properties parser: separators, continuations, \\u, UTF-8, comments.",
     {CP: ("# c\n! c2\na=1\nb:2\nc 3\nd = 4 \ne=\\u0041\\u00f1\nf=café\\\n   continued\ng=naïve\nh=a\\tb\\nc\n"
           "i  =  spaces  \nj\\ k=key with space\nk=\\\n\nl=x\\\\y\nm:\n n=1\n\\#o=2\np=a#b\nq=a!b\nr=\\q\n")},
     q=["s a", "s b", "s c", "s d", "s e", "s f", "s g", "s h", "s i", "s j k", "s k", "s l", "s m", "s n", "s #o", "s p", "s q", "s r"])

case("13b-dotenv-format", "7", ".env format (quotes, export, comments, dotted and lowercase names).",
     {ENVF: ("# c\nFOO_BAR=1\nQUOTED=\"hello world\"\nSINGLE='a b'\nexport EXPORTED=3\nlower_case=4\n"
             "dotted.name=5\nSPACE = 6\nEMPTY=\nWITH_HASH=a#b\nUNI=ñ\n")},
     q=["s foo.bar", "s quoted", "s single", "s exported", "s lower.case", "s lower_case", "s dotted.name", "s space", "s empty", "s with.hash", "s uni"])

case("14-config-ordinal-dotenv", "7", "config_ordinal in .env and environment, and in application.properties.",
     {ENVF: "CONFIG_ORDINAL=500\nK=dotenv\nJ=dotenv\n", CP: "k=cp\nj=cp\n"},
     env={"J": "env"}, q=["s k", "s j"])

case("14b-config-ordinal-env", "7", "CONFIG_ORDINAL / config_ordinal in environment variables.",
     {CP: "k=cp\nj=cp\n", ENVF: "K=dotenv\nJ=dotenv\n"},
     env={"CONFIG_ORDINAL": "100", "K": "env", "J": "env"}, q=["s k", "s j"])

case("14c-config-ordinal-file", "7", "config_ordinal in property files (and as a readable property).",
     {CP: "config_ordinal=350\nk=cp350\n", CFG: "k=cfg260\n", ENVF: "K=dotenv\n"},
     q=["s k", "s config_ordinal"])

case("14d-config-ordinal-sysprops", "7", "config_ordinal in system properties.",
     {CP: "k=cp\n"}, sys_={"config_ordinal": "10", "k": "sys"}, q=["s k"])

case("15-env-names", "8", "Environment variable name rules.",
     {CP: ("a.b=file\nfoo.bar-baz=file\n")},
     env={"A_B": "env1", "FOO_BAR_BAZ": "env2", "FOO__BAR__BAZ": "env3", "FOO_BAR_0__BAZ": "env4",
          "TRADING_NAÏVE": "env5", "TRADING__FOO_": "env6", "x_y": "env7",
          "NUM_1_X": "env9", "TRADING_CAFE": "env10", "A_B_": "env11"},
     q=["s a.b", "s foo.bar-baz", 's foo."bar".baz', "s foo.bar[0].baz", "s trading.naïve", "s trading.foo/",
        "s x.y", "s x-y", "s num.1.x", "s trading.café", "s trading.cafe", "s a.b/", "s a-b", "s A.B"])

case("15b-env-profile", "8,base", "Environment variables with a profile (_DEV_KEY, %dev...).",
     {CP: "k=file\n"},
     env={"_DEV_K": "envdev", "_TEST_K": "envtest", "K": "envplain"},
     sys_={"quarkus.profile": "dev"}, q=["s k"])

case("15c-env-without-plain", "8,base", "Only _DEV_K in the environment and plain k in a file.",
     {CP: "k=file\n"}, env={"_DEV_K": "envdev"}, sys_={"quarkus.profile": "dev"}, q=["s k"])

case("16-bool-converters", "9", "Booleans.",
     {CP: "t1=true\nt2=TRUE\nt3=True\nt4=1\nt5=yes\nt6=YES\nt7=y\nt8=Y\nt9=on\nt10=ON\nf1=false\nf2=0\nf3=no\nf4=off\nf5=2\nf6=si\nf7= true\nf8=true \nf9=\nf10=t\n"},
     q=[f"bool t{i}" for i in range(1, 11)] + [f"bool f{i}" for i in range(1, 11)] + ["bool nope"])

case("16b-integer-converters", "9", "Integers: spaces, signs, hex, underscores, overflows.",
     {CP: "a=42\nb= 42\nc=42 \nd=+5\ne=-7\nf=0x10\ng=1_000\nh=9223372036854775807\ni=9223372036854775808\nj=1.5\nk=010\nl=abc\nm=\nn=٤٢\n"},
     q=[f"long {c}" for c in "abcdefghijklmn"])

case("16c-decimal-converters", "9", "Decimals: Infinity, NaN, suffixes, exponent, spaces.",
     {CP: "a=1.5\nb=1e5\nc=Infinity\nd=-Infinity\ne=NaN\nf=inf\ng=nan\nh=1.5d\ni=1.5f\nj= 1.5\nk=.5\nl=5.\nm=1,5\nn=0x1p3\no=1E-3\np=abc\n"},
     q=[f"double {c}" for c in "abcdefghijklmnop"])

case("16d-env-converters", "9", "Converters with environment values (spaces are kept): trimming and suffixes.",
     {CP: "dummy=1\n"},
     env={"N1": " 42 ", "N2": "42 ", "B1": "true ", "B2": " SI", "D1": " 1.5d ", "D2": "0x1.8p1", "D3": "1e400", "D4": "-0.0",
          "I1": "2147483648", "L1": "a, b ,c"},
     q=["long n1", "long n2", "bool b1", "bool b2", "double d1", "double d2", "double d3", "double d4", "long i1", "list l1"])

case("17-lists", "10", "Comma separated lists.",
     {CP: ("a=x,y,z\nb=a,,b\nc=a\\,b,c\nd=a\\\\,b\ne=\nf=,a\ng=a,\nh= a , b \ni=a\ni2=\\,\nj=a\\\\\\,b\nk=,\nl=a,\\ ,b\n")},
     q=[f"list {c}" for c in ["a", "b", "c", "d", "e", "f", "g", "h", "i", "i2", "j", "k", "l", "nope"]])

case("18-default-values", "12", "withDefaultValue / @ConfigProperty(defaultValue) with expressions.",
     {CP: "y=1\nvacia=\nd3=${y}\n%dev.profile=p\n"},
     defaults={"d1": "${y}", "d2": "lit", "blank": "def", "d3": "def3", "d4": "${nope}", "d5": "${nope:z}", "profile": "pd"},
     sys_={"quarkus.profile": "dev"},
     q=["s d1", "s d2", "s blank", "s d3", "s d4", "s d5", "s profile", "long d1", "list d1", "s nodef"])

case("19-source-ties", "base", "Same ordinal in two 'classpath' directories and in META-INF.",
     {CP: "k=cp1\nj=cp1\n", "classpath2/application.properties": "k=cp2\nm=cp2\n",
      "classpath/META-INF/microprofile-config.properties": "k=mp1\nmp=mp1\n",
      "classpath2/META-INF/microprofile-config.properties": "k=mp2\nmp=mp2\n"},
     q=["s k", "s j", "s m", "s mp"])

case("20-system-vs-rest", "base", "Precedence system > environment > .env > config/ > classpath > META-INF.",
     {CP: "a=cp\nb=cp\nc=cp\nd=cp\ne=cp\nf=cp\n", CFG: "b=cfg\nc=cfg\nd=cfg\ne=cfg\n",
      ENVF: "C=dotenv\nD=dotenv\nE=dotenv\n",
      "classpath/META-INF/microprofile-config.properties": "a=mp\nf=mp\ng=mp\n"},
     env={"D": "env", "E": "env"}, sys_={"e": "sys", "h": "sys-h"},
     q=["s a", "s b", "s c", "s d", "s e", "s f", "s g", "s h"])

case("20b-empty-value-clears", "base", "An empty value in a high source masks the value of a low one.",
     {CP: "k=cp\nj=cp\n", CFG: "k=\n"}, env={"J": ""},
     q=["s k", "s j", "long k", "list j"])

case("21-special-keys", "base", "Case sensitivity, quoted keys, indexes and spaces.",
     {CP: 'Foo.Bar=1\nfoo.bar=2\na."b.c".d=3\nl[0]=x\nl[1]=y\n'},
     q=["s Foo.Bar", "s foo.bar", "s FOO.BAR", 's a."b.c".d', "s l[0]", "list l"])

# ---------------------------------------------------------------- phase 2.1: indexed properties and maps
P2 = "phase2.1"
case("30-indexed-basic", P2, "Indexed list l[0..2]: names and values.",
     {CP: "l[0]=a\nl[1]=b\nl[2]=c\n"}, q=["idx l", "list l", "s l[1]", "s l"])

case("31-indexed-order-gaps", P2, "Numeric (not alphabetical) order and gaps in indexes.",
     {CP: "l[2]=c\nl[0]=a\nl[10]=z\nl[1]=b\nh[0]=a\nh[5]=f\n"},
     q=["idx l", "list l", "idx h", "list h"])

case("32a-indexed-vs-comma-comma-wins", P2, "Indexed in classpath (250) and commas in config/ (260): commas win.",
     {CP: "l[0]=a\nl[1]=b\n", CFG: "l=x,y,z\n"}, q=["idx l", "list l"])

case("32b-indexed-vs-comma-indexed-wins", P2, "Commas in classpath (250) and indexed in config/ (260): indexed wins.",
     {CP: "l=x,y,z\n", CFG: "l[0]=a\nl[1]=b\n"}, q=["list l"])

case("32c-indexed-vs-comma-same-file", P2, "Same file (equal ordinal): indexed wins.",
     {CP: "l=x,y,z\nl[0]=a\nl[1]=b\n"}, q=["list l"])

case("32d-indexed-mixed-ordinals", P2, "Indexes spread over different sources, with commas in between.",
     {CP: "l[0]=a\nl[1]=b\nl=x,y\n", CFG: "l[1]=B\n"}, q=["list l", "s l[0]", "s l[1]"])

case("33-indexed-profile", P2, "Indexed with active and inactive profile prefixes.",
     {CP: "l[0]=base0\nl[1]=base1\n%dev.l[0]=dev0\n%dev.l[2]=dev2\n%test.l[3]=test3\n"},
     sys_={"quarkus.profile": "dev"}, q=["idx l", "list l"])

case("34-indexed-empty-spaces", P2, "Empty element and elements with spaces.",
     {CP: "l[0]=a\nl[1]=\nm[0]= a \nm[1]=  b\n"}, q=["list l", "list m"])

case("35-indexed-expression", P2, "Elements with expressions and an unresolved expression.",
     {CP: "x=ex\nl[0]=${x}\nl[1]=b-${x}\nr[0]=${absent}\nr[1]=z\n"}, q=["list l", "list r"])

case("36-indexed-objects", P2, "Indexes with sub-properties: names returned by getIndexedProperties.",
     {CP: "s[0].name=a\ns[1].name=b\np[0]=a\np[0].x=b\nq[0].x=1\nq[0]=2\n"},
     q=["idx s", "idx p", "idx q", "idx s[0]", "list p"])

case("37-indexed-invalid-forms", P2, "Forms that are NOT a valid index.",
     {CP: "a[x]=1\nb[0=2\nc[0]x=3\nd[]=4\ne[0].=5\nf[01]=6\ng[0][1]=7\nh[1]=8\nh[1]x=9\n"},
     q=["idx a", "idx b", "idx c", "idx d", "idx e", "idx f", "idx g", "idx g[0]", "idx h", "list f"])

case("38-indexed-with-default", P2, "Default value with commas and indexed values in a file.",
     {CP: "l[0]=x\n"}, defaults={"l": "a,b", "d": "p,q"}, q=["list l", "list d"])

case("39-indexed-large-numbers", P2, "Large indexes.",
     {CP: "l[100]=c\nl[9]=b\nl[0]=a\n"}, q=["idx l", "list l"])

case("40-map-basic", P2, "Map from properties with a prefix.",
     {CP: "m.a=1\nm.b=2\nm.c.d=3\nm.=x\nmm.x=9\nm2=none\n"},
     q=["map m", "map mm", "map none", "map m.c"])

case("41-map-quotes", P2, "Quoted map keys.",
     {CP: 'm."a.b"=1\nm."x"=2\nm."k".z=3\nm.p."q"=4\nm.u"v"=5\n'}, q=["map m"])

case("42-map-legacy", P2, "Legacy key=value;key=value format in a single property.",
     {CP: r'm=a=1;b=2\nm2=a\\=b=1\\;2;"q"=x\nm3=noequals\nm4=;a=1\nm5=a=1;;b=2\nm6=a=1;\nm7= a = 1 ; b=2 \nm9==1\n'.replace(r'\n', '\n')},
     q=["map m", "map m2", "map m3", "map m4", "map m5", "map m6", "map m7", "map m9"])

case("43-map-profiles", P2, "Map with active profile, inactive profile and priority.",
     {CP: "m.a=base\n%dev.m.a=dev\n%dev.m.b=onlydev\n%test.m.c=nope\n"},
     sys_={"quarkus.profile": "dev"}, q=["map m"])

case("44-map-empty-value", P2, "Empty value inside the map.",
     {CP: "m.a=1\nm.b=\n"}, q=["map m"])

case("45-map-expression", P2, "Values with expressions.",
     {CP: "x=1\nm.a=${x}\nm.b=v-${x}\nn.a=${absent}\n"}, q=["map m", "map n"])

case("46-map-prefix-beats-legacy", P2, "If there are m.* properties the value of m (legacy format) is ignored.",
     {CP: "m=a=1\nm.b=2\n"}, q=["map m"])

case("47-map-mixed-sources", P2, "Keys in different sources; same key in two sources.",
     {CP: "m.a=cp\nm.b=cp\n", CFG: "m.b=cfg\nm.c=cfg\n"}, sys_={"m.c": "sys", "m.d": "sys"},
     q=["map m"])

case("48-map-of-lists", P2, "Map<String, List<String>>: commas, indexed and legacy format.",
     {CP: "ml.a=1,2\nml.b[0]=x\nml.b[1]=y\nml.c=z\nml2=a=1,2;b=3\nml3.a[0]=\n"},
     q=["mapl ml", "mapl ml2", "mapl ml3"])

case("49-map-and-indexed-same-prefix", P2, "Map whose keys are indexes.",
     {CP: "m[0]=a\nm[1]=b\nn.x[0]=a\nn.y=z\n"}, q=["map m", "map n", "idx n.x"])

# ---------------------------------------------------------------- phase 2.2: @ConfigMapping
P22 = "phase2.2"
B = [("Basic", "b")]
A = [("Nested", "a")]
HT = "b.host=h\nb.tags=x,y\n"

case("50-mapping-basic", P22, "Mapping with defaults, empty Optionals and empty collections.",
     {CP: HT}, maps=B, q=["dump Basic b"])

case("51-mapping-complete", P22, "All fields set, indexed list, map with a dotted key.",
     {CP: 'b.host=h\nb.port=9090\nb.api-key=k\nb.max-retries=5\nb.tags[0]=a\nb.tags[1]=b\n'
          'b.nums=1,2,3\nb.labels.env=prod\nb.labels."a.b"=x\nb.dl=z\nb.ratio=1.5\nb.flag=true\n'},
     maps=B, q=["dump Basic b"])

case("52-mapping-errors", P22, "Missing required fields and unconvertible values: the build fails.",
     {CP: "b.port=abc\nb.ratio=zz\n"}, maps=B, q=["dump Basic b", "s b.port"])

case("53-mapping-unknown-default", P22, "Property under the prefix without a field: error by default in Quarkus?",
     {CP: HT + "b.nope=1\n"}, maps=B, q=["dump Basic b", "s b.nope"])

case("53b-mapping-unknown-false", P22, "validate-unknown=false.",
     {CP: HT + "b.nope=1\n"}, defaults={"smallrye.config.mapping.validate-unknown": "false"},
     maps=B, q=["dump Basic b"])

case("53c-mapping-unknown-true", P22, "validate-unknown=true.",
     {CP: HT + "b.nope=1\nb.labels.x=1\n"}, defaults={"smallrye.config.mapping.validate-unknown": "true"},
     maps=B, q=["dump Basic b"])

case("53d-mapping-outside-prefix", P22, "Similar names outside the prefix are not validated.",
     {CP: HT + "bb.y=1\nother=1\nb-x=1\n"}, defaults={"smallrye.config.mapping.validate-unknown": "true"},
     maps=B, q=["dump Basic b"])

case("53e-mapping-unknown-indexed", P22, "b[0] and b.tags.extra are under the prefix.",
     {CP: HT + "b[0]=1\n"}, defaults={"smallrye.config.mapping.validate-unknown": "true"},
     maps=B, q=["dump Basic b"])

case("53f-mapping-unknown-profile", P22, "Unknown property in an inactive / active profile.",
     {CP: HT + "%test.b.nope=1\n%dev.b.nope2=1\n"}, defaults={"smallrye.config.mapping.validate-unknown": "true"},
     maps=B, q=["dump Basic b"])

case("54-mapping-profile", P22, "The active profile wins in mapping fields.",
     {CP: "b.host=base\nb.tags=x\n%dev.b.host=dev\n%dev.b.port=1\n%test.b.port=2\n"},
     sys_={"quarkus.profile": "dev"}, maps=B, q=["dump Basic b"])

case("55-mapping-ordinals", P22, "Same field in several sources.",
     {CP: "b.host=cp\nb.tags=x\nb.port=1\n", CFG: "b.host=cfg\n"}, sys_={"b.port": "7"},
     maps=B, q=["dump Basic b"])

case("56-mapping-expressions", P22, "Values and defaults with expressions.",
     {CP: "h=hh\nb.host=${h}-x\nb.tags=${h},y\nb.port=${absent:7000}\n"},
     maps=B, q=["dump Basic b"])

case("57-mapping-list-indexed-vs-comma", P22, "Optional<List> with indexed and comma forms according to ordinal.",
     {CP: "b.host=h\nb.tags=x\nb.nums=1,2\n", CFG: "b.nums[0]=9\n"}, maps=B, q=["dump Basic b"])

case("58-nested-basic", P22, "Required group, absent optional, empty map/list and @WithParentName.",
     {CP: "a.tls.enabled=true\n"}, maps=A, q=["dump Nested a"])

case("59-nested-complete", P22, "All groups set.",
     {CP: 'a.tls.enabled=false\na.tls.protocol=TLSv1.2\na.proxy.host=p\na.proxy.port=8080\n'
          'a.endpoints.main.url=u1\na.endpoints."x.y".url=u2\na.endpoints."x.y".timeout=5\n'
          'a.hooks[0].name=h0\na.hooks[1].name=h1\na.label=lbl\n'},
     maps=A, q=["dump Nested a"])

case("60-nested-partial-optional", P22, "Optional with one property present but the required one missing.",
     {CP: "a.tls.enabled=true\na.proxy.port=1\n"}, maps=A, q=["dump Nested a"])

case("61-nested-wildcard-default", P22, "Default inside a map group (wildcard).",
     {CP: "a.tls.enabled=true\na.endpoints.main.url=u\na.endpoints.other.url=v\na.endpoints.other.timeout=1\n"},
     maps=A, q=["dump Nested a"])

case("62-nested-list-with-gaps", P22, "Indexes 0 and 2: the group list has two elements.",
     {CP: "a.tls.enabled=true\na.hooks[2].name=c\na.hooks[0].name=a\n"}, maps=A, q=["dump Nested a"])

case("63-nested-map-keys", P22, "Map keys with hyphen, upper case and quotes.",
     {CP: 'a.tls.enabled=true\na.endpoints.my-key.url=1\na.endpoints.UP.url=2\na.endpoints."q.r".url=3\n'},
     maps=A, q=["dump Nested a"])

case("64-optional-with-default-absent", P22, "Optional<Group> with a defaulted field and no properties: is it created?",
     {CP: "other=1\n"}, maps=[("OptionalDefault", "c")], q=["dump OptionalDefault c"])

case("64b-optional-with-default-present", P22, "Optional<Group> with a default and the required one set.",
     {CP: "c.cd.host=h\n"}, maps=[("OptionalDefault", "c")], q=["dump OptionalDefault c"])

case("64c-optional-with-default-only", P22, "Optional<Group>: only the property that has a default is set.",
     {CP: "c.cd.port=1\n"}, maps=[("OptionalDefault", "c")], q=["dump OptionalDefault c"])

case("65-snake", P22, "namingStrategy SNAKE_CASE.",
     {CP: "s.max_retries=2\ns.by_name.a=1,2\ns.by_name.b[0]=3\ns.two_words=x\n"},
     maps=[("Snake", "s")], q=["dump Snake s"])

case("65b-snake-with-hyphens", P22, "With SNAKE_CASE kebab names do not apply.",
     {CP: "s.max-retries=2\n"}, maps=[("Snake", "s")], q=["dump Snake s"])

case("66-verbatim", P22, "namingStrategy VERBATIM.",
     {CP: "v.maxRetries=3\n"}, maps=[("Verb", "v")], q=["dump Verb v"])

case("66b-verbatim-kebab", P22, "With VERBATIM the kebab name does not apply.",
     {CP: "v.max-retries=3\n"}, maps=[("Verb", "v")], q=["dump Verb v"])

case("67-two-prefixes", P22, "The same mapping registered with two prefixes.",
     {CP: "b1.host=h1\nb1.tags=a\nb2.host=h2\nb2.tags=b\nb2.port=2\n"},
     maps=[("Basic", "b1"), ("Basic", "b2")], q=["dump Basic b1", "dump Basic b2"])

case("68-empty-prefix", P22, "Empty prefix: unknown properties are not validated.",
     {CP: "host=h\ntags=a\notra=1\n"}, maps=[("Basic", "")], q=["dump Basic "])

case("69-empty-values", P22, "Empty values in Optional and required fields.",
     {CP: "b.host=h\nb.tags=x\nb.api-key=\nb.nums=\nb.labels.k=\n"}, maps=B, q=["dump Basic b"])

case("69b-required-empty", P22, "Empty required field.",
     {CP: "b.host=\nb.tags=x\n"}, maps=B, q=["dump Basic b"])

case("70-list-only-commas", P22, "Required list that reduces to null.",
     {CP: "b.host=h\nb.tags=,\n"}, maps=B, q=["dump Basic b"])

case("71-optional-indexed-with-gap", P22, "Optional<List> indexed with indexes 0 and 5.",
     {CP: "b.host=h\nb.tags=x\nb.nums[5]=2\nb.nums[0]=1\n"}, maps=B, q=["dump Basic b"])

case("72-leaf-map-dotted-keys", P22, "Map<String,String> with a quoted key and a sub-key.",
     {CP: 'b.host=h\nb.tags=x\nb.labels."a.b"=1\nb.labels.c=2\nb.labels.d.e=3\n'}, maps=B, q=["dump Basic b"])

# ---------------------------------------------------------------- phase 2.3: secret keys handlers
P23 = "phase2.3"
# Test handlers (on both sides): rev (reverses), up (upper case), echo (identity), empty (""), boom (fails).
case("80-handler-basic", P23, "${handler::value} with discovered handlers.",
     {CP: "a=${rev::abc}\nb=${up::hello}\nc=pre-${rev::ab}-${up::cd}-post\nd=${rev::}\ne=${empty::x}\nf=${rev::a}${up::b}\ng=x::y\nh=${echo::a b}\n"},
     q=["s a", "s b", "s c", "s d", "s e", "s f", "s g", "s h", "raw a"])

case("81-handler-full-key", P23, "After :: the whole expression is the key (no default); the resolved key picks the handler.",
     {CP: "a=${rev::a:b}\nb=${rev::a}b}\nx=ab\nc=${rev::${x}}\nd=${rev::a:${x}}\ne=${rev::${nope}}\np=rev\nf=${${p}::abc}\ng=${::abc}\nh=${rev:::abc}\ni=${rev::abc\nj=$${rev::abc}\nk=${rev::a::b}\nl=${rev::a:}\nm=${a${p}::z}\n"},
     q=["s a", "s b", "s c", "s d", "s e", "s f", "s g", "s h", "s i", "s j", "s k", "s l", "s m"])

case("82-handler-errors", P23, "Unknown handler, failing handler, with default and result not expanded again.",
     {CP: "a=${none::x}\nb=${boom::x}\nc=${none::x:def}\nd=${echo::a$${y}}\ny=Y\ne=${echo::${y}}\nf=${missing:${rev::abc}}\ng=${rev::abc},${up::cd}\ns=${rev::xyz}\nh=${s}\ni=${missing:${none::x}}\nj=${y:${none::x}}\n"},
     q=["s a", "s b", "s c", "s d", "s e", "s f", "list g", "s h", "s i", "s j", "raw d"])

case("83-handler-default-value", P23, "Handler inside a mapping default and with withDefaultValue.",
     {CP: "# empty\n"}, defaults={"d1": "${rev::abc}", "d2": "${none::x}"}, q=["s d1", "s d2"])

case("84-handler-filter-list", P23, "smallrye.config.secret-handlers = rev: only that discovered handler.",
     {CP: "smallrye.config.secret-handlers=rev\na=${rev::abc}\nb=${up::abc}\nc=${echo::abc}\n"},
     q=["s a", "s b", "s c"])

case("84b-handler-filter-all", P23, "smallrye.config.secret-handlers = all.",
     {CP: "smallrye.config.secret-handlers=all\na=${rev::abc}\nb=${up::abc}\n"}, q=["s a", "s b"])

case("84c-handler-filter-spaces", P23, "List with spaces and a trailing comma.",
     {CP: "smallrye.config.secret-handlers= rev , up ,\na=${rev::abc}\nb=${up::abc}\nc=${echo::abc}\n"},
     q=["s a", "s b", "s c"])

case("84d-handler-filter-empty", P23, "Empty filter value (cleared property).",
     {CP: "smallrye.config.secret-handlers=\na=${rev::abc}\nb=${up::abc}\n"}, q=["s a", "s b"])

case("84e-handler-filter-sysprop", P23, "Filter from a system property and a nonexistent handler in the list.",
     {CP: "a=${rev::abc}\nb=${up::abc}\n"}, sys_={"smallrye.config.secret-handlers": "up,zzz"}, q=["s a", "s b"])

case("85-handler-in-mapping", P23, "A @ConfigMapping field with ${handler::value}.",
     {CP: "b.host=${rev::olleh}\nb.tags=${up::x},y\nb.labels.k=${rev::ab}\n"}, maps=B, q=["dump Basic b"])

case("85b-handler-in-mapping-unknown", P23, "Unknown handler in a @ConfigMapping field.",
     {CP: "b.host=${none::olleh}\nb.tags=x\n"}, maps=B, q=["dump Basic b"])

case("86-handler-env", P23, "Handler in an environment variable value.",
     {}, env={"SEC_A": "${rev::abc}", "SEC_B": "${up::abc}"}, q=["s sec.a", "s sec.b"])

# ---------------------------------------------------------------- phase 2.3b: Duration (Quarkus converter)
case("90-durations", P23, "Quarkus Duration converter (DurationConverter + Duration.parse).",
     {CP: "a=5\nb=+5\nc=0\nd=5s\ne=5S\nf=10m\ng=10M\nh=1h\ni=2d\nj=150ms\nk=150MS\nl=1.5s\nm=0.5h\nn=1h30m\no=1H30M\np=PT10M\nq=pt10m\nr=P1D\ns=P1DT2H\nt=PT1.5S\nu=PT0.000000001S\nv=1.5d\nw=ms\nx=m\ny=abc\nz=5x\naa= 7 \nab=   \nac=9223372036854775807\nad=9223372036854775808\nae=99999999999999999999s\naf=P\nag=PT\nah=P1DT\nai=1d2h\naj=2h30\nak=.5s\nal=5.s\nam=1,5s\nan=PT1.1234567891S\nao=PT-1H90M\nap=P-1DT25H\naq=-PT-1H\nar=p1dt2h\nas=1 h\nat=1h 30m\nau=0s\nav=1.s\naw=PT0S\nax=P0D\nay=3m5s\naz=1.5h\nba=PT1.5H\nbb=0.001s\nbc=5ss\nbd=5 ms\nbe=1D\nbf=P1W\nbg=5M\n"},
     q=["dur a", "dur b", "dur c", "dur d", "dur e", "dur f", "dur g", "dur h", "dur i", "dur j", "dur k", "dur l", "dur m", "dur n", "dur o", "dur p", "dur q", "dur r", "dur s", "dur t", "dur u", "dur v", "dur w", "dur x", "dur y", "dur z", "dur aa", "dur ab", "dur ac", "dur ad", "dur ae", "dur af", "dur ag", "dur ah", "dur ai", "dur aj", "dur ak", "dur al", "dur am", "dur an", "dur ao", "dur ap", "dur aq", "dur ar", "dur as", "dur at", "dur au", "dur av", "dur aw", "dur ax", "dur ay", "dur az", "dur ba", "dur bb", "dur bc", "dur bd", "dur be", "dur bf", "dur bg"])

case("90b-duration-missing", P23, "Missing and empty Duration.",
     {CP: "v=\n"}, q=["dur v", "dur nope"])

# ---------------------------------------------------------------- phase 2.3d: handler aes-gcm-nopadding
# Vectors generated with Python `cryptography` (AESGCM) following the smallrye-config-crypto format:
# base64url(len(iv) | iv | ciphertext+tag), AES key = SHA-256(encryption-key). IV 01..0c (or 00..0f).
AES = "aes-gcm-nopadding"
AK = "smallrye.config.secret-handler.aes-gcm-nopadding.encryption-key"
AKD = AK + "-decode"
KEY = "ClaveDePrueba-1"                       # key as text
KEYB = "AAECAwQFBgcICQoLDA0ODw"               # base64url of the bytes 00..0f
V1234 = "DAECAwQFBgcICQoLDIk-6J1v1-xrLlqhYbr3ic9MtDQT"                     # "1234" with KEY
VNONASCII = "DAECAwQFBgcICQoLDMtpuNvg1jTl7gAD4Tw2yUFUNYsNtog9FhubvN1EKS4JZv053hE"  # non-ASCII text with ${y}, with KEY
VEMPTY = "DAECAwQFBgcICQoLDO-LAjOXEO3YHBIJF4pBPvg"                          # "" with KEY
VBIN = "DAECAwQFBgcICQoLDCqGo6cv_BHPX4b04VJgZYW7eA4BJtWdHBY"                # fixed text with the key 00..0f
VOTHER = "DAECAwQFBgcICQoLDDZO4VUdaRdm9XBUZGIJWZ0Z"                          # "x" with a different key
VPAD = "DAECAwQFBgcICQoLDIk-6J2wuN9aO7863D1XsmLz0S8b_Q=="                   # "12345" with KEY, padded
VIV16 = "EAABAgMEBQYHCAkKCwwNDg9rg1Qp9OG213m6qlfc6m65NQwboA"                # "iv16" with KEY, 16 byte IV
def aes(v): return "${" + AES + "::" + v + "}"

case("91-aes-basic", P23, "aes-gcm-nopadding with the key as text in application.properties.",
     {CP: (f"{AK}={KEY}\na={aes(V1234)}\nb={aes(VNONASCII)}\nc={aes(VEMPTY)}\nf=pre-{aes(V1234)}-post\n"
           f"g={aes(VPAD)}\nh={aes(VOTHER)}\ni={aes('%%%')}\nj={aes('AAAA')}\nk={aes(VIV16)}\nl={aes('')}\n"
           f"m=${{{AES}::{V1234}:def}}\nn={aes(V1234[:-1])}\n")},
     q=["s a", "s b", "s c", "s f", "s g", "s h", "s i", "s j", "s k", "s l", "s m", "s n", "raw a"])

case("91b-aes-decoded-key", P23, "encryption-key-decode: true / false / other values.",
     {CP: f"{AK}={KEYB}\n{AKD}=true\na={aes(VBIN)}\n"}, q=["s a"])
case("91b2-aes-decode-uppercase", P23, "encryption-key-decode=TRUE.",
     {CP: f"{AK}={KEYB}\n{AKD}=TRUE\na={aes(VBIN)}\n"}, q=["s a"])
case("91b3-aes-decode-false", P23, "The base64 key used as text does not decrypt the value.",
     {CP: f"{AK}={KEYB}\n{AKD}=false\na={aes(VBIN)}\n"}, q=["s a"])
case("91b4-aes-decode-odd", P23, "encryption-key-decode with a value that is not a boolean.",
     {CP: f"{AK}={KEYB}\n{AKD}=nope\na={aes(VBIN)}\n"}, q=["s a"])
case("91b5-aes-decode-bad-base64", P23, "encryption-key-decode=true with a key that is not base64url.",
     {CP: f"{AK}=%%%%\n{AKD}=true\na={aes(VBIN)}\n"}, q=["s a"])

case("91c-aes-without-key", P23, "Without the encryption-key property.",
     {CP: f"a={aes(V1234)}\nb=plain\n"}, q=["s a", "s b"])

case("91d-aes-key-from-expression", P23, "The key comes from an expression.",
     {CP: f"{AK}=${{base}}\nbase={KEY}\na={aes(V1234)}\n"}, q=["s a"])
case("91d2-aes-key-sysprop", P23, "The key is only in a system property.",
     {CP: f"a={aes(V1234)}\n"}, sys_={AK: KEY}, q=["s a"])
case("91d3-aes-key-profile", P23, "The key is in %prod and %dev (default profile prod).",
     {CP: f"%prod.{AK}={KEY}\n%dev.{AK}=other\na={aes(V1234)}\n"}, q=["s a"])
case("91d4-aes-key-env", P23, "The key arrives in an environment variable (transformed name).",
     {CP: f"a={aes(V1234)}\n"}, env={"SMALLRYE_CONFIG_SECRET_HANDLER_AES_GCM_NOPADDING_ENCRYPTION_KEY": KEY}, q=["s a"])
case("91d5-aes-key-encrypted", P23, "The key is encrypted with the handler itself (recursion).",
     {CP: f"{AK}={aes(V1234)}\na={aes(V1234)}\n"}, q=["s a"])
case("91d6-aes-key-empty", P23, "Empty encryption-key.",
     {CP: f"{AK}=\na={aes(V1234)}\n"}, q=["s a"])

case("91e-aes-filter", P23, "smallrye.config.secret-handlers excludes the handler.",
     {CP: f"{AK}={KEY}\nsmallrye.config.secret-handlers=rev\na={aes(V1234)}\nb=${{rev::abc}}\n"}, q=["s a", "s b"])
case("91e2-aes-filter-included", P23, "smallrye.config.secret-handlers lists the handler.",
     {CP: f"{AK}={KEY}\nsmallrye.config.secret-handlers=rev, {AES}\na={aes(V1234)}\nb=${{rev::abc}}\n"}, q=["s a", "s b"])

case("91f-aes-in-mapping-and-defaults", P23, "The handler inside a mapping and a default.",
     {CP: f"{AK}={KEY}\nb.host={aes(V1234)}\nb.tags=x\n"}, defaults={"d1": aes(V1234)}, maps=B,
     q=["dump Basic b", "s d1"])

def main():
    dest = sys.argv[1]
    cases_dir = os.path.join(dest, "cases")
    if os.path.isdir(cases_dir):
        shutil.rmtree(cases_dir)
    for c in CASES:
        d = os.path.join(cases_dir, c["name"])
        os.makedirs(os.path.join(d, "cwd"), exist_ok=True)
        os.makedirs(os.path.join(d, "classpath"), exist_ok=True)
        lines = [f"# topic: {c['topic']}", f"# {c['desc']}"]
        for k, v in c["sys"].items():
            lines.append(f"sys {k}={v}")
        for k, v in c["env"].items():
            lines.append(f"env {k}={v}")
        for k, v in c["defaults"].items():
            lines.append(f"default {k}={v}")
        for n, pre in c["maps"]:
            lines.append(f"mapping {n} {pre}")
        for qq in c["q"]:
            lines.append(f"q {qq}")
        with open(os.path.join(d, "case.txt"), "w", encoding="utf-8", newline="\n") as f:
            f.write("\n".join(lines) + "\n")
        for rel, content in c["files"].items():
            p = os.path.join(d, rel)
            os.makedirs(os.path.dirname(p), exist_ok=True)
            with open(p, "w", encoding="utf-8", newline="\n") as f:
                f.write(content)
    print(len(CASES), "cases in", cases_dir)

main()
