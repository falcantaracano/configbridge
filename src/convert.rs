//! Value converters (`String` -> type).
//!
//! Verified against SmallRye Config 3.17.2: booleans `true`, `1`, `yes`, `y`, `on`, `ja`, `j`, `si`,
//! `sim`, `oui` (case insensitive, trimming spaces) are true and any other value is false; numbers
//! are trimmed; decimals follow the `Double.valueOf` grammar. Lists (`a,b,c`) are split on unescaped
//! commas (`\,` = literal comma, `\\` = literal backslash).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;

pub trait FromConfig: Sized {
    const TYPE_NAME: &'static str;
    fn from_config(value: &str) -> Result<Self, String>;
}

/// SmallRye's numeric and address converters trim the value before converting
/// (`TrimmingConverter`).
macro_rules! from_str_impl {
    ($($t:ty),* $(,)?) => {$(
        impl FromConfig for $t {
            const TYPE_NAME: &'static str = stringify!($t);
            fn from_config(value: &str) -> Result<Self, String> {
                value.trim().parse::<$t>().map_err(|e| e.to_string())
            }
        }
    )*};
}

from_str_impl!(
    i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, IpAddr, Ipv4Addr, Ipv6Addr
);

/// Java's `Double.valueOf` grammar: trims spaces, `NaN`, `Infinity` (signed), decimals with an
/// optional exponent, `f/F/d/D` suffix and hexadecimal floats (`0x1.8p3`). Rejects what only Rust
/// accepts (lowercase `inf`, `nan`, `infinity`).
pub(crate) fn parse_java_f64(value: &str) -> Result<f64, String> {
    let err = || format!("invalid decimal value: '{value}'");
    let t = value.trim();
    let (neg, body) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let sign = |v: f64| if neg { -v } else { v };
    match body {
        "NaN" => return Ok(f64::NAN),
        "Infinity" => return Ok(sign(f64::INFINITY)),
        "" => return Err(err()),
        _ => {}
    }
    // Type suffix, if it follows a digit or a dot.
    let mut body = body;
    if let Some(last) = body.chars().last() {
        if "fFdD".contains(last) && body.len() > 1 {
            let prev = body[..body.len() - last.len_utf8()].chars().last();
            if prev.is_some_and(|c| c.is_ascii_digit() || c == '.') {
                body = &body[..body.len() - 1];
            }
        }
    }
    if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        return parse_hex_float(hex).map(sign).ok_or_else(err);
    }
    let valid = body.chars().any(|c| c.is_ascii_digit())
        && body
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'));
    if !valid {
        return Err(err());
    }
    body.parse::<f64>().map(sign).map_err(|_| err())
}

/// `h[.h]p[+-]d` (the binary exponent is mandatory, as in Java).
fn parse_hex_float(s: &str) -> Option<f64> {
    let (mant, exp) = s.split_once(['p', 'P'])?;
    let exp: i32 = exp.parse().ok()?;
    let (int, frac) = match mant.split_once('.') {
        Some((i, f)) => (i, f),
        None => (mant, ""),
    };
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    let mut v = 0f64;
    for c in int.chars() {
        v = v * 16.0 + f64::from(c.to_digit(16)?);
    }
    let mut scale = 1.0 / 16.0;
    for c in frac.chars() {
        v += f64::from(c.to_digit(16)?) * scale;
        scale /= 16.0;
    }
    Some(v * 2f64.powi(exp))
}

impl FromConfig for f64 {
    const TYPE_NAME: &'static str = "f64";
    fn from_config(value: &str) -> Result<Self, String> {
        parse_java_f64(value)
    }
}

impl FromConfig for f32 {
    const TYPE_NAME: &'static str = "f32";
    fn from_config(value: &str) -> Result<Self, String> {
        parse_java_f64(value).map(|v| v as f32)
    }
}

impl FromConfig for String {
    const TYPE_NAME: &'static str = "String";
    fn from_config(value: &str) -> Result<Self, String> {
        Ok(value.to_string())
    }
}

impl FromConfig for bool {
    const TYPE_NAME: &'static str = "bool";
    fn from_config(value: &str) -> Result<Self, String> {
        // Verified against SmallRye 3.17.2 `Converters.BooleanConverter`: the value is trimmed,
        // case is ignored and any other value is `false` (SmallRye only logs it).
        Ok(matches!(
            value.trim().to_lowercase().as_str(),
            "true" | "1" | "yes" | "y" | "on" | "ja" | "j" | "si" | "sim" | "oui"
        ))
    }
}

impl FromConfig for std::time::Duration {
    const TYPE_NAME: &'static str = "Duration";
    fn from_config(value: &str) -> Result<Self, String> {
        crate::duration::parse_duration(value)?.ok_or_else(|| "empty value".to_string())
    }
}

impl FromConfig for char {
    const TYPE_NAME: &'static str = "char";
    fn from_config(value: &str) -> Result<Self, String> {
        let mut it = value.chars();
        match (it.next(), it.next()) {
            (Some(c), None) => Ok(c),
            _ => Err("expected exactly one character".into()),
        }
    }
}

impl FromConfig for PathBuf {
    const TYPE_NAME: &'static str = "PathBuf";
    fn from_config(value: &str) -> Result<Self, String> {
        Ok(PathBuf::from(value))
    }
}

/// Splits a value into items on unescaped commas. Empty items are discarded.
pub(crate) fn split_values(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
            }
            ',' => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn booleans() {
        for v in [
            "true", "1", "YES", "Y", "ON", "yes", "On", "si", "SIM", "oui", "ja", " true ",
        ] {
            assert!(bool::from_config(v).unwrap(), "{v}");
        }
        for v in ["false", "0", "no", "off", "anything", ""] {
            assert!(!bool::from_config(v).unwrap(), "{v}");
        }
    }

    #[test]
    fn numbers() {
        assert_eq!(i32::from_config("42").unwrap(), 42);
        assert!(i32::from_config("4.2").is_err());
        assert_eq!(i64::from_config(" 42 ").unwrap(), 42);
        assert_eq!(f64::from_config("1.5").unwrap(), 1.5);
        assert!(f64::from_config("1,5").is_err());
        // Java grammar: accepts suffixes, hex, Infinity/NaN; rejects Rust-only inf and nan.
        assert_eq!(f64::from_config("1.5d").unwrap(), 1.5);
        assert_eq!(f64::from_config("1.5F").unwrap(), 1.5);
        assert_eq!(f64::from_config("0x1p3").unwrap(), 8.0);
        assert_eq!(f64::from_config("5.").unwrap(), 5.0);
        assert_eq!(f64::from_config("-Infinity").unwrap(), f64::NEG_INFINITY);
        assert!(f64::from_config("NaN").unwrap().is_nan());
        assert!(f64::from_config("inf").is_err());
        assert!(f64::from_config("nan").is_err());
        assert!(f64::from_config("abc").is_err());
    }

    #[test]
    fn lists() {
        assert_eq!(split_values("dog,cat,turtle"), ["dog", "cat", "turtle"]);
        assert_eq!(split_values("a\\,b,c"), ["a,b", "c"]);
        assert_eq!(split_values("a\\\\,b"), ["a\\", "b"]);
        assert_eq!(split_values("a,,b,"), ["a", "b"]);
    }
}
