//! Prompt history (SQL queries, new column expressions, searches, paths...), one list per prompt,
//! kept in a file between runs: one `label<TAB>text` line per entry, tabs, newlines and
//! backslashes escaped.

use super::*;

/// Entries kept per prompt.
const KEEP: usize = 200;

/// The kinds of prompt, each with its own history (see `history_key`).
const KINDS: &[&str] = &["sql", "expression", "condition", "regex", "path", "reader options", "format", "aggregator", "join type", "name", "number", "value", "other"];

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n")
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some(o) => out.push(o),
            None => out.push('\\'),
        }
    }
    out
}

impl<B: Backend> App<B> {
    /// Uses `path` for the history, loading what it already holds (a missing file is fine).
    pub fn load_history(&mut self, path: std::path::PathBuf) {
        if let Ok(text) = std::fs::read_to_string(&path) {
            let mut migrated = false;
            for line in text.lines() {
                if let Some((label, entry)) = line.split_once('\t') {
                    // files from before the kinds hold full prompt labels: file them under their kind
                    let label = unescape(label);
                    let key = if KINDS.contains(&label.as_str()) {
                        label.clone()
                    } else {
                        migrated = true;
                        match history_key(&label) {
                            Some(k) if k != "other" => k.to_string(),
                            _ => continue,
                        }
                    };
                    self.add_history(&key, unescape(entry));
                }
            }
            // The file is only appended to while running; rewrite it without the dropped entries.
            let kept: usize = self.history.values().map(Vec::len).sum();
            if migrated || text.lines().count() > kept + 100 {
                let lines: String =
                    self.history.iter().flat_map(|(l, es)| es.iter().map(move |e| format!("{}\t{}\n", escape(l), escape(e)))).collect();
                let _ = std::fs::write(&path, lines);
            }
        }
        self.history_path = Some(path);
    }

    /// Earlier entries of the prompt `label`, oldest first.
    pub(super) fn past(&self, label: &str) -> Vec<String> {
        self.history.get(label).cloned().unwrap_or_default()
    }

    fn add_history(&mut self, label: &str, entry: String) {
        let list = self.history.entry(label.to_string()).or_default();
        list.retain(|e| *e != entry);
        list.push(entry);
        if list.len() > KEEP {
            list.drain(..list.len() - KEEP);
        }
    }

    /// Records an accepted prompt entry, and appends it to the history file.
    pub(super) fn remember(&mut self, label: &str, entry: &str) {
        if entry.trim().is_empty() {
            return;
        }
        self.add_history(label, entry.to_string());
        if let Some(path) = &self.history_path {
            use std::io::Write;
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            // Losing a history line is harmless: errors are ignored.
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                let _ = writeln!(f, "{}\t{}", escape(label), escape(entry));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_prompt_has_a_kind() {
        use super::history_key;
        for (label, kind) in [
            ("SQL: ", Some("sql")),
            ("new column = (SQL expression) ", Some("expression")),
            ("unselect where (SQL): ", Some("condition")),
            ("search regex: ", Some("regex")),
            ("column name regex: ", Some("regex")),
            ("save to: ", Some("path")),
            ("reader options (e.g. sample_size=-1, all_varchar=true): ", Some("reader options")),
            ("go to row: ", Some("number")),
            ("out.csv exists, overwrite? (y/n) ", None),
        ] {
            assert_eq!(history_key(label), kind, "{label}");
        }
    }

    #[test]
    fn escaping_round_trips() {
        for s in ["plain", "tab\there", "two\nlines", "back\\slash\\n not a newline", "trailing\\"] {
            assert_eq!(super::unescape(&super::escape(s)), s);
        }
    }
}

/// The history a prompt uses, from its label: one per kind of prompt, so that prompts whose label
/// changes (a column or file name in it) share theirs. None: no history (yes/no questions).
pub(super) fn history_key(label: &str) -> Option<&'static str> {
    let l = label.to_lowercase();
    let starts = |p: &str| l.starts_with(p);
    Some(if l.ends_with("(y/n) ") {
        return None;
    } else if starts("sql: ") {
        "sql"
    } else if starts("new column =") {
        "expression"
    } else if starts("select where") || starts("unselect where") {
        "condition"
    } else if l.contains("regex") {
        "regex"
    } else if starts("open: ") || starts("save to: ") || starts("save graph to: ") {
        "path"
    } else if starts("reader options") {
        "reader options"
    } else if starts("format") {
        "format"
    } else if starts("aggregat") {
        "aggregator"
    } else if starts("join type") {
        "join type"
    } else if starts("rename column") {
        "name"
    } else if starts("go to ") || starts("width") || starts("add rows") {
        "number"
    } else {
        "other"
    })
}
