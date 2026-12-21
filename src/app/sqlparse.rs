//! Reading SQL typed by the user: the column names in an expression (found by DuckDB's own
//! parser), and splitting a script into statements.

use super::*;

/// A JSON value, as returned by `json_serialize_sql` (just enough of JSON to read it).
#[derive(Debug, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(kv) => kv.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    fn num(&self) -> Option<f64> {
        if let Json::Num(n) = self { Some(*n) } else { None }
    }
}

/// Parses JSON text; None if it is not valid JSON.
fn parse_json(s: &str) -> Option<Json> {
    fn ws(b: &[u8], i: &mut usize) {
        while *i < b.len() && b[*i].is_ascii_whitespace() {
            *i += 1;
        }
    }
    fn string(b: &[u8], i: &mut usize) -> Option<String> {
        *i += 1; // opening quote
        let mut out = Vec::new();
        while *i < b.len() {
            match b[*i] {
                b'"' => {
                    *i += 1;
                    return String::from_utf8(out).ok();
                }
                b'\\' => {
                    *i += 1;
                    match *b.get(*i)? {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'u' => {
                            let hex = std::str::from_utf8(b.get(*i + 1..*i + 5)?).ok()?;
                            let c = char::from_u32(u32::from_str_radix(hex, 16).ok()?).unwrap_or('\u{fffd}');
                            out.extend(c.to_string().as_bytes());
                            *i += 4;
                        }
                        c => out.push(c),
                    }
                    *i += 1;
                }
                c => {
                    out.push(c);
                    *i += 1;
                }
            }
        }
        None
    }
    fn value(b: &[u8], i: &mut usize) -> Option<Json> {
        ws(b, i);
        let v = match *b.get(*i)? {
            b'{' => {
                *i += 1;
                let mut kv = vec![];
                loop {
                    ws(b, i);
                    if b.get(*i) == Some(&b'}') {
                        *i += 1;
                        break;
                    }
                    let k = string(b, i)?;
                    ws(b, i);
                    if b.get(*i) != Some(&b':') {
                        return None;
                    }
                    *i += 1;
                    kv.push((k, value(b, i)?));
                    ws(b, i);
                    match b.get(*i)? {
                        b',' => *i += 1,
                        b'}' => {
                            *i += 1;
                            break;
                        }
                        _ => return None,
                    }
                }
                Json::Obj(kv)
            }
            b'[' => {
                *i += 1;
                let mut items = vec![];
                loop {
                    ws(b, i);
                    if b.get(*i) == Some(&b']') {
                        *i += 1;
                        break;
                    }
                    items.push(value(b, i)?);
                    ws(b, i);
                    match b.get(*i)? {
                        b',' => *i += 1,
                        b']' => {
                            *i += 1;
                            break;
                        }
                        _ => return None,
                    }
                }
                Json::Arr(items)
            }
            b'"' => Json::Str(string(b, i)?),
            b't' if b[*i..].starts_with(b"true") => {
                *i += 4;
                Json::Bool(true)
            }
            b'f' if b[*i..].starts_with(b"false") => {
                *i += 5;
                Json::Bool(false)
            }
            b'n' if b[*i..].starts_with(b"null") => {
                *i += 4;
                Json::Null
            }
            _ => {
                let start = *i;
                while *i < b.len() && matches!(b[*i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                    *i += 1;
                }
                Json::Num(std::str::from_utf8(&b[start..*i]).ok()?.parse().ok()?)
            }
        };
        Some(v)
    }
    let b = s.as_bytes();
    let mut i = 0;
    let v = value(b, &mut i)?;
    ws(b, &mut i);
    (i == b.len()).then_some(v)
}

/// Every column reference of a parsed statement: (byte offset, length, name parts).
fn column_refs(node: &Json, out: &mut Vec<(usize, usize, Vec<String>)>) {
    match node {
        Json::Obj(kv) => {
            if node.get("class") == Some(&Json::Str("COLUMN_REF".into())) {
                let names: Vec<String> = match node.get("column_names") {
                    Some(Json::Arr(a)) => a.iter().filter_map(|n| if let Json::Str(s) = n { Some(s.clone()) } else { None }).collect(),
                    _ => vec![],
                };
                let at = node.get("query_location").and_then(Json::num);
                let len = node.get("query_location_length").and_then(Json::num);
                if let (Some(at), Some(len)) = (at, len) {
                    out.push((at as usize, len as usize, names));
                }
            }
            kv.iter().for_each(|(_, v)| column_refs(v, out));
        }
        Json::Arr(items) => items.iter().for_each(|v| column_refs(v, out)),
        _ => {}
    }
}

/// Rewrites SQL typed by the user so it can name columns as they are shown: each column the
/// expression refers to by the name of a renamed, typed or computed column becomes that column's
/// expression. DuckDB's parser finds the references (not strings, function names or qualified
/// names like `s.qty`). Text DuckDB cannot parse is returned as is: running it reports the error.
pub fn resolve_names(conn: &Connection, cols: &[Column], sql: &str) -> String {
    const PREFIX: &str = "SELECT (";
    let lookup = |name: &str| -> Option<String> {
        let c = cols.iter().find(|c| c.name.eq_ignore_ascii_case(name))?;
        let e = c.expr();
        (e != q(&c.name)).then(|| format!("({e})"))
    };
    let query = format!("{PREFIX}{sql}\n)");
    let Ok(json) = conn.query_row("SELECT CAST(json_serialize_sql(?) AS VARCHAR)", [&query], |r| r.get::<_, String>(0)) else {
        return sql.to_string();
    };
    let Some(tree) = parse_json(&json) else { return sql.to_string() };
    if tree.get("error") == Some(&Json::Bool(true)) {
        return sql.to_string();
    }
    let mut refs = vec![];
    column_refs(&tree, &mut refs);
    // replace from the end, so earlier offsets stay valid
    refs.sort_by_key(|r| std::cmp::Reverse(r.0));
    let mut out = sql.to_string();
    for (at, len, names) in refs {
        let (Some(start), [name]) = (at.checked_sub(PREFIX.len()), names.as_slice()) else { continue };
        let end = start + len;
        if end > out.len() || !out.is_char_boundary(start) || !out.is_char_boundary(end) {
            continue;
        }
        if let Some(e) = lookup(name) {
            out.replace_range(start..end, &e);
        }
    }
    out
}

/// Splits a script on `;`, outside strings ('...', E'...', $tag$...$tag$), quoted names ("...")
/// and comments (-- to the end of the line, /* ... */ even nested). Comments are dropped.
pub fn split_sql(sql: &str) -> Vec<String> {
    let c: Vec<char> = sql.chars().collect();
    let (mut out, mut cur) = (vec![], String::new());
    let mut i = 0;
    while i < c.len() {
        let rest = &c[i..];
        match c[i] {
            '-' if rest.get(1) == Some(&'-') => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            '/' if rest.get(1) == Some(&'*') => {
                let mut depth = 0;
                while i < c.len() {
                    if c[i] == '/' && c.get(i + 1) == Some(&'*') {
                        depth += 1;
                        i += 2;
                    } else if c[i] == '*' && c.get(i + 1) == Some(&'/') {
                        depth -= 1;
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
                cur.push(' ');
                continue;
            }
            q @ ('\'' | '"') => {
                // E'...' strings take backslash escapes
                let backslash = q == '\'' && i > 0 && matches!(c[i - 1], 'E' | 'e') && (i < 2 || !c[i - 2].is_alphanumeric());
                cur.push(q);
                i += 1;
                while i < c.len() {
                    cur.push(c[i]);
                    if backslash && c[i] == '\\' && i + 1 < c.len() {
                        cur.push(c[i + 1]);
                        i += 2;
                        continue;
                    }
                    if c[i] == q {
                        if c.get(i + 1) == Some(&q) {
                            cur.push(q);
                            i += 2;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
                i += 1;
                continue;
            }
            '$' => {
                // $tag$ ... $tag$ (tag possibly empty)
                let tag_len = rest[1..].iter().take_while(|ch| ch.is_alphanumeric() || **ch == '_').count();
                if rest.get(1 + tag_len) == Some(&'$') {
                    let tag = &rest[..tag_len + 2];
                    // up to the same tag again (or the end)
                    let end = (tag.len()..rest.len())
                        .find(|&j| rest[j..].starts_with(tag))
                        .map_or(rest.len(), |j| j + tag.len());
                    cur.extend(&rest[..end]);
                    i += end;
                    continue;
                }
                cur.push('$');
            }
            ';' => {
                if !cur.trim().is_empty() {
                    out.push(cur.trim().to_string());
                }
                cur.clear();
            }
            ch => cur.push(ch),
        }
        i += 1;
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_reader() {
        assert_eq!(parse_json(r#"{"a": [1, -2.5e1, "x\"é", true, null]}"#).unwrap().get("a"), Some(&Json::Arr(vec![
            Json::Num(1.0),
            Json::Num(-25.0),
            Json::Str("x\"é".into()),
            Json::Bool(true),
            Json::Null
        ])));
        assert_eq!(parse_json("[1, 2"), None);
        assert_eq!(parse_json("{} x"), None);
    }

    #[test]
    fn statements() {
        let s = split_sql(
            "LOAD netquack; -- a comment; still comment\nSET VARIABLE x = 'a;b';\n/* block; /* nested; */ still */ SELECT \";\" AS c;\n\
             CREATE MACRO m(x) AS $$ x || ';' $$; SELECT $t$a;b$t$; SELECT E'it\\'s;' AS e",
        );
        assert_eq!(s, ["LOAD netquack", "SET VARIABLE x = 'a;b'", "SELECT \";\" AS c", "CREATE MACRO m(x) AS $$ x || ';' $$", "SELECT $t$a;b$t$", "SELECT E'it\\'s;' AS e"]);
    }
}
