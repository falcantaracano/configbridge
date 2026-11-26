//! Port of `io.smallrye.config.PropertyName.equals`: compares property names where `*` matches one
//! segment (or several trailing ones, like a "greedy" map) and `[*]` matches a numeric index.
//! Used to decide whether an `Option<G>` group must be created (`ConfigMappingContext.createRequired`).

fn last_index_of(s: &[char], ch: char, from: i64) -> i64 {
    let mut i = from.min(s.len() as i64 - 1);
    while i >= 0 {
        if s[i as usize] == ch {
            return i;
        }
        i -= 1;
    }
    -1
}

fn is_numeric(s: &[char], begin: i64, len: i64) -> bool {
    if s.is_empty() || begin + len <= begin {
        return false;
    }
    (begin..begin + len).all(|i| s[i as usize].is_ascii_digit())
}

fn is_numeric_equals(
    d: &[char],
    offset: i64,
    len: i64,
    o: &[char],
    ooffset: i64,
    olen: i64,
) -> bool {
    let mut pos = offset;
    for i in ooffset..ooffset + olen {
        if pos == -1 || pos as usize >= d.len() {
            return false;
        }
        let (dc, oc) = (d[pos as usize], o[i as usize]);
        if dc.is_ascii_digit() && oc.is_ascii_digit() && dc == oc {
            pos += 1;
        } else {
            return false;
        }
    }
    pos == offset + len
}

#[allow(clippy::too_many_arguments)]
fn eq_internal(
    name: &[char],
    offset: i64,
    len: i64,
    other: &[char],
    ooffset: i64,
    olen: i64,
) -> bool {
    if name == ['*'] && (other.is_empty() || other == ['"', '"']) {
        return false;
    }
    let mut mp = offset + len - 1;
    let mut i = ooffset + olen - 1;
    while i >= ooffset {
        if mp == -1 {
            return false;
        }
        let o = other[i as usize];
        let n = name[mp as usize];
        if n == '*' {
            if o == ']' {
                return false;
            } else if o == '"' {
                let bq = last_index_of(other, '"', i - 1);
                if bq != -1 {
                    i = bq;
                }
            } else {
                let pd = last_index_of(other, '.', i);
                i = if pd != -1 { pd + 1 } else { 0 };
                if mp + 1 == len {
                    if eq_internal(name, offset, mp, other, ooffset, i - ooffset) {
                        return true;
                    }
                    let new_olen = i - ooffset - 1;
                    for j in ooffset..ooffset + new_olen {
                        if other[j as usize] == '*' {
                            return false;
                        }
                    }
                    return eq_internal(name, offset, len, other, ooffset, new_olen);
                }
            }
        } else if o == ']' && n == ']' {
            let ob = last_index_of(other, '[', i);
            let nb = last_index_of(name, '[', mp);
            if ob != -1 && nb != -1 {
                if other[(ob + 1) as usize] == '*' && name[(nb + 1) as usize] == '*' {
                    i -= 2;
                    mp -= 3;
                } else if name[(nb + 1) as usize] == '*' && is_numeric(other, ob + 1, i - ob - 1) {
                    i = ob;
                    mp -= 3;
                    if mp + 4 == len {
                        if eq_internal(name, offset, mp + 1, other, ooffset, i - ooffset) {
                            return true;
                        }
                        return eq_internal(name, offset, nb, other, ooffset, ob - ooffset);
                    }
                } else if is_numeric_equals(name, nb + 1, mp - nb - 1, other, ob + 1, i - ob - 1) {
                    i = ob;
                    mp = nb - 1;
                } else {
                    return false;
                }
                i -= 1;
                continue;
            }
        } else if o != n {
            return false;
        }
        mp -= 1;
        i -= 1;
    }
    mp < offset
}

/// `PropertyName.equals(name, other)`: symmetric.
pub(crate) fn property_name_equals(name: &str, other: &str) -> bool {
    let a: Vec<char> = name.chars().collect();
    let b: Vec<char> = other.chars().collect();
    eq_internal(&a, 0, a.len() as i64, &b, 0, b.len() as i64)
        || eq_internal(&b, 0, b.len() as i64, &a, 0, a.len() as i64)
}

#[cfg(test)]
mod tests {
    use super::property_name_equals as eq;

    #[test]
    fn wildcards() {
        assert!(eq("a.b", "a.b"));
        assert!(!eq("a.b", "a.c"));
        assert!(eq("a.*", "a.x"));
        assert!(eq("a.*.b", "a.x.b"));
        assert!(eq("a.*.b", "a.\"x.y\".b"));
        assert!(!eq("a.*.b", "a.x.c"));
        assert!(eq("a[*]", "a[3]"));
        assert!(eq("a[*].b", "a[0].b"));
        assert!(!eq("a[*].b", "a[x].b"));
        assert!(eq("a.*", "a.x.y")); // greedy map: the last * matches several segments
        assert!(!eq("*", ""));
    }
}
