//! Parser for the Java `.properties` format (`java.util.Properties`).
//!
//! Implemented rules (`Properties.load` format):
//! - blank lines ignored; comments with `#` or `!` as first non-blank character;
//! - key/value separator: first unescaped `=`, `:` or blank;
//! - line continuation with a trailing `\` (odd number of backslashes); leading blanks of the next
//!   line are discarded;
//! - escapes `\t \n \r \f`, `\uXXXX` (with surrogate pairs) and `\<other>` = that character;
//! - if a key is repeated, the last one wins.

use crate::error::ConfigError;

fn is_ws(c: char) -> bool {
    c == ' ' || c == '\t' || c == '\u{000C}'
}

fn split_lines(s: &str) -> Vec<(usize, &str)> {
    let bytes = s.as_bytes();
    let mut lines = Vec::new();
    let (mut start, mut i, mut n) = (0usize, 0usize, 1usize);
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => {
                lines.push((n, &s[start..i]));
                i += 1;
                start = i;
                n += 1;
            }
            b'\r' => {
                lines.push((n, &s[start..i]));
                i += 1;
                if i < bytes.len() && bytes[i] == b'\n' {
                    i += 1;
                }
                start = i;
                n += 1;
            }
            _ => i += 1,
        }
    }
    if start < bytes.len() {
        lines.push((n, &s[start..]));
    }
    lines
}

fn ends_with_odd_backslashes(s: &str) -> bool {
    s.chars().rev().take_while(|&c| c == '\\').count() % 2 == 1
}

fn read_hex4(chars: &[char], at: usize) -> Result<u32, String> {
    if at + 4 > chars.len() {
        return Err("incomplete \\u escape".into());
    }
    let mut v = 0u32;
    for &c in &chars[at..at + 4] {
        let d = c
            .to_digit(16)
            .ok_or_else(|| format!("invalid hexadecimal digit '{c}' in \\u escape"))?;
        v = v * 16 + d;
    }
    Ok(v)
}

/// `idx` points to the character after the backslash. Returns (character, characters consumed).
fn read_escape(chars: &[char], idx: usize) -> Result<(char, usize), String> {
    match chars[idx] {
        't' => Ok(('\t', 1)),
        'n' => Ok(('\n', 1)),
        'r' => Ok(('\r', 1)),
        'f' => Ok(('\u{000C}', 1)),
        'u' => {
            let hi = read_hex4(chars, idx + 1)?;
            if (0xD800..0xDC00).contains(&hi) {
                if chars.get(idx + 5) == Some(&'\\') && chars.get(idx + 6) == Some(&'u') {
                    let lo = read_hex4(chars, idx + 7)?;
                    if (0xDC00..0xE000).contains(&lo) {
                        let cp = 0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00);
                        return char::from_u32(cp)
                            .map(|c| (c, 11))
                            .ok_or_else(|| "invalid surrogate pair".to_string());
                    }
                }
                return Err("\\u escape with a high surrogate without a low surrogate".into());
            }
            char::from_u32(hi)
                .map(|c| (c, 5))
                .ok_or_else(|| "invalid \\u escape (lone low surrogate)".to_string())
        }
        other => Ok((other, 1)),
    }
}

fn parse_logical(
    logical: &str,
    line: usize,
    origin: &str,
) -> Result<(String, String), ConfigError> {
    let err = |reason: String| ConfigError::Parse {
        origin: origin.to_string(),
        line,
        reason,
    };
    let chars: Vec<char> = logical.chars().collect();
    let mut idx = 0;
    let mut key = String::new();
    while idx < chars.len() {
        let c = chars[idx];
        if c == '\\' {
            idx += 1;
            if idx >= chars.len() {
                break;
            }
            let (ch, used) = read_escape(&chars, idx).map_err(&err)?;
            key.push(ch);
            idx += used;
            continue;
        }
        if c == '=' || c == ':' || is_ws(c) {
            break;
        }
        key.push(c);
        idx += 1;
    }
    while idx < chars.len() && is_ws(chars[idx]) {
        idx += 1;
    }
    if idx < chars.len() && (chars[idx] == '=' || chars[idx] == ':') {
        idx += 1;
        while idx < chars.len() && is_ws(chars[idx]) {
            idx += 1;
        }
    }
    let mut value = String::new();
    while idx < chars.len() {
        let c = chars[idx];
        if c == '\\' {
            idx += 1;
            if idx >= chars.len() {
                break;
            }
            let (ch, used) = read_escape(&chars, idx).map_err(&err)?;
            value.push(ch);
            idx += used;
            continue;
        }
        value.push(c);
        idx += 1;
    }
    Ok((key, value))
}

/// Parses the content of a `.properties` file. `origin` is only used in error messages.
/// Returns the pairs in order of appearance (with repeated keys, the last must prevail when they are
/// collected into a map).
pub fn parse(input: &str, origin: &str) -> Result<Vec<(String, String)>, ConfigError> {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let lines = split_lines(input);
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let (lineno, raw) = lines[i];
        i += 1;
        let trimmed = raw.trim_start_matches(is_ws);
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('#') || trimmed.starts_with('!') {
            continue;
        }
        let mut logical = String::from(trimmed);
        while ends_with_odd_backslashes(&logical) {
            logical.pop();
            if i < lines.len() {
                logical.push_str(lines[i].1.trim_start_matches(is_ws));
                i += 1;
            } else {
                break;
            }
        }
        out.push(parse_logical(&logical, lineno, origin)?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Vec<(String, String)> {
        parse(s, "test").unwrap()
    }
    fn kv(k: &str, v: &str) -> (String, String) {
        (k.to_string(), v.to_string())
    }

    #[test]
    fn separators_and_spaces() {
        assert_eq!(
            p("a=1\nb: 2\nc   3\n d  =  4"),
            vec![kv("a", "1"), kv("b", "2"), kv("c", "3"), kv("d", "4")]
        );
    }

    #[test]
    fn comments_and_blank_lines() {
        assert_eq!(p("# c\n! c\n\n   \na=1"), vec![kv("a", "1")]);
    }

    #[test]
    fn value_keeps_trailing_blanks() {
        assert_eq!(p("a=1  "), vec![kv("a", "1  ")]);
    }

    #[test]
    fn line_continuation() {
        assert_eq!(
            p("a=one\\\n    two\\\n  three"),
            vec![kv("a", "onetwothree")]
        );
        // double backslash = literal backslash, no continuation
        assert_eq!(p("a=x\\\\\nb=y"), vec![kv("a", "x\\"), kv("b", "y")]);
    }

    #[test]
    fn escapes() {
        assert_eq!(p("a=\\t\\n\\u00e9\\ x"), vec![kv("a", "\t\né x")]);
        assert_eq!(p("k\\ ey=1"), vec![kv("k ey", "1")]);
        assert_eq!(p("a=\\uD83D\\uDE00"), vec![kv("a", "😀")]);
        assert_eq!(p("a=\\${x}"), vec![kv("a", "${x}")]);
    }

    #[test]
    fn crlf_and_duplicates() {
        assert_eq!(p("a=1\r\na=2\r\n"), vec![kv("a", "1"), kv("a", "2")]);
    }

    #[test]
    fn key_without_value() {
        assert_eq!(p("alone\nempty="), vec![kv("alone", ""), kv("empty", "")]);
    }

    #[test]
    fn invalid_unicode_escape() {
        assert!(parse("a=\\u12", "t").is_err());
        assert!(parse("a=\\uZZZZ", "t").is_err());
    }
}
