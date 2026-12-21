//! Prompt history (SQL queries, new column expressions, searches, paths...), one list per prompt,
//! kept in a file between runs: one `label<TAB>text` line per entry, tabs, newlines and
//! backslashes escaped.

use super::*;

/// Entries kept per prompt.
const KEEP: usize = 200;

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
            for line in text.lines() {
                if let Some((label, entry)) = line.split_once('\t') {
                    self.add_history(&unescape(label), unescape(entry));
                }
            }
            // The file is only appended to while running; rewrite it without the dropped entries.
            let kept: usize = self.history.values().map(Vec::len).sum();
            if text.lines().count() > kept + 100 {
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
    fn escaping_round_trips() {
        for s in ["plain", "tab\there", "two\nlines", "back\\slash\\n not a newline", "trailing\\"] {
            assert_eq!(super::unescape(&super::escape(s)), s);
        }
    }
}
