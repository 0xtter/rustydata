//! Settings lists: one `name  value` line per setting, like the aggregator list (`Up`/`Down` move,
//! `Enter` edits a value, `Enter` on the first line accepts them). Used by `g^S` (save), `Y`/`gY`
//! (copy), `zo`/`zEnter` (open), `z.` (graph) and `z/` (regex). Here: the list itself and what
//! each command shows in it and makes of it.

use super::*;

/// The settings of a list: (name, value).
pub(super) type Fields = Vec<(String, String)>;

fn field(n: &str, v: &str) -> (String, String) {
    (n.to_string(), v.to_string())
}

fn get<'a>(fields: &'a [(String, String)], name: &str) -> Option<&'a str> {
    fields.iter().find(|f| f.0 == name).map(|f| f.1.as_str())
}

/// Values offered for a setting, picked in a list instead of typed; empty: typed.
fn choices(name: &str) -> &'static [&'static str] {
    match name {
        "format" => &["tsv", "csv", "json", "md"],
        "header" | "all as text" | "dot matches line breaks" | "^ $ match each line" | "literal text" | "cumulative" => &["true", "false"],
        "header row" => &["auto", "true", "false"],
        "join type" => &["inner", "outer", "full", "append"],
        "chart" => &["auto", "distribution", "bars", "points", "intervals"],
        "interval value" => &["auto", "count", "count distinct", "sum", "mean", "min", "max", "median"],
        "intervals drawn as" => &["auto", "stacked bars", "overlaid bars", "100% bars", "lines"],
        "points drawn as" => &["dots", "lines"],
        "bars sorted by" => &["value", "label"],
        "case" => &["auto", "ignore", "match"],
        _ => &[],
    }
}

impl<B: Backend> App<B> {
    /// Picks one of the values of a `choices` setting (join type...).
    pub(super) fn pick_choice(&mut self, name: &str) -> Res<String> {
        let items: Vec<String> = choices(name).iter().map(|c| c.to_string()).collect();
        let i = self.pick(&format!("{name}: "), &items).ok_or(CANCELLED)?;
        Ok(items[i].clone())
    }

    /// `z/`: how every regex command matches, kept for the session.
    pub(super) fn regex_form(&mut self) -> Res<()> {
        let mut fields = self.re_opts.fields();
        self.options_form("regex settings: ", "use", &mut fields, |_| {}, "")?;
        self.re_opts = RegexOpts::from_fields(&fields);
        let tag = self.re_opts.tag();
        self.msg(if tag.is_empty() { "regexes: default matching".to_string() } else { format!("regexes:{tag}") });
        Ok(())
    }

    /// The list: `go` is its first line (accepts), `fix` runs after each change (a new file
    /// extension changes the settings shown), `empty` is shown for an empty value. Esc cancels.
    pub(super) fn options_form(&mut self, label: &str, go: &str, fields: &mut Fields, fix: fn(&mut Fields), empty: &str) -> Res<()> {
        let mut sel = 0;
        loop {
            let width = fields.iter().map(|f| f.0.len()).max().unwrap_or(0);
            let shown = |v: &str| if v.is_empty() { empty.to_string() } else { v.to_string() };
            let items: Vec<String> = std::iter::once(format!("▶ {go}")).chain(fields.iter().map(|(n, v)| format!("  {n:<width$}  {}", shown(v)))).collect();
            match self.pick_from(label, &items, sel).ok_or(CANCELLED)? {
                0 => return Ok(()),
                i => {
                    sel = i;
                    let (name, value) = fields[i - 1].clone();
                    // Esc while editing keeps the old value and goes back to the list
                    // the values to pick from: this form's own (columns of the sheet...), else the usual
                    let options: Vec<String> = match self.form_choices.iter().find(|c| c.0 == name) {
                        Some(c) => c.1.clone(),
                        None => choices(&name).iter().map(|o| o.to_string()).collect(),
                    };
                    let new = if options.is_empty() {
                        self.prompt(&format!("{name}: "), &value, None)
                    } else {
                        let items = options.clone();
                        let at = options.iter().position(|o| *o == value).unwrap_or(0);
                        self.pick_from(&format!("{name}: "), &items, at).map(|j| items[j].clone())
                    };
                    if let Some(v) = new {
                        fields[i - 1].1 = v;
                        fix(fields);
                        sel = sel.min(fields.len());
                    }
                }
            }
        }
    }
}

/// `want` with the values already set in `old` (same name).
fn keep_values(mut want: Fields, old: &[(String, String)]) -> Fields {
    for w in &mut want {
        if let Some(v) = get(old, &w.0) {
            w.1 = v.to_string();
        }
    }
    want
}

// ---- saving and copying: COPY options ----

/// Settings of a text (CSV) output.
fn csv_fields(tab: bool) -> Fields {
    vec![field("delimiter", if tab { "\\t" } else { "," }), field("header", "true"), field("quote", "\""), field("null as", ""), field("other COPY options", "")]
}

/// Keeps `fields[0]` (path or format) and puts after it the settings of format `ext`: CSV ones
/// for csv/tsv, other COPY options for the other COPY formats, none for a database, a script or
/// Markdown.
fn refit(ext: &str, fields: &mut Fields) {
    let tab = matches!(ext, "tsv" | "tab");
    let want = match ext {
        "csv" | "txt" | "tsv" | "tab" => csv_fields(tab),
        "duckdb" | "ddb" | "db" | "sql" | "md" => vec![],
        _ => vec![field("other COPY options", "")],
    };
    // the default delimiter follows the extension (.csv ↔ .tsv), one set by hand stays
    let old: Fields = fields[1..].iter().filter(|f| !(f.0 == "delimiter" && (f.1 == "," || f.1 == "\\t"))).cloned().collect();
    let rest = keep_values(want, &old);
    fields.truncate(1);
    fields.extend(rest);
}

/// `g^S`: the path, then the settings of its format.
pub(super) fn save_fields(fields: &mut Fields) {
    let ext = loader::extension(&fields[0].1);
    refit(&ext, fields);
}

/// `Y`: the format (tsv, csv, json, md), then its settings.
pub(super) fn clip_fields(fields: &mut Fields) {
    let format = fields[0].1.clone();
    refit(&format, fields);
}

/// COPY options from the settings: the CSV ones when there are (else `base`), then the others.
pub(super) fn copy_opts_of(base: Option<&str>, fields: &[(String, String)]) -> String {
    let mut o: Vec<String> = match get(fields, "delimiter") {
        Some(d) => vec![
            "FORMAT csv".into(),
            format!("DELIMITER {}", lit(&d.replace("\\t", "\t"))),
            format!("HEADER {}", get(fields, "header").unwrap_or("true")),
            format!("QUOTE {}", lit(get(fields, "quote").unwrap_or("\""))),
            format!("NULLSTR {}", lit(get(fields, "null as").unwrap_or(""))),
        ],
        None => base.into_iter().map(String::from).collect(),
    };
    o.extend(get(fields, "other COPY options").map(str::trim).filter(|x| !x.is_empty()).map(String::from));
    o.join(", ")
}

/// The COPY options `Y` copies with (`fields[0]` is the format); None: a Markdown table.
pub(super) fn clip_opts(fields: &[(String, String)]) -> Option<String> {
    match fields[0].1.as_str() {
        "md" => None,
        "json" => Some(copy_opts_of(Some("FORMAT json, ARRAY true"), &fields[1..])),
        _ => Some(copy_opts_of(None, &fields[1..])),
    }
}

// ---- opening: reader arguments ----

/// Reader settings for a file of extension `ext` (empty value: DuckDB detects it).
pub(super) fn reader_fields(ext: &str, old: &[(String, String)]) -> Fields {
    let want = match ext {
        "csv" | "tsv" | "tab" | "txt" => vec![
            field("delimiter", ""),
            field("header row", "auto"),
            field("quote", ""),
            field("skip rows", ""),
            field("sample size", ""),
            field("all as text", "false"),
            field("other reader options", ""),
        ],
        _ => vec![field("other reader options", "")],
    };
    keep_values(want, old)
}

/// `zo`: the path, then the reader settings of its format.
pub(super) fn open_fields(fields: &mut Fields) {
    let rest = reader_fields(&loader::extension(&fields[0].1), &fields[1..]);
    fields.truncate(1);
    fields.extend(rest);
}

/// DuckDB reader arguments (`delim = ';', header = true`) from the reader settings.
pub(super) fn reader_args(fields: &[(String, String)]) -> String {
    let mut args = vec![];
    for (n, v) in fields {
        let v = v.trim();
        let arg = match n.as_str() {
            "delimiter" if !v.is_empty() => format!("delim = {}", lit(&v.replace("\\t", "\t"))),
            "quote" if !v.is_empty() => format!("quote = {}", lit(v)),
            "header row" if v != "auto" => format!("header = {v}"),
            "skip rows" if !v.is_empty() => format!("skip = {v}"),
            "sample size" if !v.is_empty() => format!("sample_size = {v}"),
            "all as text" if v == "true" => "all_varchar = true".into(),
            "other reader options" if !v.is_empty() => v.to_string(),
            _ => continue,
        };
        args.push(arg);
    }
    args.join(", ")
}

// ---- regexes ----

/// How every regex command matches (`z/`): one place builds DuckDB's options and the Rust regex.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct RegexOpts {
    /// None: each command's own default (search and select ignore case, the others match it).
    pub ignore_case: Option<bool>,
    /// `.` matches a line break too (DuckDB option `s`).
    pub dot_all: bool,
    /// `^` and `$` match at each line, not only at the ends of the text (`(?m)`).
    pub lines: bool,
    /// The text is searched as it is, no regex (DuckDB option `l`).
    pub literal: bool,
}

impl RegexOpts {
    pub(super) fn fields(&self) -> Fields {
        let case = match self.ignore_case {
            None => "auto",
            Some(true) => "ignore",
            Some(false) => "match",
        };
        let b = |v: bool| v.to_string();
        vec![field("case", case), field("dot matches line breaks", &b(self.dot_all)), field("^ $ match each line", &b(self.lines)), field("literal text", &b(self.literal))]
    }

    pub(super) fn from_fields(fields: &[(String, String)]) -> RegexOpts {
        let on = |n: &str| get(fields, n) == Some("true");
        let ignore_case = match get(fields, "case") {
            Some("ignore") => Some(true),
            Some("match") => Some(false),
            _ => None,
        };
        RegexOpts { ignore_case, dot_all: on("dot matches line breaks"), lines: on("^ $ match each line"), literal: on("literal text") }
    }

    fn ignores_case(&self, by_default: bool) -> bool {
        self.ignore_case.unwrap_or(by_default)
    }

    /// The pattern and the options argument of DuckDB's regexp functions, as SQL literals.
    /// `extra`: options of the function itself (`g` for every match of regexp_replace).
    pub(super) fn sql(&self, re: &str, ignore_case_by_default: bool, extra: &str) -> (String, String) {
        let pattern = if self.lines && !self.literal { format!("(?m){re}") } else { re.to_string() };
        let mut o = String::from(extra);
        o.push(if self.ignores_case(ignore_case_by_default) { 'i' } else { 'c' });
        if self.dot_all {
            o.push('s');
        }
        if self.literal {
            o.push('l');
        }
        (lit(&pattern), lit(&o))
    }

    /// The same matching for Rust's regex crate (column names).
    pub(super) fn rust(&self, re: &str, ignore_case_by_default: bool) -> Result<regex::Regex, String> {
        let re = if self.literal { regex::escape(re) } else { re.to_string() };
        regex::RegexBuilder::new(&re).case_insensitive(self.ignores_case(ignore_case_by_default)).dot_matches_new_line(self.dot_all).multi_line(self.lines).build().map_err(|e| e.to_string())
    }

    /// The settings that differ from the defaults, for the prompt label: ` (i s)`.
    pub(super) fn tag(&self) -> String {
        let mut t = vec![];
        match self.ignore_case {
            Some(true) => t.push("i"),
            Some(false) => t.push("c"),
            None => {}
        }
        for (on, f) in [(self.dot_all, "s"), (self.lines, "m"), (self.literal, "literal")] {
            if on {
                t.push(f);
            }
        }
        if t.is_empty() { String::new() } else { format!(" ({})", t.join(" ")) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regex_settings_make_duckdb_options() {
        let d = RegexOpts::default();
        assert_eq!(d.sql("a.b", true, ""), ("'a.b'".into(), "'i'".into()));
        assert_eq!(d.sql("a.b", false, "g"), ("'a.b'".into(), "'gc'".into()));
        let all = RegexOpts { ignore_case: Some(false), dot_all: true, lines: true, literal: false };
        assert_eq!(all.sql("^b", true, ""), ("'(?m)^b'".into(), "'cs'".into()));
        assert_eq!(all.tag(), " (c s m)");
        assert_eq!(RegexOpts::from_fields(&all.fields()), all);
        // literal text: no (?m), and the Rust regex escapes it
        let lit_ = RegexOpts { literal: true, lines: true, ..Default::default() };
        assert_eq!(lit_.sql("a.b", false, "").0, "'a.b'");
        assert!(lit_.rust("a.b", false).unwrap().is_match("xa.b") && !lit_.rust("a.b", false).unwrap().is_match("axb"));
    }

    #[test]
    fn save_settings_follow_the_extension() {
        let mut f = vec![field("path", "out.csv")];
        save_fields(&mut f);
        assert_eq!(get(&f, "delimiter"), Some(","));
        f[0].1 = "out.tsv".into();
        save_fields(&mut f);
        assert_eq!(get(&f, "delimiter"), Some("\\t"));
        f[1].1 = ";".into();
        f[0].1 = "out.csv".into();
        save_fields(&mut f);
        assert_eq!(get(&f, "delimiter"), Some(";"), "a delimiter set by hand stays");
        f[0].1 = "out.parquet".into();
        save_fields(&mut f);
        assert_eq!(f.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["path", "other COPY options"]);
    }
}
