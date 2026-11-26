//! Reads properties (decrypting / resolving them) with the full configuration of a Quarkus
//! application.
//!
//! Usage:
//!   cargo run --example read_secret -- --res <dir-with-application.properties> [name...]
//!   cargo run --features vault --example read_secret -- --res <dir> [name...]
//!
//! Reads `my.secret` by default. For each name it prints the value and the source it comes from.
//!
//! - Without the `vault` feature only files, environment variables and `-Dname=value` properties
//!   are read.
//! - With `--features vault`, if `application.properties` defines `quarkus.vault.url`, the
//!   OpenBao/Vault source (ordinal 270) is also enabled with the same configuration `quarkus-vault`
//!   uses (`quarkus.vault.authentication.client-token`, `secret-config-kv-path`...). If the token
//!   comes from `${VAULT_TOKEN}`, that environment variable must be set.
//! - `${aes-gcm-nopadding::...}` values are decrypted with the key from the configuration itself.

use std::path::PathBuf;

use configbridge::ConfigBuilder;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut cwd = PathBuf::from(".");
    let mut res: Vec<PathBuf> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--cwd" => cwd = PathBuf::from(it.next().expect("--cwd needs a value")),
            "--res" => res.push(PathBuf::from(it.next().expect("--res needs a value"))),
            other => names.push(other.to_string()),
        }
    }
    if res.is_empty() {
        res.push(PathBuf::from("."));
    }
    if names.is_empty() {
        names.push("my.secret".to_string());
    }

    let builder = ConfigBuilder::new()
        .system_properties_from_args(args.iter())
        .env_from_process()
        .default_files(&cwd, &res)
        .with_aes_gcm_secret_handler();
    #[cfg(feature = "vault")]
    let builder = builder.with_vault();
    let config = builder.build().unwrap_or_else(|e| {
        eprintln!("error: {e}");
        std::process::exit(1);
    });

    let mut failures = 0;
    for name in &names {
        match config.config_value(name) {
            Ok(Some(cv)) => println!(
                "{name} = {}   [source: {} (ordinal {})]",
                cv.value, cv.source_name, cv.source_ordinal
            ),
            Ok(None) => {
                println!("{name}: does not exist");
                failures += 1;
            }
            Err(e) => {
                println!("{name}: error: {e}");
                failures += 1;
            }
        }
    }
    if failures > 0 {
        std::process::exit(1);
    }
}
