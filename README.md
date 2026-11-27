# configbridge

Layered configuration for Rust that follows the **SmallRye Config / Quarkus** model, so that Java
(Quarkus) and Rust processes can read **the same files** with the same rules.

Reference behavior: SmallRye Config **3.17.2** (the version shipped with Quarkus **3.39.4**).

> This is an independent project. It is not affiliated with or endorsed by Red Hat, Quarkus or
> SmallRye. Those names are used only to describe compatibility.

## Installation

```toml
[dependencies]
configbridge = "0.1"
# With the OpenBao / HashiCorp Vault source:
# configbridge = { version = "0.1", features = ["vault"] }
```

| Feature | Default | Provides |
|---|---|---|
| `derive` | yes | `#[derive(ConfigMapping)]` |
| `crypto` | yes | `aes-gcm-nopadding` secret handler |
| `vault` | no | OpenBao / Vault source |

## Usage

Create `resources/application.properties` next to your `Cargo.toml`:

```properties
app.server.port=8080
%dev.app.server.port=9090
```

Then use it from `src/main.rs`:

```rust,no_run
use std::path::Path;

use configbridge::ConfigBuilder;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = ConfigBuilder::new()
        .system_properties_from_args(std::env::args()) // -Dquarkus.profile=dev
        .env_from_process()
        .default_files(Path::new("."), &["./resources".into()])
        .build()?;

    let port: u16 = config.get("app.server.port")?;
    let limit: i64 = config.get_with_default("app.limit", "1000")?;

    println!("app.server.port = {port}");
    println!("app.limit = {limit}");
    Ok(())
}
```

`cargo run` uses the default profile, `prod`:

```text
app.server.port = 8080
app.limit = 1000
```

`cargo run -- -Dquarkus.profile=dev` activates the `dev` profile:

```text
app.server.port = 9090
app.limit = 1000
```

Relative paths are resolved against the directory the program runs from. In a project shared with
Java, point the resource directory to `./src/main/resources`.

To dump the effective configuration (active profiles, sources by ordinal and the origin of every
value), run the `dump` example from a clone of the
[repository](https://github.com/falcantaracano/configbridge):

```sh
cargo run --example dump -- --cwd . --res path/to/resources -Dquarkus.profile=dev
```

## What is implemented

| Area | Detail |
|---|---|
| Sources and ordinals | system 400, environment 300, `.env` 295, `./config/application.properties` 260, `application.properties` 250, `META-INF/microprofile-config.properties` 100; `config_ordinal` in any source; at equal ordinal the source added first wins |
| Environment variables | exact name, then `_` for every non alphanumeric character, then upper case (`foo."bar".baz` → `FOO__BAR__BAZ`) |
| Profiles | `%profile.key`, multiple profiles (the last one wins), `%a,b.key`, multi-level parent profile, `application-{profile}.properties` |
| Expressions | `${a}`, `${a:def}`, `${a${b}}`, `${a}${b}`, nested lazy defaults, cycle detection |
| Values | empty = cleared property; `get`, `get_optional`, `get_with_default`, `get_optional_with_default`, `get_values` |
| Converters | `String`, `bool`, integers, `f32`/`f64` (Java grammar), `char`, `PathBuf`, `IpAddr`, `Duration` (Quarkus formats) |
| Collections | comma separated lists, indexed properties (`a[0]`), maps (`get_map`, `get_map_lists`) |
| Mappings | `#[derive(ConfigMapping)]`, the counterpart of `@ConfigMapping` |
| Secrets | `${handler::value}`, custom handlers, `aes-gcm-nopadding`, OpenBao / Vault |

## Design decisions

- **Default profile is `prod`.** Quarkus uses the profile it was built with; Rust has no build phase.
- **Profile properties** are `quarkus.profile` and `quarkus.config.profile.parent`;
  `smallrye.config.profile` and `mp.config.profile` are equivalent. Use `profile_keys` to change them.
- **The "classpath" is a list of resource directories** (`default_files`); the first ones win.
- **System properties are `-Dkey=value` arguments.**
- **Files shared with Java:** put keys that only Rust reads under a prefix that no Java
  `@ConfigMapping` uses, in case `quarkus.config.mapping.validate-unknown` is enabled.

## Config mappings

The snippets in this section and in [Secrets](#secrets) are fragments, not complete programs.
`Config::builder()` is the same as `ConfigBuilder::new()`, `cwd` is the working directory (`&Path`)
and `resources` is the list of resource directories (`Vec<PathBuf>`).

```rust,ignore
#[derive(ConfigMapping)]
#[config_mapping(prefix = "app.broker")]    // naming = "kebab" (default) | "snake" | "verbatim"
struct Broker {
    host: String,
    #[config(default = "8080")] port: u16,          // @WithDefault
    api_key: Option<String>,                        // property "api-key"
    #[config(name = "max-retries")] retries: u32,   // @WithName
    tags: Vec<String>,                              // commas or tags[0], tags[1]
    labels: BTreeMap<String, String>,               // labels.k=v
    #[config(group)] tls: Tls,                      // nested group (another derive)
    #[config(group)] proxy: Option<Proxy>,
    #[config(group)] endpoints: BTreeMap<String, Endpoint>,
    #[config(group)] hooks: Vec<Hook>,              // hooks[0].name ...
    #[config(group, parent_name)] common: Common,   // @WithParentName
}

let config = Config::builder()
    .default_files(cwd, &resources)
    .with_mapping::<Broker>()
    .build()?; // validated here
let broker: &Broker = config.mapping::<Broker>().unwrap();
```

- All errors are collected and returned together (`ConfigError::Mapping`).
- `smallrye.config.mapping.validate-unknown` (default `true`, `ConfigBuilder::validate_unknown`):
  a property under a registered prefix that no field consumes is an error (SRCFG00050).
- `Option<Group>` is only created if some property matches the group. Fields with a default count as
  present, as in SmallRye.
- Not supported yet (the derive reports a compile error): `default` on maps, `Option<Vec<group>>`,
  `Map<K, Vec<group>>`, `Set`, custom converters, `@WithKeys`, `@WithDefaults`, bean validation.

## Secrets

### Custom handlers

```rust,ignore
struct Rev;
impl SecretKeysHandler for Rev {
    fn name(&self) -> &str { "rev" }
    fn decode(&self, secret: &str) -> Result<String, String> {
        Ok(secret.chars().rev().collect())
    }
}
let config = Config::builder().with_secret_handler(Rev).default_files(cwd, &resources).build()?;
```

Everything after `::` is the key (there is no default), and the result is not expanded again.
`with_secret_handler_factory` creates a handler lazily, with access to the configuration.

### `aes-gcm-nopadding` (feature `crypto`)

Compatible with `smallrye-config-crypto`. A value produced by
`quarkus config set --encrypt my.secret 1234` can be read from Rust:

```properties
my.secret=${aes-gcm-nopadding::DLTb_9zx...}
smallrye.config.secret-handler.aes-gcm-nopadding.encryption-key=DDne5obnfH1RSeTg71xSZg
```

```rust,ignore
let config = Config::builder()
    .with_aes_gcm_secret_handler()
    .default_files(cwd, &resources)
    .build()?;
let password: String = config.get("my.secret")?;
```

`aes_gcm_encrypt` and the `encrypt_secret` example produce encrypted values; the `read_secret`
example reads them. Only 12 and 16 byte IVs are accepted.

### OpenBao / Vault (feature `vault`)

```rust,ignore
let config = Config::builder().default_files(cwd, &resources).with_vault().build()?;
```

Same property names and defaults as `quarkus-vault`: `quarkus.vault.url`,
`quarkus.vault.authentication.client-token`, `quarkus.vault.secret-config-kv-path`,
`quarkus.vault.kv-secret-engine-mount-path`, `quarkus.vault.kv-secret-engine-version`,
`quarkus.vault.secret-config-cache-period`, `connect-timeout`, `read-timeout`. Ordinal 270.
Secrets are read lazily and cached.

Not supported: other authentication methods (AppRole, Kubernetes...), `tls.ca-cert`, namespaces.

## Compatibility

Behavior is checked against a real SmallRye Config 3.17.2 with a Java oracle (see
[the development guide](https://github.com/falcantaracano/configbridge/blob/main/docs/DEVELOPMENT.md)).
Known and accepted differences:

- Only ASCII digits are accepted in numbers and indexes.
- A blank value for a numeric type is not treated as empty.
- Environment variable names are case sensitive on Windows too.
- `std::time::Duration` cannot be negative.
- Where Java depends on `HashSet` order, the last name in alphabetical order wins.
- A missing `encryption-key` is a `ConfigError::SecretHandler`, not a "missing property".

## Not implemented yet

`quarkus.config.locations`, YAML, `${quarkus.uuid}`, hot reload, and enumeration of names that only
exist as environment variables.

## License

Apache-2.0.
