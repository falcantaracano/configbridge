//! Quarkus 3.39.4 `Duration` converter (`io.quarkus.runtime.configuration.DurationConverter`) with
//! `java.time.Duration.parse` for the ISO-8601 formats.
//!
//! Accepted: `5` (seconds), `5s`, `10m`, `1h`, `2d`, `150ms`, `1.5s`, `1h30m`, `PT10M`, `P1DT2H`…
//! Difference with Java: `std::time::Duration` has no negative values, so a negative result is an
//! error. Also, in Java the duration can exceed what is representable here (`u64` seconds).

use std::time::Duration;

const NANOS: i128 = 1_000_000_000;

fn is_numeric(s: &str) -> bool {
    let b = s.as_bytes();
    let start = usize::from(matches!(b.first(), Some(b'-' | b'+')));
    start < b.len() && b[start..].iter().all(u8::is_ascii_digit)
}

fn is_decimal(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() {
        return false;
    }
    let start = usize::from(matches!(b[0], b'-' | b'+'));
    let mut dot = false;
    for &c in &b[start..] {
        if c == b'.' {
            if dot {
                return false;
            }
            dot = true;
        } else if !c.is_ascii_digit() {
            return false;
        }
    }
    dot
}

fn starts_like_digits(s: &str) -> bool {
    match s.as_bytes()[0] {
        b'0'..=b'9' => true,
        b'-' | b'+' => s.len() < 2 || s.as_bytes()[1] != b'P',
        _ => false,
    }
}

fn to_duration(nanos: i128, original: &str) -> Result<Duration, String> {
    if nanos < 0 {
        return Err(format!(
            "negative duration not supported by std::time::Duration: '{original}'"
        ));
    }
    let secs =
        u64::try_from(nanos / NANOS).map_err(|_| format!("duration too large: '{original}'"))?;
    Ok(Duration::new(secs, (nanos % NANOS) as u32))
}

/// Port of `Duration.parse` (pattern `([-+]?)P(?:([-+]?[0-9]+)D)?(T(?:([-+]?[0-9]+)H)?(?:([-+]?[0-9]+)M)?
/// (?:([-+]?[0-9]+)(?:[.,]([0-9]{0,9}))?S)?)?`, case insensitive).
fn iso_parse(text: &str) -> Result<i128, String> {
    let err = || format!("Text cannot be parsed to a Duration: {text}");
    let b: Vec<char> = text.chars().collect();
    let mut i = 0;
    let negate = match b.first() {
        Some('-') => {
            i += 1;
            true
        }
        Some('+') => {
            i += 1;
            false
        }
        _ => false,
    };
    if !matches!(b.get(i), Some('P' | 'p')) {
        return Err(err());
    }
    i += 1;

    // Number with an optional sign: returns (value, new index) only if followed by the given letter.
    let number =
        |from: usize, unit: char, allow_frac: bool| -> Option<(i128, Option<String>, usize)> {
            let mut j = from;
            let neg = match b.get(j) {
                Some('-') => {
                    j += 1;
                    true
                }
                Some('+') => {
                    j += 1;
                    false
                }
                _ => false,
            };
            let ds = j;
            while b.get(j).is_some_and(char::is_ascii_digit) {
                j += 1;
            }
            if j == ds {
                return None;
            }
            let digits: String = b[ds..j].iter().collect();
            let mut frac = None;
            if allow_frac && matches!(b.get(j), Some('.' | ',')) {
                let fs = j + 1;
                let mut k = fs;
                while k < b.len() && k - fs < 9 && b[k].is_ascii_digit() {
                    k += 1;
                }
                frac = Some(b[fs..k].iter().collect::<String>());
                j = k;
            }
            if b.get(j).map(|c| c.to_ascii_uppercase()) != Some(unit) {
                return None;
            }
            let v: i128 = digits.parse().ok()?;
            let v = if neg { -v } else { v };
            // the fraction takes the sign of the seconds
            let frac = frac.map(|f| if neg { format!("-{f}") } else { f });
            Some((v, frac, j + 1))
        };

    let mut total: i128 = 0;
    let mut any = false;
    if let Some((d, _, j)) = number(i, 'D', false) {
        total += d * 86_400 * NANOS;
        i = j;
        any = true;
    }
    if matches!(b.get(i), Some('T' | 't')) {
        i += 1;
        let mut time_any = false;
        if let Some((h, _, j)) = number(i, 'H', false) {
            total += h * 3_600 * NANOS;
            i = j;
            time_any = true;
        }
        if let Some((m, _, j)) = number(i, 'M', false) {
            total += m * 60 * NANOS;
            i = j;
            time_any = true;
        }
        if let Some((s, frac, j)) = number(i, 'S', true) {
            total += s * NANOS;
            if let Some(f) = frac {
                let (neg, digits) = match f.strip_prefix('-') {
                    Some(d) => (true, d.to_string()),
                    None => (false, f),
                };
                if !digits.is_empty() {
                    let n: i128 = format!("{digits:0<9}").parse().map_err(|_| err())?;
                    total += if neg { -n } else { n };
                }
            }
            i = j;
            time_any = true;
        }
        if !time_any {
            return Err(err()); // `T` without any time section
        }
        any = true;
    }
    if i != b.len() || !any {
        return Err(err());
    }
    Ok(if negate { -total } else { total })
}

/// `DurationConverter.parseDuration`. `Ok(None)` is Java's `null` (value empty after trimming).
pub fn parse_duration(value: &str) -> Result<Option<Duration>, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let invalid = || format!("Invalid duration: {value}");
    if is_numeric(value) {
        let v: i64 = value.parse().map_err(|_| invalid())?;
        return to_duration(i128::from(v) * NANOS, value).map(Some);
    }
    let last = value.chars().last().unwrap();
    let last_lower = last.to_ascii_lowercase();
    let numeric_part = &value[..value.len() - last.len_utf8()];
    if is_numeric(numeric_part) {
        if let Ok(v) = numeric_part.parse::<i64>() {
            let secs = match last_lower {
                's' => Some(1),
                'm' => Some(60),
                'h' => Some(3_600),
                'd' => Some(86_400),
                _ => None,
            };
            if let Some(k) = secs {
                return to_duration(i128::from(v) * k * NANOS, value).map(Some);
            }
        } else if matches!(last_lower, 's' | 'm' | 'h' | 'd') {
            return Err(invalid()); // NumberFormatException from Long.parseLong
        }
    }
    // milliseconds
    let len = value.chars().count();
    if len > 2
        && last_lower == 's'
        && value[..value.len() - 1]
            .chars()
            .last()
            .map(|c| c.to_ascii_lowercase())
            == Some('m')
    {
        let num = &value[..value.len() - 2];
        if is_numeric(num) {
            let v: i64 = num.parse().map_err(|_| invalid())?;
            return to_duration(i128::from(v) * 1_000_000, value).map(Some);
        }
    }
    let text = if is_decimal(numeric_part) && matches!(last_lower, 'h' | 'm' | 's') {
        format!("PT{value}")
    } else if is_decimal(numeric_part) && last_lower == 'd' {
        format!("P{value}")
    } else if starts_like_digits(value) {
        format!("PT{value}")
    } else {
        value.to_string()
    };
    let nanos = iso_parse(&text).map_err(|_| invalid())?;
    to_duration(nanos, value).map(Some)
}
