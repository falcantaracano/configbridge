//! Encrypts a text with the `aes-gcm-nopadding` handler and prints the line ready for
//! `application.properties`.
//!
//! Usage:
//!   cargo run --example encrypt_secret -- <property> <text> <encryption-key> [--decode]
//!   cargo run --example encrypt_secret -- <property> <text> --res <dir-with-application.properties>
//!
//! With `--res` the key is read from `smallrye.config.secret-handler.aes-gcm-nopadding.encryption-key`
//! (and `...encryption-key-decode`) in the `application.properties` of that directory, which is the
//! same one the Quarkus application uses. With an explicit key, `--decode` means it is base64url.

use std::path::PathBuf;

use configbridge::ConfigBuilder;

const KEY: &str = "smallrye.config.secret-handler.aes-gcm-nopadding.encryption-key";
const DECODE: &str = "smallrye.config.secret-handler.aes-gcm-nopadding.encryption-key-decode";

fn exit_with(msg: &str, code: i32) -> ! {
    eprintln!("{msg}");
    std::process::exit(code)
}

fn main() {
    let mut pos: Vec<String> = Vec::new();
    let mut decode = false;
    let mut res: Option<PathBuf> = None;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--decode" => decode = true,
            "--res" => {
                res = Some(PathBuf::from(
                    it.next()
                        .unwrap_or_else(|| exit_with("--res needs a value", 2)),
                ))
            }
            _ => pos.push(a),
        }
    }
    if pos.len() < 2 || (pos.len() == 2 && res.is_none()) || pos.len() > 3 {
        exit_with(
            "usage: encrypt_secret <property> <text> (<encryption-key> [--decode] | --res <dir>)",
            2,
        );
    }
    let (key, decode) = if let Some(key) = pos.get(2) {
        (key.clone(), decode)
    } else {
        let dir = res.unwrap();
        let config = ConfigBuilder::new()
            .default_files(&PathBuf::from("."), &[dir.clone()])
            .build()
            .unwrap_or_else(|e| exit_with(&format!("error: {e}"), 1));
        let key: String = config.get(KEY).unwrap_or_else(|e| {
            exit_with(&format!("{KEY} not found in {}: {e}", dir.display()), 1)
        });
        let decode = config.get::<bool>(DECODE).unwrap_or(false);
        (key, decode)
    };
    match configbridge::aes_gcm_encrypt(&key, decode, &pos[1]) {
        Ok(t) => println!("{}=${{aes-gcm-nopadding::{t}}}", pos[0]),
        Err(e) => exit_with(&format!("error: {e}"), 1),
    }
}
