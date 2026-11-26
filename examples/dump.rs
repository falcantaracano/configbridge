//! Dumps the effective configuration, for operation and diagnostics.
//!
//! Usage:
//!   cargo run --example dump -- [--cwd DIR] [--res DIR]... [-Dkey=value]...
//!
//! `--cwd` acts as the current directory (`.env`, `config/application.properties`; default `.`) and
//! each `--res` as a resource directory (`application.properties`,
//! `META-INF/microprofile-config.properties`; default `.`). The process environment is used.

use std::path::PathBuf;

use configbridge::ConfigBuilder;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut cwd = PathBuf::from(".");
    let mut res: Vec<PathBuf> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--cwd" => cwd = PathBuf::from(it.next().expect("--cwd needs a value")),
            "--res" => res.push(PathBuf::from(it.next().expect("--res needs a value"))),
            _ => {}
        }
    }
    if res.is_empty() {
        res.push(PathBuf::from("."));
    }

    let config = ConfigBuilder::new()
        .system_properties_from_args(args.iter())
        .env_from_process()
        .default_files(&cwd, &res)
        .build()
        .unwrap_or_else(|e| {
            eprintln!("error: {e}");
            std::process::exit(1);
        });

    println!(
        "# active profiles: {:?}  (lookup order: {:?})",
        config.profiles(),
        config.profile_chain()
    );
    for s in config.sources() {
        println!("# source {:>4}  {}", s.ordinal(), s.name());
    }
    for (name, value) in config.effective_config() {
        match value {
            Ok(v) => println!(
                "{name}={}   # {} ({})",
                v.value, v.source_name, v.source_ordinal
            ),
            Err(e) => println!("{name}=<error: {e}>"),
        }
    }
}
