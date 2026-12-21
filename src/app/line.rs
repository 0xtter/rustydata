//! The prompt's line editor, with the usual shell (emacs-style) keys, and the fuzzy matching of
//! Ctrl-R history search. No terminal here: keys in, text out.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// What a key did to the line.
#[derive(Debug, PartialEq)]
pub enum Edit {
    /// Text or cursor changed (or nothing happened).
    Changed,
    /// Not a line editing key: for the prompt to handle (Enter, Esc, Up, Ctrl-R...).
    Other,
}

#[derive(Default)]
pub struct Line {
    pub text: Vec<char>,
    /// Cursor, in chars.
    pub pos: usize,
    /// Last text cut by a kill command (Ctrl-W, Ctrl-U, Ctrl-K, Alt-D...), pasted back by Ctrl-Y.
    killed: String,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Line {
    pub fn new(s: &str) -> Line {
        let text: Vec<char> = s.chars().collect();
        Line { pos: text.len(), text, killed: String::new() }
    }

    pub fn string(&self) -> String {
        self.text.iter().collect()
    }

    pub fn set(&mut self, s: &str) {
        self.text = s.chars().collect();
        self.pos = self.text.len();
    }

    /// Cursor as a byte offset in `string()`.
    pub fn byte_pos(&self) -> usize {
        self.text[..self.pos].iter().map(|c| c.len_utf8()).sum()
    }

    pub fn insert(&mut self, s: &str) {
        for c in s.chars().filter(|c| !c.is_control()) {
            self.text.insert(self.pos, c);
            self.pos += 1;
        }
    }

    /// Start of the word before the cursor (`word`: letters, digits, `_`; else non-blanks).
    fn word_back(&self, word: fn(char) -> bool) -> usize {
        let mut i = self.pos;
        while i > 0 && !word(self.text[i - 1]) {
            i -= 1;
        }
        while i > 0 && word(self.text[i - 1]) {
            i -= 1;
        }
        i
    }

    fn word_forward(&self) -> usize {
        let mut i = self.pos;
        while i < self.text.len() && !is_word(self.text[i]) {
            i += 1;
        }
        while i < self.text.len() && is_word(self.text[i]) {
            i += 1;
        }
        i
    }

    /// Cuts `from..to` into the kill buffer.
    fn kill(&mut self, from: usize, to: usize) {
        if from < to {
            self.killed = self.text.drain(from..to).collect();
            self.pos = from;
        }
    }

    pub fn key(&mut self, k: &KeyEvent) -> Edit {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        let len = self.text.len();
        match k.code {
            // moving
            KeyCode::Home => self.pos = 0,
            KeyCode::Char('a') if ctrl => self.pos = 0,
            KeyCode::End => self.pos = len,
            KeyCode::Char('e') if ctrl => self.pos = len,
            KeyCode::Left if ctrl || alt => self.pos = self.word_back(is_word),
            KeyCode::Char('b') if alt => self.pos = self.word_back(is_word),
            KeyCode::Right if ctrl || alt => self.pos = self.word_forward(),
            KeyCode::Char('f') if alt => self.pos = self.word_forward(),
            KeyCode::Left => self.pos = self.pos.saturating_sub(1),
            KeyCode::Char('b') if ctrl => self.pos = self.pos.saturating_sub(1),
            KeyCode::Right => self.pos = (self.pos + 1).min(len),
            KeyCode::Char('f') if ctrl => self.pos = (self.pos + 1).min(len),
            // deleting
            KeyCode::Backspace if ctrl || alt => self.kill(self.word_back(is_word), self.pos),
            KeyCode::Char('w') if ctrl => self.kill(self.word_back(|c| !c.is_whitespace()), self.pos),
            KeyCode::Char('d') if alt => self.kill(self.pos, self.word_forward()),
            KeyCode::Char('u') if ctrl => self.kill(0, self.pos),
            KeyCode::Char('k') if ctrl => self.kill(self.pos, len),
            KeyCode::Backspace | KeyCode::Char('h') if (k.code == KeyCode::Backspace || ctrl) && self.pos > 0 => {
                self.pos -= 1;
                self.text.remove(self.pos);
            }
            KeyCode::Delete | KeyCode::Char('d') if (k.code == KeyCode::Delete || ctrl) && self.pos < len => {
                self.text.remove(self.pos);
            }
            KeyCode::Backspace | KeyCode::Delete => {}
            KeyCode::Char('h' | 'd') if ctrl => {}
            // pasting back, swapping
            KeyCode::Char('y') if ctrl => {
                let k = self.killed.clone();
                self.insert(&k);
            }
            KeyCode::Char('t') if ctrl && len >= 2 && self.pos > 0 => {
                // the two chars before the cursor (at the end of the line) or around it
                let i = if self.pos == len { self.pos - 1 } else { self.pos };
                self.text.swap(i - 1, i);
                self.pos = (i + 1).min(len);
            }
            KeyCode::Char(c) if !ctrl && !alt => {
                self.text.insert(self.pos, c);
                self.pos += 1;
            }
            _ => return Edit::Other,
        }
        Edit::Changed
    }
}

/// fzf-like match of `query` in `entry`: its chars in order, case-insensitive. The score is lower
/// for better matches: fewer gaps between the matched chars, then an earlier first match.
pub fn fuzzy_score(query: &str, entry: &str) -> Option<(usize, usize)> {
    let q: Vec<char> = query.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    if q.is_empty() {
        return Some((0, 0));
    }
    let e: Vec<char> = entry.to_lowercase().chars().collect();
    // best over every start position of the first char: greedy from there
    let mut best: Option<(usize, usize)> = None;
    for start in (0..e.len()).filter(|&i| e[i] == q[0]) {
        let (mut qi, mut gaps, mut last) = (1, 0, start);
        for (i, &c) in e.iter().enumerate().skip(start + 1) {
            if qi == q.len() {
                break;
            }
            if c == q[qi] {
                gaps += i - last - 1;
                last = i;
                qi += 1;
            }
        }
        if qi == q.len() && best.is_none_or(|b| (gaps, start) < b) {
            best = Some((gaps, start));
        }
    }
    best
}

/// History entries (oldest first) matching `query`, best first; ties go to the most recent.
pub fn search(past: &[String], query: &str) -> Vec<String> {
    ranked(past, query, true).into_iter().map(|i| past[i].clone()).collect()
}

/// Indexes of the `items` matching `query`, best first; ties go to the latest item when
/// `latest_first`, else to the first one.
pub fn ranked(items: &[String], query: &str, latest_first: bool) -> Vec<usize> {
    let mut hits: Vec<(usize, usize, usize, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, e)| fuzzy_score(query, e).map(|(g, s)| (g, s, if latest_first { usize::MAX - i } else { i }, i)))
        .collect();
    hits.sort();
    hits.into_iter().map(|h| h.3).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(line: &mut Line, keys: &[(KeyCode, KeyModifiers)]) {
        for &(code, m) in keys {
            line.key(&KeyEvent::new(code, m));
        }
    }
    const N: KeyModifiers = KeyModifiers::NONE;
    const C: KeyModifiers = KeyModifiers::CONTROL;
    const A: KeyModifiers = KeyModifiers::ALT;

    #[test]
    fn shell_keys() {
        let mut l = Line::new("SELECT name FROM people");
        press(&mut l, &[(KeyCode::Char('a'), C)]);
        assert_eq!(l.pos, 0);
        press(&mut l, &[(KeyCode::Char('f'), A), (KeyCode::Char('f'), A)]);
        assert_eq!(l.pos, 11, "after `name`");
        press(&mut l, &[(KeyCode::Char('w'), C)]);
        assert_eq!(l.string(), "SELECT  FROM people");
        press(&mut l, &[(KeyCode::Char('y'), C)]);
        assert_eq!(l.string(), "SELECT name FROM people", "Ctrl-Y pastes the cut word back");
        press(&mut l, &[(KeyCode::Char('k'), C)]);
        assert_eq!(l.string(), "SELECT name");
        press(&mut l, &[(KeyCode::Char('e'), C), (KeyCode::Backspace, A)]);
        assert_eq!(l.string(), "SELECT ");
        press(&mut l, &[(KeyCode::Char('u'), C)]);
        assert_eq!((l.string().as_str(), l.pos), ("", 0));
        // word moves with Ctrl+arrows, Alt-B; Alt-D deletes the next word
        let mut l = Line::new("a.b(c_d, e)");
        press(&mut l, &[(KeyCode::Left, C)]);
        assert_eq!(l.pos, 9, "start of `e`");
        press(&mut l, &[(KeyCode::Char('b'), A), (KeyCode::Char('b'), A)]);
        assert_eq!(l.pos, 2, "start of `b`");
        press(&mut l, &[(KeyCode::Char('d'), A)]);
        assert_eq!(l.string(), "a.(c_d, e)");
        press(&mut l, &[(KeyCode::Right, C)]);
        assert_eq!(l.pos, 6, "end of `c_d`");
        // Ctrl-W stops at blanks only, Alt-Backspace at punctuation too
        let mut l = Line::new("x = f(a.b)");
        press(&mut l, &[(KeyCode::Char('w'), C)]);
        assert_eq!(l.string(), "x = ");
        let mut l = Line::new("x = f(a.b)");
        press(&mut l, &[(KeyCode::Backspace, A)]);
        assert_eq!(l.string(), "x = f(a.", "like bash: skips the `)`, then the word");
        // char moves and deletes, transpose, typing in the middle
        let mut l = Line::new("abc");
        press(&mut l, &[(KeyCode::Char('b'), C), (KeyCode::Char('h'), C)]);
        assert_eq!((l.string().as_str(), l.pos), ("ac", 1));
        press(&mut l, &[(KeyCode::Char('d'), C)]);
        assert_eq!(l.string(), "a");
        let mut l = Line::new("ab");
        press(&mut l, &[(KeyCode::Char('t'), C)]);
        assert_eq!(l.string(), "ba");
        press(&mut l, &[(KeyCode::Home, N), (KeyCode::Char('é'), N)]);
        assert_eq!((l.string().as_str(), l.byte_pos()), ("éba", 2));
        // keys the prompt handles itself
        assert_eq!(l.key(&KeyEvent::new(KeyCode::Enter, N)), Edit::Other);
        assert_eq!(l.key(&KeyEvent::new(KeyCode::Char('r'), C)), Edit::Other);
        assert_eq!(l.key(&KeyEvent::new(KeyCode::Up, N)), Edit::Other);
    }

    #[test]
    fn fuzzy_search() {
        assert!(fuzzy_score("slct", "SELECT 1").is_some());
        assert!(fuzzy_score("tcls", "SELECT 1").is_none(), "order matters");
        let past: Vec<String> = ["SELECT * FROM people", "select name from t", "SET threads = 4", "selected"].map(String::from).to_vec();
        // fewer gaps first: "sel" is contiguous in three entries; the most recent of them wins
        assert_eq!(search(&past, "sel"), ["selected", "select name from t", "SELECT * FROM people"]);
        assert_eq!(search(&past, "set"), ["SET threads = 4", "selected", "select name from t", "SELECT * FROM people"]);
        assert_eq!(search(&past, "ppl")[0], "SELECT * FROM people");
        assert_eq!(search(&past, "").len(), 4, "empty query: everything, newest first");
        assert_eq!(search(&past, "")[0], "selected");
    }
}

/// The window above the prompt: history entries (or search matches), first one at the bottom.
pub struct Popup {
    pub title: String,
    pub items: Vec<String>,
    pub sel: usize,
}
