# Development

## Layout

| Path | Contents |
|---|---|
| `src/`, `derive/` | the two published crates |
| `tests/` | unit-level and regression tests |
| `examples/` | `dump`, `encrypt_secret`, `read_secret` and the demo files |
| `tools/gen_cases.py` | generator of the conformance cases |
| `java-oracle/` | runs the cases with the real Quarkus / SmallRye configuration |
| `quarkus-secrets/` | Quarkus application to check secrets interoperability by hand |

`make help` lists the available targets (Git Bash on Windows, or Linux).

## Tests

```sh
cargo test --all-features
cargo run --example dump -- --cwd examples/demo --res examples/demo/resources -Dquarkus.profile=dev
```

Environment variables override the files, e.g. `APP_RISK_MAX_POSITION=7`.

## Conformance against SmallRye

Needs Python, JDK 21+ and Maven.

```sh
make conformance   # generates the cases, runs the Java oracle and the Rust side, shows the report
```

Without `make`:

```sh
python tools/gen_cases.py conformance
cd java-oracle && ./run.sh ..          # Windows: run.cmd <absolute path of the repository>
cd .. && cargo test --test conformance -- --nocapture
```

The oracle starts **one JVM per case**, because environment variables and the working directory can
only be set at startup, with a clean environment containing only what the case declares.

A case is a directory:

```
conformance/cases/07-ordinal-priority/
  case.txt     sys k=v | env K=V | default k=v | mapping Name prefix | q <kind> <name> | "# topic: N"
  cwd/         current directory: .env, config/application[-profile].properties
  classpath/   application[-profile].properties, META-INF/microprofile-config.properties
  classpath2/  optional second classpath directory, to test ties
```

Each side writes a TSV (`case, query, status, value, ordinal, source`). Status and value are
compared (decimals numerically); the ordinal only for `s` and `raw`; error messages and source names
are not. Set `CONFORMANCE_STRICT=1` to fail on differences. Do not edit the TSV files with a
spreadsheet: it rewrites values.

Last result: 133 cases, 506 queries, 2 accepted differences:

- `16b-integer-converters`: Java accepts non-ASCII Unicode digits.
- `91c-aes-without-key`: Java reports the value as missing; Rust returns a secret handler error, so a
  configuration mistake does not become a silent `None` in `get_optional`.

## Secrets with OpenBao and Quarkus

`quarkus-vault` is a Quarkiverse extension.

```sh
make bao-dev                                    # terminal 1; note the Root Token
make bao-seed ROOT_TOKEN=<root> APIKEY=abc PASSWORD=xyz
make bao-client-token ROOT_TOKEN=<root>         # read-only token stored in .bao-token (never commit it)
make read-vault NAME="my.secret apikey password"
make quarkus-dev                                # then: make quarkus-curl
```

A restarted `bao server -dev` loses its data and changes the tokens. Java and Rust must print the
same values.

## History

The crate was built in these steps, each one checked against the Java oracle:

1. Sources and ordinals, environment variables, profiles, expressions, converters, `.properties`.
2. Indexed properties and maps.
3. `#[derive(ConfigMapping)]`.
4. Secret keys handlers, `Duration`, the OpenBao source and `aes-gcm-nopadding`.
