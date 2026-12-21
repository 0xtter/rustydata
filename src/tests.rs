//! End-to-end tests: scripted keystrokes against a headless terminal.

use crate::app::{App, Ev, COMMANDS};
use crate::engine::{self, Db};
use crate::loader::Options;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;

struct T {
    app: App<TestBackend>,
    input: Rc<RefCell<VecDeque<Event>>>,
    dir: PathBuf,
}

fn tmpdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rustydata-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

const CSV: &str = "name,city,amount,price\n\
alice,Paris,10,$1,200.50\n\
bob,Lyon,3,$5.00\n\
carol,Paris,7,$12.25\n\
dave,,7,$3.00\n\
eve,Lyon,1,$0.75\n";

impl T {
    fn new(name: &str) -> T {
        let input: Rc<RefCell<VecDeque<Event>>> = Rc::default();
        let i = input.clone();
        let events = Box::new(move |_| i.borrow_mut().pop_front().map(Ev::Event).unwrap_or(Ev::End));
        let term = Terminal::new(TestBackend::new(100, 20)).unwrap();
        let app = App::new(Db::open(None).unwrap(), term, events, Options::default());
        T { app, input, dir: tmpdir(name) }
    }

    fn file(&self, name: &str, content: &str) -> String {
        let p = self.dir.join(name);
        std::fs::write(&p, content).unwrap();
        p.to_string_lossy().into_owned()
    }

    fn with_csv(name: &str) -> T {
        let mut t = T::new(name);
        // Quotes so that "$1,200.50" stays one field.
        let csv = CSV.replace("$1,200.50", "\"$1,200.50\"");
        let p = t.file("people.csv", &csv);
        t.app.open(&p).unwrap();
        t
    }

    /// Feeds tokens: `Enter`, `Esc`, `^X`, `Up`... are keys, anything else is typed.
    fn keys(&mut self, tokens: &[&str]) {
        for tok in tokens {
            let named = match *tok {
                "Enter" => Some(KeyCode::Enter),
                "Esc" => Some(KeyCode::Esc),
                "Up" => Some(KeyCode::Up),
                "Down" => Some(KeyCode::Down),
                "Left" => Some(KeyCode::Left),
                "Right" => Some(KeyCode::Right),
                "Bksp" => Some(KeyCode::Backspace),
                "F10" => Some(KeyCode::F(10)),
                _ => None,
            };
            let shifted = match *tok {
                "S-Left" => Some(KeyCode::Left),
                "S-Right" => Some(KeyCode::Right),
                _ => None,
            };
            let mut q = self.input.borrow_mut();
            if let Some(code) = named {
                q.push_back(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
            } else if let Some(code) = shifted {
                q.push_back(Event::Key(KeyEvent::new(code, KeyModifiers::SHIFT)));
            } else if let Some(c) = tok.strip_prefix("M-") {
                q.push_back(Event::Key(KeyEvent::new(KeyCode::Char(c.chars().next().unwrap()), KeyModifiers::ALT)));
            } else if tok.len() == 2 && tok.starts_with('^') {
                let c = tok.chars().nth(1).unwrap().to_ascii_lowercase();
                q.push_back(Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)));
            } else {
                for c in tok.chars() {
                    q.push_back(Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)));
                }
            }
        }
        drop(self.input.borrow_mut());
        self.app.run();
        self.app.draw();
    }

    fn sheet(&self) -> &crate::app::Sheet {
        self.app.sheets.last().unwrap()
    }

    /// Display values of a column of the top sheet, in row order.
    fn col(&self, name: &str) -> Vec<Option<String>> {
        let s = self.sheet();
        let c = s.cols.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("no column {name}"));
        let sql = format!("SELECT {} FROM {}{}", c.display(), s.table.q(), s.table.order());
        let mut st = self.app.db.conn.prepare(&sql).unwrap();
        st.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
    }

    fn strs(&self, name: &str) -> Vec<String> {
        self.col(name).into_iter().map(|v| v.unwrap_or_else(|| "NULL".into())).collect()
    }

    fn names(&self) -> Vec<String> {
        let s = self.sheet();
        s.vis().iter().map(|&i| s.cols[i].name.clone()).collect()
    }

    fn screen(&self) -> String {
        let buf = self.app.term.backend().buffer();
        (0..buf.area.height).map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect::<String>() + "\n").collect()
    }

    /// Moves the cursor to the column named `name`.
    fn goto(&mut self, name: &str) {
        let s = self.app.sheets.last_mut().unwrap();
        s.cur_col = s.vis().iter().position(|&i| s.cols[i].name == name).unwrap();
    }

}

impl Drop for T {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn v(xs: &[&str]) -> Vec<String> {
    xs.iter().map(|s| s.to_string()).collect()
}

#[test]
fn loads_and_draws() {
    let mut t = T::with_csv("draw");
    t.keys(&[]);
    let s = t.screen();
    assert!(s.contains("name"), "{s}");
    assert!(s.contains("alice"), "{s}");
    assert!(s.contains(" people "), "{s}");
    assert!(s.lines().next().unwrap().contains("File"), "menu bar on top: {s}");
    assert!(s.contains("1/5 rows"), "{s}");
    assert_eq!(t.sheet().nrows, 5);
    // amount is detected as an integer column: right aligned, '#' marker.
    assert!(s.contains("amount#"), "{s}");
    // empty csv field is NULL
    assert_eq!(t.col("city")[3], None);
    assert!(s.contains('∅'));
}

#[test]
fn navigation() {
    let mut t = T::with_csv("nav");
    t.keys(&["j", "j", "l"]);
    assert_eq!((t.sheet().cur_row, t.sheet().cur_col), (2, 1));
    t.keys(&["gj", "gl"]);
    assert_eq!((t.sheet().cur_row, t.sheet().cur_col), (4, 3));
    t.keys(&["j", "l"]);
    assert_eq!((t.sheet().cur_row, t.sheet().cur_col), (4, 3), "clamped");
    t.keys(&["gk", "gh"]);
    assert_eq!((t.sheet().cur_row, t.sheet().cur_col), (0, 0));
    t.keys(&["zr", "3", "Enter"]);
    assert_eq!(t.sheet().cur_row, 3);
    t.keys(&["c", "PRI", "Enter"]);
    assert_eq!(t.names()[t.sheet().cur_col], "price");
    t.keys(&["zc", "1", "Enter"]);
    assert_eq!(t.sheet().cur_col, 1);
}

#[test]
fn sort_and_undo() {
    let mut t = T::with_csv("sort");
    t.goto("amount");
    t.keys(&["]"]);
    assert_eq!(t.strs("amount"), v(&["10", "7", "7", "3", "1"]));
    // stable: carol before dave as in the file
    assert_eq!(t.strs("name"), v(&["alice", "carol", "dave", "bob", "eve"]));
    t.goto("city");
    t.keys(&["["]);
    // NULLs last
    assert_eq!(t.strs("city"), v(&["Lyon", "Lyon", "Paris", "Paris", "NULL"]));
    t.keys(&["U"]);
    assert_eq!(t.strs("name"), v(&["alice", "carol", "dave", "bob", "eve"]));
    t.keys(&["U"]);
    assert_eq!(t.strs("name"), v(&["alice", "bob", "carol", "dave", "eve"]));
    // two-level sort: city asc then amount desc
    t.goto("city");
    t.keys(&["["]);
    t.goto("amount");
    t.keys(&["z]"]);
    assert_eq!(t.strs("name"), v(&["bob", "eve", "alice", "carol", "dave"]));
}

#[test]
fn selection() {
    let mut t = T::with_csv("sel");
    t.goto("city");
    t.keys(&["|", "paris", "Enter"]);
    assert_eq!(t.sheet().nsel, 2);
    t.keys(&["\\", "^pa", "Enter"]);
    // regex "^pa" unselects both Paris rows
    assert_eq!(t.sheet().nsel, 0);
    t.keys(&["s", "s"]);
    assert_eq!((t.sheet().nsel, t.sheet().cur_row), (2, 2));
    t.keys(&["u"]);
    assert_eq!(t.sheet().nsel, 2);
    t.keys(&["gt"]);
    assert_eq!(t.sheet().nsel, 3);
    t.keys(&["gu", "gs"]);
    assert_eq!(t.sheet().nsel, 5);
    t.keys(&["gu", "z|", "amount > 5", "Enter"]);
    assert_eq!(t.sheet().nsel, 3);
    t.keys(&["\""]);
    assert_eq!(t.sheet().name, "people_selected");
    assert_eq!(t.strs("name"), v(&["alice", "carol", "dave"]));
    assert_eq!(t.sheet().nsel, 0, "new sheet starts unselected");
    t.keys(&["q"]);
    // select-equal on amount=7 (row 2)
    t.keys(&["gu", "gk", "j", "j"]);
    t.goto("amount");
    t.keys(&[","]);
    assert_eq!(t.sheet().nsel, 2);
    // next/prev selected
    t.keys(&["gk", "}"]);
    assert_eq!(t.sheet().cur_row, 2);
    t.keys(&["}"]);
    assert_eq!(t.sheet().cur_row, 3);
    t.keys(&["}"]);
    assert_eq!(t.sheet().cur_row, 2, "wraps");
    t.keys(&["{"]);
    assert_eq!(t.sheet().cur_row, 3, "backwards wraps");
}

#[test]
fn search_and_value_jumps() {
    let mut t = T::with_csv("search");
    t.goto("city");
    t.keys(&["/", "lyon", "Enter"]);
    assert_eq!(t.sheet().cur_row, 1);
    t.keys(&["n"]);
    assert_eq!(t.sheet().cur_row, 4);
    t.keys(&["n"]);
    assert_eq!(t.sheet().cur_row, 1, "wraps around");
    t.keys(&["N"]);
    assert_eq!(t.sheet().cur_row, 4);
    t.keys(&["g/", "carol", "Enter"]);
    assert_eq!(t.sheet().cur_row, 2);
    t.keys(&["/", "nomatch", "Enter"]);
    assert_eq!(t.app.status, "no match");
    t.goto("amount");
    t.keys(&["gk", ">", ">"]);
    // 10, 3, 7, 7, 1: next different from 3 is 7 at row 2
    assert_eq!(t.sheet().cur_row, 2);
    t.keys(&[">"]);
    assert_eq!(t.sheet().cur_row, 4, "skips the second 7");
    t.keys(&["<"]);
    assert_eq!(t.sheet().cur_row, 3);
}

#[test]
fn frequency_and_dive() {
    let mut t = T::with_csv("freq");
    t.goto("city");
    t.keys(&["F"]);
    let s = t.sheet();
    assert_eq!(s.name, "people_city_freq");
    assert_eq!(t.names(), v(&["city", "count", "percent", "histogram"]));
    assert_eq!(t.strs("city"), v(&["Lyon", "Paris", "NULL"]));
    assert_eq!(t.strs("count"), v(&["2", "2", "1"]));
    assert_eq!(t.strs("percent"), v(&["40.0", "40.0", "20.0"]));
    assert_eq!(t.col("histogram")[0].as_deref().unwrap().chars().count(), 50);
    t.keys(&["j", "j", "Enter"]);
    assert_eq!(t.strs("name"), v(&["dave"]), "dive into the NULL bin: {} {:?} {}", t.sheet().name, t.names(), t.app.status);
    t.keys(&["q", "gk", "s", "s", "g", "Enter"]);
    assert_eq!(t.strs("name"), v(&["alice", "bob", "carol", "eve"]));
    t.keys(&["q", "q"]);
    // aggregators show in the frequency table; gF on keys
    t.goto("amount");
    t.keys(&["+", "sum", "Enter"]);
    t.goto("city");
    t.keys(&["!", "gF"]);
    assert_eq!(t.strs("sum_amount"), v(&["4", "17", "7"]));
}

#[test]
fn edit_delete_paste() {
    let mut t = T::with_csv("edit");
    t.goto("amount");
    t.keys(&["e", "^u", "42", "Enter"]);
    assert_eq!(t.strs("amount")[0], "42");
    t.keys(&["e", "^u", "oops", "Enter"]);
    assert!(t.app.status.contains("Conversion"), "{}", t.app.status);
    t.keys(&["U"]);
    assert_eq!(t.strs("amount")[0], "10");
    t.keys(&["e", "^u", "Enter"]);
    assert_eq!(t.col("amount")[0], None, "empty number is NULL");
    t.keys(&["U"]);
    // delete bob, paste after carol
    t.keys(&["j", "d"]);
    assert_eq!(t.strs("name"), v(&["alice", "carol", "dave", "eve"]));
    assert_eq!(t.app.status, "deleted 1 rows");
    t.keys(&["p"]);
    assert_eq!(t.strs("name"), v(&["alice", "carol", "bob", "dave", "eve"]), "{}", t.app.status);
    assert_eq!(t.sheet().cur_row, 2);
    t.keys(&["gk", "P"]);
    assert_eq!(t.strs("name"), v(&["bob", "alice", "carol", "bob", "dave", "eve"]));
    t.keys(&["a"]);
    assert_eq!(t.col("name")[1], None);
    assert_eq!(t.sheet().nrows, 7);
    t.keys(&["ga", "2", "Enter"]);
    assert_eq!(t.sheet().nrows, 9);
    // set selected rows' city
    t.keys(&["gu"]);
    t.goto("name");
    t.keys(&["|", "^bob$", "Enter"]);
    t.goto("city");
    t.keys(&["ge", "Nice", "Enter"]);
    assert_eq!(t.strs("city").iter().filter(|c| *c == "Nice").count(), 2);
    t.keys(&["gd"]);
    assert_eq!(t.sheet().nrows, 7);
    assert!(!t.strs("name").contains(&"bob".to_string()));
    // rowids stay 0..n-1 after all of this
    let s = t.sheet();
    let (n, max): (i64, i64) =
        t.app.db.conn.query_row(&format!("SELECT count(*), max(rowid) FROM {}", s.table.q()), [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((n, max), (7, 6));
}

#[test]
fn columns_types_and_expressions() {
    let mut t = T::with_csv("cols");
    t.goto("price");
    t.keys(&["$"]);
    assert_eq!(t.strs("price"), v(&["1200.5", "5.0", "12.25", "3.0", "0.75"]));
    t.keys(&["]"]);
    assert_eq!(t.strs("name")[0], "alice", "sorts numerically after $");
    t.keys(&["z~"]);
    assert_eq!(t.strs("price")[0], "$1,200.50");
    t.goto("amount");
    t.keys(&["=", "amount * 2", "Enter"]);
    assert_eq!(t.names(), v(&["name", "city", "amount", "amount * 2", "price"]));
    assert_eq!(t.strs("amount * 2")[0], "20");
    t.keys(&["=", "nosuchcol + 1", "Enter"]);
    assert!(t.app.status.contains("nosuchcol"), "{}", t.app.status);
    // the cursor is on the new column
    t.keys(&["^", "^u", "double", "Enter"]);
    assert_eq!(t.names()[3], "double");
    t.keys(&["-"]);
    assert_eq!(t.names(), v(&["name", "city", "amount", "price"]));
    t.keys(&["gv"]);
    assert_eq!(t.names().len(), 5);
    t.goto("price");
    t.keys(&["!"]);
    assert_eq!(t.names(), v(&["price", "name", "city", "amount", "double"]));
    assert_eq!(t.sheet().cur_col, 0, "cursor follows the column");
    t.keys(&["l", "L"]);
    assert_eq!(t.names(), v(&["price", "city", "name", "amount", "double"]));
    assert_eq!(t.sheet().cur_col, 2);
    t.keys(&["H"]);
    assert_eq!(t.names()[1], "name");
    t.keys(&["H"]);
    assert!(t.app.status.contains("key columns"), "{}", t.app.status);
    t.goto("name");
    t.keys(&["#"]);
    assert_eq!(t.col("name")[0], None, "TRY_CAST of text to int is NULL");
    t.keys(&["~", "z+", "count", "Enter"]);
    assert_eq!(t.app.status, "count of name = 5");
    t.goto("double");
    t.keys(&["z+", "sum", "Enter"]);
    assert_eq!(t.app.status, "sum of double = 56");
    t.keys(&["z_", "3", "Enter"]);
    let s = t.sheet();
    assert_eq!(s.cols.iter().find(|c| c.name == "double").unwrap().width, 3);
}

#[test]
fn json_nested_expand() {
    let mut t = T::new("json");
    let p = t.file("x.jsonl", "{\"id\":1,\"user\":{\"name\":\"a\",\"age\":3},\"tags\":[\"x\",\"y\"]}\n{\"id\":2,\"user\":{\"name\":\"b\",\"age\":null},\"tags\":[\"z\"]}\n");
    t.app.open(&p).unwrap();
    assert_eq!(t.names(), v(&["id", "user", "tags"]));
    t.goto("user");
    t.keys(&["("]);
    assert_eq!(t.names(), v(&["id", "user.name", "user.age", "tags"]));
    assert_eq!(t.strs("user.age"), v(&["3", "NULL"]));
    t.goto("tags");
    t.keys(&["("]);
    assert_eq!(t.strs("tags[2]"), v(&["y", "NULL"]));
    t.goto("id");
    t.keys(&["("]);
    assert!(t.app.status.contains("only struct"));
    t.keys(&["U", "U"]);
    assert_eq!(t.names(), v(&["id", "user", "tags"]));
    // a JSON array file
    let p = t.file("arr.json", "[{\"a\":1},{\"a\":2}]");
    t.app.open(&p).unwrap();
    assert_eq!(t.strs("a"), v(&["1", "2"]));
}

#[test]
fn describe_columns_sheets_help_rowview() {
    let mut t = T::with_csv("meta");
    t.keys(&["I"]);
    assert_eq!(t.sheet().name, "people_describe");
    assert_eq!(t.strs("column_name"), v(&["name", "city", "amount", "price"]));
    let i = t.names().iter().position(|n| n == "null_percentage").unwrap();
    assert!(i > 0);
    t.keys(&["q", "l", "l", "C"]);
    assert_eq!(t.strs("name"), v(&["name", "city", "amount", "price"]));
    t.keys(&["j", "Enter"]);
    assert_eq!(t.sheet().name, "people");
    assert_eq!(t.sheet().cur_col, 1);
    t.keys(&["Enter"]);
    assert_eq!(t.strs("column"), v(&["name", "city", "amount", "price"]));
    assert_eq!(t.strs("value"), v(&["alice", "Paris", "10", "$1,200.50"]));
    t.keys(&["q", "^h"]);
    assert_eq!(t.sheet().nrows as usize, COMMANDS.len());
    t.keys(&["q", "S"]);
    assert_eq!(t.strs("name"), v(&["people"]));
    t.keys(&["Enter"]);
    assert_eq!(t.sheet().name, "people");
}

#[test]
fn pivot_and_melt() {
    let mut t = T::with_csv("pivot");
    t.goto("city");
    t.keys(&["!"]);
    t.goto("name");
    t.keys(&["W"]);
    assert_eq!(t.sheet().nrows, 3);
    assert_eq!(t.strs("city"), v(&["Lyon", "Paris", "NULL"]));
    assert_eq!(t.strs("alice"), v(&["0", "1", "0"]));
    t.keys(&["q"]);
    t.goto("amount");
    t.keys(&["+", "sum", "Enter"]);
    t.goto("name");
    t.keys(&["W"]);
    assert_eq!(t.strs("carol_sum_amount"), v(&["NULL", "7", "NULL"]));
    t.keys(&["q", "M"]);
    assert_eq!(t.names(), v(&["city", "Variable", "Value"]));
    assert_eq!(t.sheet().nrows, 15);
    assert_eq!(t.strs("Variable")[..3], v(&["name", "amount", "price"]));
    assert_eq!(t.strs("Value")[..3], v(&["alice", "10", "$1,200.50"]));
}

#[test]
fn join_sheets() {
    let mut t = T::with_csv("join");
    let p = t.file("cities.csv", "city,country\nParis,FR\nLyon,FR\nBerlin,DE\n");
    t.app.open(&p).unwrap();
    // key cities.city, bring people to the top with S, key people.city
    t.keys(&["!", "S", "Enter"]);
    assert_eq!(t.sheet().name, "people");
    t.goto("city");
    t.keys(&["!"]);
    t.keys(&["S", "gs", "&", "^u", "inner", "Enter"]);
    assert_eq!(t.sheet().name, "cities+people");
    assert_eq!(t.names(), v(&["city", "country", "name", "amount", "price"]));
    assert_eq!(t.strs("name"), v(&["alice", "carol", "bob", "eve"]));
    t.keys(&["q", "&", "^u", "full", "Enter"]);
    assert_eq!(t.sheet().nrows, 6);
    assert!(t.strs("city").contains(&"Berlin".into()));
    t.keys(&["q", "&", "^u", "outer", "Enter"]);
    assert_eq!(t.sheet().nrows, 5);
    t.keys(&["q", "&", "^u", "append", "Enter"]);
    assert_eq!(t.sheet().nrows, 8);
    assert_eq!(t.names(), v(&["city", "country", "name", "amount", "price"]));
}

#[test]
fn save_and_reload_formats() {
    let mut t = T::with_csv("save");
    t.goto("amount");
    t.keys(&["["]);
    t.goto("price");
    t.keys(&["-"]);
    let dir = t.dir.to_string_lossy().into_owned();
    for ext in ["csv", "tsv", "json", "jsonl", "parquet", "duckdb"] {
        let path = format!("{dir}/out.{ext}");
        t.keys(&["^s", "^u", &path, "Enter"]);
        assert_eq!(t.app.status, format!("saved {path}"));
        t.app.open(&path).unwrap();
        assert_eq!(t.names(), v(&["name", "city", "amount"]), "{ext}");
        assert_eq!(t.strs("name"), v(&["eve", "bob", "carol", "dave", "alice"]), "{ext}");
        assert_eq!(t.col("city")[3], None, "{ext}");
        t.keys(&["q"]);
    }
    // overwrite needs a yes
    let path = format!("{dir}/out.csv");
    t.keys(&["^s", "^u", &path, "Enter", "n", "Enter"]);
    assert_eq!(t.app.status, "not saved");
    t.keys(&["^s", "^u", "x.weird", "Enter"]);
    assert!(t.app.status.contains("cannot save"));
    // reload restores the file
    t.keys(&["^r"]);
    assert_eq!(t.strs("name"), v(&["alice", "bob", "carol", "dave", "eve"]));
    assert_eq!(t.names().len(), 4);
}

#[test]
fn duckdb_catalog() {
    let mut t = T::new("catalog");
    let path = t.dir.join("multi.duckdb");
    {
        let c = duckdb::Connection::open(&path).unwrap();
        c.execute_batch("CREATE TABLE a AS SELECT range AS x FROM range(3); CREATE TABLE b (y VARCHAR); CREATE VIEW v AS SELECT 1 AS one;").unwrap();
    }
    t.app.open(&path.to_string_lossy()).unwrap();
    assert_eq!(t.strs("name"), v(&["a", "b", "v"]));
    t.keys(&["Enter"]);
    assert_eq!(t.strs("x"), v(&["0", "1", "2"]));
    t.keys(&["q", "j", "j", "Enter"]);
    assert_eq!(t.strs("one"), v(&["1"]));
    // one-table database opens directly
    let single = t.dir.join("one.duckdb");
    {
        let c = duckdb::Connection::open(&single).unwrap();
        c.execute_batch("CREATE TABLE only_t AS SELECT 42 AS answer").unwrap();
    }
    t.app.open(&single.to_string_lossy()).unwrap();
    assert_eq!((t.sheet().name.as_str(), t.strs("answer")), ("only_t", v(&["42"])));
}

#[test]
fn every_command_is_dispatched() {
    for cmd in COMMANDS.iter().map(|c| &c.name) {
        let mut t = T::with_csv(&format!("cmd-{cmd}"));
        // Prompts see the end of input and cancel; no command may be unknown or panic.
        if let Err(e) = t.app.exec(cmd) {
            assert!(!e.starts_with("unknown command"), "{cmd}: {e}");
        }
        if let Some(_) = t.app.sheets.last() {
            t.app.draw();
        }
    }
}

#[test]
fn unknown_key_and_prefix() {
    let mut t = T::with_csv("keys");
    t.keys(&["gX"]);
    assert_eq!(t.app.status, "no command on gX");
    t.keys(&["g", "Esc", "j"]);
    assert_eq!(t.sheet().cur_row, 1, "Esc clears the prefix");
}

#[test]
fn quit_closes_sheets() {
    let mut t = T::with_csv("quit");
    t.keys(&["F", "q"]);
    assert_eq!(t.app.sheets.len(), 1);
    t.keys(&["gq"]);
    assert_eq!(t.app.sheets.len(), 1, "gq stops the app without closing sheets");
}

#[test]
fn large_table_rowids_follow_sort_order() {
    let db = Db::open(None).unwrap();
    let c = &db.conn;
    let n = 3_000_000;
    let nt = engine::create_table(c, "big", &format!("SELECT range AS i, hash(range) % 1000 AS h, false AS {} FROM range({n})", engine::q(engine::SEL))).unwrap();
    assert_eq!(nt.nrows, n);
    let sorted = engine::create_table(c, "big2", &format!("SELECT * FROM big ORDER BY h DESC, rowid")).unwrap();
    assert_eq!(sorted.nrows, n);
    let bad: i64 = c
        .query_row("SELECT count(*) FROM (SELECT h, i, lag(h) OVER (ORDER BY rowid) ph, lag(i) OVER (ORDER BY rowid) pi FROM big2) WHERE h > ph OR (h = ph AND i < pi)", [], |r| r.get(0))
        .unwrap();
    assert_eq!(bad, 0, "rowid order is the sort order, ties in original order");
    let (cnt, max): (i64, i64) = c.query_row("SELECT count(*), max(rowid) FROM big2", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((cnt as u64, max as u64), (n, n - 1));
    // Paging deep into the table is a rowid range scan.
    let col = crate::engine::Column::base("i", "BIGINT");
    let t0 = std::time::Instant::now();
    for k in 0..50 {
        let start = n - 1000 - k * 20_000;
        let rows = engine::fetch(c, "big2", false, &[&col], start, start + 60).unwrap();
        assert_eq!(rows.len(), 60);
    }
    let per = t0.elapsed() / 50;
    assert!(per < std::time::Duration::from_millis(50), "page fetch took {per:?}");
}

/// `RD_BENCH=file.csv cargo test --release bench -- --ignored --nocapture`
#[test]
#[ignore]
fn bench() {
    let path = std::env::var("RD_BENCH").expect("RD_BENCH");
    let mut t = T::new("bench");
    let time = |label: &str, t0: std::time::Instant| eprintln!("{label:>12}: {:?}", t0.elapsed());
    let t0 = std::time::Instant::now();
    t.app.open(&path).unwrap();
    time("load", t0);
    eprintln!("rows: {}", t.sheet().nrows);
    let t0 = std::time::Instant::now();
    t.keys(&["gj", "^b", "gk"]);
    time("scroll", t0);
    let t0 = std::time::Instant::now();
    t.keys(&["l", "l", "]"]);
    time("sort", t0);
    let t0 = std::time::Instant::now();
    t.keys(&["h", "F"]);
    time("freq", t0);
    let t0 = std::time::Instant::now();
    t.keys(&["Enter"]);
    time("dive", t0);
    t.keys(&["q", "q"]);
    let t0 = std::time::Instant::now();
    t.keys(&["|", "^c1", "Enter"]);
    time("select", t0);
    let t0 = std::time::Instant::now();
    t.keys(&["/", "row number 9999999$", "Enter"]);
    time("search", t0);
    let t0 = std::time::Instant::now();
    t.keys(&["I"]);
    time("describe", t0);
    eprintln!("{}", t.app.status);
}

#[test]
fn menu_lists_every_command_once() {
    use crate::app::{menu_commands, MENU};
    let all = menu_commands();
    for cmd in COMMANDS.iter().map(|c| &c.name) {
        let n = all.iter().filter(|c| *c == cmd).count();
        assert_eq!(n, 1, "{cmd} is {n} times in the menu");
    }
    for cmd in &all {
        assert!(COMMANDS.iter().any(|c| c.name == *cmd), "menu has unknown {cmd}");
    }
    let hot: std::collections::HashSet<char> = MENU.iter().map(|m| m.1).collect();
    assert_eq!(hot.len(), MENU.len(), "hotkeys are unique");
    assert!(MENU.iter().all(|m| m.0.to_lowercase().contains(m.1)), "hotkey letter is in the label");
}

#[test]
fn menu_runs_commands() {
    let mut t = T::with_csv("menu");
    t.goto("amount");
    // Alt+o opens Sort; second item is sort-desc
    t.keys(&["M-o"]);
    assert_eq!(t.app.menu, Some(vec![6, 0]));
    assert!(t.screen().contains("sort descending by this column"), "{}", t.screen());
    t.keys(&["Down", "Enter"]);
    assert_eq!(t.app.menu, None);
    assert_eq!(t.strs("amount"), v(&["10", "7", "7", "3", "1"]));
    // F10, wrap left to Help, run it
    t.keys(&["F10", "Left", "Enter"]);
    assert_eq!(t.sheet().name, "help");
    t.keys(&["q", "F10", "Right", "Esc", "j"]);
    assert_eq!(t.app.menu, None);
    assert_eq!(t.sheet().cur_row, 1, "keys work again after Esc");
    // a prompting command from the menu
    t.goto("name");
    t.keys(&["M-s", "Enter", "eve", "Enter"]);
    assert_eq!(t.sheet().cur_row, 4, "{}", t.app.status);
}

#[test]
fn nested_submenus() {
    use crate::app::MenuNode;
    let mut t = T::with_csv("submenus");
    t.goto("price");
    // Column > Type > set type currency: down to "Type", in, down twice, run
    t.keys(&["M-c"]);
    let lists = t.app.menu_lists(t.app.menu.as_ref().unwrap());
    assert_eq!(lists.len(), 1);
    assert!(matches!(&lists[0][0], MenuNode::Sub(l, _) if l == "Show and hide"));
    t.keys(&["Down", "Down", "Right"]);
    assert_eq!(t.app.menu, Some(vec![3, 2, 0]));
    let screen = t.screen();
    assert!(screen.contains("Type") && screen.contains("set type integer"), "two boxes open:\n{screen}");
    t.keys(&["Down", "Down", "Enter"]);
    assert_eq!(t.app.menu, None);
    assert_eq!(t.strs("price")[0], "1200.5", "currency type applied");
    // Left goes back up one level, Left at the top switches category
    t.keys(&["M-c", "Down", "Right", "Left"]);
    assert_eq!(t.app.menu, Some(vec![3, 1]));
    t.keys(&["Left"]);
    assert_eq!(t.app.menu, Some(vec![2, 0]));
    // Enter on a submenu opens it too
    t.keys(&["Esc", "M-r", "Down", "Enter"]);
    assert_eq!(t.app.menu, Some(vec![4, 1, 0]));
    // Right on an entry without a submenu (deep inside Row): the next category, Select
    t.keys(&["Right"]);
    assert_eq!(t.app.menu, Some(vec![5, 0]));
}

#[test]
fn table_function_with_a_column_runs_per_row() {
    // what Enter on a table function (like netquack's extract_query_parameters) prefills
    let mut t = T::with_csv("tablefn");
    t.goto("amount");
    t.app.use_function("generate_series", "table", true).unwrap_err(); // the prompt sees no input: cancelled
    t.keys(&[]);
    t.input.borrow_mut().push_back(Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));
    t.app.use_function("generate_series", "table", true).unwrap();
    assert_eq!(t.sheet().name, "query");
    assert_eq!(t.names(), v(&["name", "city", "amount", "price", "generate_series"]));
    // generate_series(n) gives n + 1 rows: 11 + 4 + 8 + 8 + 2
    assert_eq!(t.sheet().nrows, 33);
    // and a query on a sheet's own table no longer clashes with the selection column
    let table = t.app.sheets[0].table.name.clone();
    t.keys(&["X", &format!("SELECT * FROM {table}"), "Enter"]);
    assert_eq!(t.sheet().nrows, 5, "{}", t.app.status);
    assert_eq!(t.names(), v(&["name", "city", "amount", "price"]));
}

#[test]
fn prompt_history_and_persistence() {
    let mut t = T::with_csv("history");
    let file = t.dir.join("state/history");
    t.app.load_history(file.clone());
    t.keys(&["X", "SELECT 1 AS one", "Enter", "q"]);
    t.keys(&["X", "SELECT 2 AS two", "Enter", "q"]);
    // Up: the last query, Up again: the one before, Down: back to the newer one
    t.keys(&["X", "Up", "Up", "Down", "Enter"]);
    assert_eq!(t.names(), v(&["two"]));
    t.keys(&["q", "X", "Up", "Up", "Enter"]);
    assert_eq!(t.names(), v(&["one"]));
    // Down past the newest entry gives back what was typed
    t.keys(&["q", "X", "SELECT 3 AS th", "Up", "Down", "ree", "Enter"]);
    assert_eq!(t.names(), v(&["three"]));
    // each prompt has its own history; it is kept in the file for the next run
    t.keys(&["q", "=", "amount + 1", "Enter"]);
    let mut again = T::with_csv("history2");
    again.app.load_history(file);
    again.keys(&["X", "Up", "Enter"]);
    assert_eq!(again.names(), v(&["three"]));
    again.keys(&["q", "=", "Up", "Enter"]);
    assert!(again.names().contains(&"amount + 1".to_string()), "{:?}", again.names());
}

#[test]
fn shift_arrows_move_columns() {
    let mut t = T::with_csv("shiftmove");
    t.keys(&["S-Right"]);
    assert_eq!(t.names(), v(&["city", "name", "amount", "price"]));
    assert_eq!(t.sheet().cur_col, 1, "the cursor follows the column");
    t.keys(&["S-Right", "S-Left", "S-Left"]);
    assert_eq!(t.names(), v(&["name", "city", "amount", "price"]));
}

#[test]
fn backspace_menu_does_not_inherit_row_colors() {
    use ratatui::style::Color;
    let mut t = T::with_csv("menucolor");
    // cursor on row 0 (screen row 2) has the gray band; the menu box covers it
    t.keys(&["Bksp", "Down"]);
    assert_eq!(t.app.menu, Some(vec![0, 1]));
    let buf = t.app.term.backend().buffer().clone();
    // the first menu entry (not the selected one) is drawn on screen row 2, the cursor row
    let row: String = (0..buf.area.width).map(|x| buf[(x, 2)].symbol()).collect();
    assert!(row.contains("open a file or a directory"), "{row}");
    let x = row[..row.find("open a file").unwrap()].chars().count() as u16 + 1;
    let cell = &buf[(x, 2)];
    assert_eq!(cell.bg, Color::Reset, "menu text must not keep the cursor band");
    assert_eq!(cell.fg, Color::Reset);
    t.keys(&["Bksp"]);
    assert_eq!(t.app.menu, None, "Backspace closes it again");
}

#[test]
fn ascii_mode_draws_only_ascii() {
    let mut t = T::with_csv("ascii");
    t.app.glyphs = &crate::app::ASCII;
    t.goto("amount");
    t.keys(&["[", "s", "Bksp"]);
    let s = t.screen();
    assert!(s.is_ascii(), "{s}");
    t.keys(&["Esc"]);
    assert!(t.screen().contains('^'), "sort marker");
    t.app.glyphs = &crate::app::UNICODE;
    t.keys(&["Esc"]);
    assert!(t.screen().contains('▲') && t.screen().contains('●'), "{}", t.screen());
}

#[test]
fn sql_history_replays_in_fresh_duckdb() {
    let mut t = T::with_csv("sqlhist");
    t.goto("amount");
    t.keys(&["]", "|", "^7$", "Enter", "\"", "j", "d"]);
    // sorted, then the two rows with amount 7 opened as a new sheet, then its second row deleted
    let expect = t.strs("name");
    t.keys(&["Q"]);
    assert_eq!(t.sheet().name, "people_selected_sql");
    let lines = t.strs("sql");
    assert!(lines[0].starts_with("CREATE TABLE") && lines[0].contains("read_csv("), "{lines:?}");
    assert!(lines.last().unwrap().starts_with("SELECT"), "{lines:?}");
    t.keys(&["q"]);
    let path = format!("{}/view.sql", t.dir.display());
    t.keys(&["^s", "^u", &path, "Enter"]);
    assert_eq!(t.app.status, format!("saved {path}"));
    let script = std::fs::read_to_string(&path).unwrap();
    // Replay everything but the final SELECT, then run it.
    let (setup, view) = script.trim_end().rsplit_once('\n').unwrap();
    let c = duckdb::Connection::open_in_memory().unwrap();
    c.execute_batch(setup).unwrap();
    let got: Vec<String> = {
        let mut st = c.prepare(view.trim_end_matches(';')).unwrap();
        st.query_map([], |r| r.get::<_, String>(0)).unwrap().collect::<Result<_, _>>().unwrap()
    };
    assert_eq!(got, expect, "{script}");
}

#[test]
fn multiline_rows() {
    let mut t = T::new("multiline");
    let long = "word ".repeat(30);
    let p = t.file("m.csv", &format!("id,text\n1,\"{long}\"\n2,\"line one\nline two\"\n3,short\n"));
    t.app.open(&p).unwrap();
    t.keys(&[]);
    let one = t.screen();
    assert!(one.contains("line one↵line two") || one.contains("line one↵"), "{one}");
    t.keys(&["v"]);
    assert!(t.sheet().multiline);
    let s = t.screen();
    let lines: Vec<&str> = s.lines().collect();
    // row 1 wraps over several screen lines, row 2 keeps its own line break
    let text_lines = lines.iter().filter(|l| l.contains("word")).count();
    assert!(text_lines >= 3, "{s}");
    assert!(lines.iter().any(|l| l.contains("line two") && !l.contains("line one")), "{s}");
    // the cursor can reach the last row and it stays on screen
    t.keys(&["gj"]);
    assert!(t.screen().contains("short"), "{}", t.screen());
    t.keys(&["v"]);
    assert!(!t.sheet().multiline);
}

#[test]
fn views_and_copies() {
    let mut t = T::with_csv("views");
    t.goto("city");
    t.keys(&["|", "lyon", "Enter", "z\""]);
    let s = t.sheet();
    assert!(s.table.view, "z\" opens a view");
    assert_eq!(t.strs("name"), v(&["bob", "eve"]));
    assert!(t.app.sheets.last().unwrap().history.last().unwrap().starts_with("CREATE VIEW"));
    // a view follows its source's selection when it comes back on top
    t.keys(&["S", "Enter"]); // people on top
    t.keys(&["gu", "|", "paris", "Enter"]);
    t.keys(&["S", "Enter"]); // people_selected again (first row of the list)
    assert_eq!(t.sheet().name, "people_selected");
    assert_eq!(t.sheet().nrows, 2);
    assert_eq!(t.strs("name"), v(&["alice", "carol"]));
    // read-only commands keep it a view; sorting turns it into a table
    t.keys(&["l", "F", "q"]);
    assert!(t.sheet().table.view);
    t.goto("amount");
    t.keys(&["]"]);
    assert!(!t.sheet().table.view, "sorting materializes");
    assert_eq!(t.strs("name"), v(&["alice", "carol"]));
    t.keys(&["U"]);
    assert!(t.sheet().table.view, "undo brings the view back");
    // " is a table copy that no longer follows the source
    t.keys(&["q"]);
    t.keys(&["\""]);
    assert!(!t.sheet().table.view);
    assert_eq!(t.strs("name"), v(&["alice", "carol"]));
    t.keys(&["q", "gu"]);
    // frequency bins: Enter = view, zEnter = table
    t.goto("city");
    t.keys(&["F", "Enter"]);
    assert!(t.sheet().table.view);
    assert_eq!(t.strs("name"), v(&["bob", "eve"]));
    t.keys(&["q", "z", "Enter"]);
    assert!(!t.sheet().table.view);
    assert_eq!(t.strs("name"), v(&["bob", "eve"]));
    // saving and the SQL of a view
    t.keys(&["q", "Enter"]);
    let path = format!("{}/v.csv", t.dir.display());
    t.keys(&["^s", "^u", &path, "Enter"]);
    assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 3);
    // joining a view is refused with a hint
    t.keys(&["S", "gs", "&"]);
    assert!(t.app.status.contains("people_city_freq_0 is a view"), "{}", t.app.status);
}

#[test]
fn duckdb_tables_open_as_views() {
    let mut t = T::new("dbviews");
    let path = t.dir.join("big.duckdb");
    {
        let c = duckdb::Connection::open(&path).unwrap();
        c.execute_batch("CREATE TABLE a AS SELECT range AS x FROM range(100000); CREATE TABLE b AS SELECT 1 AS y;").unwrap();
    }
    t.app.open(&path.to_string_lossy()).unwrap();
    t.keys(&["Enter"]);
    assert!(t.sheet().table.view, "no copy of the attached table");
    assert_eq!(t.sheet().nrows, 100000);
    t.keys(&["gj"]);
    assert_eq!((t.sheet().cur_row, t.col("x").last().cloned().flatten()), (99999, Some("99999".into())));
    t.keys(&["q", "z", "Enter"]);
    assert!(!t.sheet().table.view);
    // the single-table file opens directly as a view
    let one = t.dir.join("one.duckdb");
    {
        let c = duckdb::Connection::open(&one).unwrap();
        c.execute_batch("CREATE TABLE only_t AS SELECT 42 AS answer").unwrap();
    }
    t.app.open(&one.to_string_lossy()).unwrap();
    assert!(t.sheet().table.view);
    // editing materializes it, the file stays read-only and untouched
    t.keys(&["e", "^u", "7", "Enter"]);
    assert_eq!(t.strs("answer"), v(&["7"]));
    let c = duckdb::Connection::open(&one).unwrap();
    let a: i32 = c.query_row("SELECT answer FROM only_t", [], |r| r.get(0)).unwrap();
    assert_eq!(a, 42);
}

#[test]
fn sql_command_and_setup() {
    let mut t = T::with_csv("sqlcmd");
    t.keys(&["X", "SELECT 41 + 1 AS answer", "Enter"]);
    assert_eq!(t.sheet().name, "query");
    assert_eq!(t.strs("answer"), v(&["42"]));
    t.keys(&["q", "X", "SET VARIABLE threshold = 5", "Enter"]);
    assert_eq!(t.app.status, "done");
    assert_eq!(t.app.setup, v(&["SET VARIABLE threshold = 5;"]));
    t.keys(&["z|", "amount > getvariable('threshold')", "Enter"]);
    assert_eq!(t.sheet().nsel, 3);
    // the script of a sheet starts with the setup statements
    t.keys(&["Q"]);
    assert_eq!(t.strs("sql")[0], "SET VARIABLE threshold = 5;");
    t.keys(&["q", "X", "NOT SQL AT ALL", "Enter"]);
    assert!(t.app.status.contains("Parser Error"), "{}", t.app.status);
    let e = t.app.load_extension("bad name!").unwrap_err();
    assert!(e.contains("not an extension name"), "{e}");
}

/// Works online (core + community) and offline (core only).
#[test]
fn extensions_sheet_lists_core_extensions() {
    let mut t = T::with_csv("extlist");
    t.keys(&["zX"]);
    let s = t.sheet();
    assert_eq!(s.name, "extensions");
    assert_eq!(t.names(), v(&["name", "repository", "installed", "loaded", "version", "weekly_downloads", "description"]));
    let names = t.strs("name");
    let json = names.iter().position(|n| n == "json").expect("json is a core extension");
    assert_eq!(t.strs("repository")[json], "core");
    assert_eq!(t.strs("loaded")[json], "true", "json is built in");
    // loaded extensions come first
    let loaded = t.strs("loaded");
    let first_unloaded = loaded.iter().position(|l| l == "false").unwrap_or(loaded.len());
    assert!(loaded[first_unloaded..].iter().all(|l| l == "false"));
    if !t.app.status.contains("community list unavailable") {
        assert!(t.strs("repository").iter().filter(|r| *r == "community").count() > 100);
        // downloaded once: the second zX reads it from the session's copy
        let n: i64 = t.app.db.conn.query_row("SELECT count(*) FROM __rd_community", [], |r| r.get(0)).unwrap();
        assert!(n > 100);
        let t0 = std::time::Instant::now();
        t.keys(&["q", "zX"]);
        assert!(t0.elapsed() < std::time::Duration::from_millis(500), "{:?}", t0.elapsed());
        assert_eq!(t.sheet().name, "extensions");
    }
}

/// Needs network: installs a community extension from the extensions sheet.
#[test]
#[ignore]
fn community_extension_netquack() {
    let mut t = T::with_csv("netquack");
    t.keys(&["zX", "/", "^netquack$", "Enter"]);
    assert_eq!(t.strs("name")[t.sheet().cur_row as usize], "netquack");
    t.keys(&["Enter"]);
    assert_eq!(t.app.status, "loaded extension netquack");
    assert_eq!(t.app.setup, v(&["INSTALL netquack FROM community; LOAD netquack;"]));
    // the list was rebuilt: netquack is now loaded, so it moved up with the loaded ones
    let i = t.strs("name").iter().position(|n| n == "netquack").unwrap();
    assert_eq!((t.strs("installed")[i].as_str(), t.strs("loaded")[i].as_str()), ("true", "true"));
    t.keys(&["q", "=", "extract_domain('https://www.' || lower(name) || '.co.uk/x')", "Enter"]);
    let c = t.names()[1].clone();
    assert_eq!(t.strs(&c)[0], "alice.co.uk");
    // a netquack table function on a column: one row per query parameter of each URL
    let p = t.file("urls.csv", "url\nhttps://a.com/x?id=1&q=hi\nhttps://b.org/?k=v\n");
    t.app.open(&p).unwrap();
    t.input.borrow_mut().push_back(Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));
    t.app.use_function("extract_query_parameters", "table", true).unwrap();
    assert_eq!(t.sheet().nrows, 3, "{}", t.app.status);
    assert_eq!(t.strs("url")[2], "https://b.org/?k=v");
}

#[test]
fn session_settings_reach_every_connection() {
    let mut t = T::with_csv("session");
    t.app.run_init("SET VARIABLE lim = 5;\nCREATE TABLE side AS SELECT 1 AS one;").unwrap();
    // used on the screen connection (draw) and the worker (select runs in the background)
    t.keys(&["=", "getvariable('lim')", "Enter", "z|", "amount > getvariable('lim')", "Enter"]);
    assert_eq!(t.sheet().nsel, 3);
    assert_eq!(t.strs("getvariable('lim')")[0], "5");
    // a CREATE ran once only
    t.keys(&["X", "SELECT count(*) AS n FROM side", "Enter"]);
    assert_eq!(t.strs("n"), v(&["1"]));
}

#[test]
fn prompt_scrolls_to_the_cursor() {
    use crate::app::{scroll_to_cursor, UNICODE};
    let g = &UNICODE;
    // fits: unchanged
    assert_eq!(scroll_to_cursor("abc", 3, 10, g), ("abc".into(), 3));
    // cursor at the end of a long text: the end is shown, cursor inside the room
    let text: String = ('a'..='z').collect();
    let (shown, cx) = scroll_to_cursor(&text, text.len(), 10, g);
    assert!(shown.starts_with('…') && shown.ends_with('z'), "{shown}");
    assert!(cx < 10 && shown.chars().count() <= 10, "{shown} {cx}");
    assert_eq!(shown.chars().nth(cx - 1), Some('z'));
    // cursor at the start: the start is shown, the cut end marked
    let (shown, cx) = scroll_to_cursor(&text, 0, 10, g);
    assert!(shown.starts_with('a') && shown.ends_with('…') && cx == 0, "{shown}");
    // cursor in the middle stays visible, on the right character
    let (shown, cx) = scroll_to_cursor(&text, 15, 10, g);
    assert_eq!(shown.chars().nth(cx), Some('p'), "{shown} {cx}");
    // wide characters
    let (shown, cx) = scroll_to_cursor(&"日本".repeat(10), 60, 9, g);
    assert!(cx <= 8 && shown.ends_with('本'), "{shown} {cx}");
}

#[test]
fn long_prompt_is_drawn_around_the_cursor() {
    let mut t = T::with_csv("promptdraw");
    let text = format!("{}END", "x".repeat(200));
    t.app.prompt_line = Some(("new column = (SQL expression) ".into(), text.clone(), text.len()));
    t.app.draw();
    let last = t.screen().lines().last().unwrap().to_string();
    assert!(last.contains("xxxEND"), "{last}");
    let cur = t.app.term.get_cursor_position().unwrap();
    assert!(cur.x < 100, "{cur:?}");
    assert_eq!(&last.chars().nth(cur.x as usize - 1).map(String::from).unwrap(), "D");
}

#[test]
fn cell_and_system_clipboard() {
    let mut t = T::with_csv("clip");
    let out = t.dir.join("clip.txt");
    t.app.clip_copy = Some(format!("cat > '{}'", out.display()));
    t.app.clip_paste = Some("printf 'Rome\\n'".into());
    let read = |p: &std::path::Path| std::fs::read_to_string(p).unwrap();
    // zy / zp: copy alice's city to bob
    t.goto("city");
    t.keys(&["zy", "j", "zp"]);
    assert_eq!(t.strs("city")[..2], v(&["Paris", "Paris"]));
    t.keys(&["U"]);
    assert_eq!(t.strs("city")[1], "Lyon");
    // gzp: to every selected row
    // s moves down: this selects rows 1 (bob, Lyon) and 3 (dave, null)
    t.keys(&["s", "j", "s", "gzp"]);
    assert_eq!((t.strs("city")[1].as_str(), t.strs("city")[3].as_str()), ("Paris", "Paris"));
    // zY: one cell
    t.goto("amount");
    t.keys(&["gk", "zY"]);
    assert_eq!(read(&out), "10");
    // Y: the row as tab-separated text with a header
    t.keys(&["Y"]);
    assert_eq!(read(&out), "name\tcity\tamount\tprice\nalice\tParis\t10\t$1,200.50\n");
    // gY: selected rows; gzY: one column of them
    t.keys(&["gY"]);
    assert_eq!(read(&out).lines().count(), 3, "{}", read(&out));
    t.keys(&["gzY"]);
    assert_eq!(read(&out), "3\n7\n");
    assert_eq!(t.app.status, "copied 2 values to the system clipboard");
    // zP / gzP: from the system clipboard, trailing newline dropped
    t.goto("city");
    t.keys(&["zP"]);
    assert_eq!(t.strs("city")[0], "Rome");
    t.keys(&["gzP"]);
    assert_eq!((t.strs("city")[1].as_str(), t.strs("city")[2].as_str(), t.strs("city")[3].as_str()), ("Rome", "Paris", "Rome"));
    // a failing copy command is reported
    t.app.clip_copy = Some("exit 3".into());
    t.keys(&["zY"]);
    assert!(t.app.status.contains("exit 3"), "{}", t.app.status);
}


#[test]
fn json_column_expand_and_open_cell() {
    let mut t = T::new("jsoncol");
    let path = t.dir.join("hosts.duckdb");
    {
        let c = duckdb::Connection::open(&path).unwrap();
        c.execute_batch(
            r#"CREATE TABLE hosts AS SELECT * FROM (VALUES
                ('a', 'aws', 'h1', 'eu', INTERVAL 3 HOUR, TIMESTAMPTZ '2026-12-20 10:00:00+00', '{"cpu": 4, "os": "linux", "disks": [{"dev": "sda", "gb": 100}, {"dev": "sdb", "gb": 50}], "a/b": true}'::JSON),
                ('b', 'gcp', 'h2', 'us', INTERVAL 1 DAY, TIMESTAMPTZ '2026-12-20 11:00:00+00', '{"cpu": 8, "gpu": "rtx"}'::JSON)
               ) v(name, provider, hostname, region, uptime, ts_now, meta)"#,
        )
        .unwrap();
    }
    t.app.open(&path.to_string_lossy()).unwrap();
    assert_eq!(t.sheet().cols.iter().find(|c| c.name == "meta").unwrap().ty, "JSON");
    t.goto("meta");
    // ( : one column per key, in order of first appearance; JSON strings shown without quotes
    t.keys(&["("]);
    assert_eq!(t.names()[6..], v(&["meta.cpu", "meta.os", "meta.disks", "meta.a/b", "meta.gpu"]));
    assert_eq!(t.strs("meta.os"), v(&["linux", "NULL"]));
    assert_eq!(t.strs("meta.cpu"), v(&["4", "8"]));
    t.keys(&[]);
    assert!(t.screen().contains("linux") && !t.screen().contains("\"linux\""), "{}", t.screen());
    // a nested array of objects expands again, by position, then by key
    t.goto("meta.disks");
    t.keys(&["("]);
    t.goto("meta.disks[1]");
    t.keys(&["("]);
    assert_eq!(t.strs("meta.disks[1].dev"), v(&["sda", "NULL"]));
    assert_eq!(t.strs("meta.disks[2]")[0], "{\"dev\":\"sdb\",\"gb\":50}");
    t.keys(&["U", "U", "U"]);
    assert_eq!(t.names().last().unwrap(), "meta");
    // zEnter: the cell as a sheet. An object: key/value rows
    t.goto("meta");
    t.keys(&["z", "Enter"]);
    assert_eq!(t.sheet().name, "hosts[0].meta");
    assert_eq!(t.strs("key"), v(&["cpu", "os", "disks", "a/b"]));
    assert_eq!(t.strs("value")[1], "linux");
    // an array: one row per element, which ( then expands
    t.keys(&["j", "j", "l", "z", "Enter"]);
    assert_eq!(t.strs("value"), v(&["{\"dev\":\"sda\",\"gb\":100}", "{\"dev\":\"sdb\",\"gb\":50}"]));
    t.keys(&["("]);
    assert_eq!(t.strs("value.gb"), v(&["100", "50"]));
    // a scalar can't be opened
    t.keys(&["z", "Enter"]);
    assert!(t.app.status.contains("not a JSON object or array"), "{}", t.app.status);
    // text holding JSON (e.g. from a CSV) expands too
    let p = t.file("j.csv", "id,payload\n1,\"{\"\"k\"\": \"\"v\"\"}\"\n2,\"{\"\"k\"\": \"\"w\"\", \"\"n\"\": 2}\"\n");
    t.app.open(&p).unwrap();
    t.goto("payload");
    t.keys(&["("]);
    assert_eq!(t.strs("payload.k"), v(&["v", "w"]));
    assert_eq!(t.strs("payload.n"), v(&["NULL", "2"]));
}

#[test]
fn row_view_keeps_nested_values_openable() {
    // A Grafana-like dashboard: read_json makes "templating" a STRUCT holding a list of structs.
    let mut t = T::new("rowview");
    let p = t.file(
        "dash.json",
        r#"{"title": "Nodes", "version": 3, "templating": {"list": [{"name": "server", "label": "Node", "options": []}, {"name": "interval", "label": "Interval", "options": [{"text": "1m"}, {"text": "5m"}]}]}, "raw": "{\"a\": 1}"}"#,
    );
    t.app.open(&p).unwrap();
    assert!(t.sheet().cols.iter().find(|c| c.name == "templating").unwrap().ty.starts_with("STRUCT"));
    // Enter: the row as column/value, values keep their type (as JSON)
    t.keys(&["Enter"]);
    assert_eq!(t.strs("column"), v(&["title", "version", "templating", "raw"]));
    assert_eq!(t.strs("value")[..2], v(&["Nodes", "3"]), "plain values display as themselves");
    // zEnter on the struct value: its keys; again on list: one row per element; ( expands them
    t.keys(&["j", "j", "l", "z", "Enter"]);
    assert_eq!(t.strs("key"), v(&["list"]));
    t.keys(&["l", "z", "Enter"]);
    assert_eq!(t.sheet().nrows, 2);
    t.keys(&["("]);
    assert_eq!(t.strs("value.name"), v(&["server", "interval"]));
    assert_eq!(t.strs("value.label"), v(&["Node", "Interval"]));
    // zEnter directly on the struct cell of the data sheet works too
    t.keys(&["q", "q", "q"]);
    assert_eq!(t.sheet().name, "dash");
    t.goto("templating");
    t.keys(&["z", "Enter"]);
    assert_eq!(t.strs("key"), v(&["list"]));
    // a text value holding JSON opens too (unwrapped once)
    t.keys(&["q", "Enter", "gj", "l", "z", "Enter"]);
    assert_eq!((t.strs("key"), t.strs("value")), (v(&["a"]), v(&["1"])));
}
#[test]
fn ext_menu_and_functions_sheet() {
    use crate::app::{categories, MenuAct, MenuNode};
    let mut t = T::with_csv("functions");
    let ext = categories().iter().position(|c| c.0 == "Ext").unwrap();
    t.keys(&["M-x"]);
    assert_eq!(t.app.menu, Some(vec![ext, 0]));
    let items = t.app.menu_items(ext);
    assert_eq!(items[0].label(), "all functions (as a sheet)");
    assert!(matches!(items.last().unwrap(), MenuNode::Item(i) if matches!(i.act, MenuAct::Cmd("load-extension"))));
    // extension > category > function
    let core = items.iter().position(|i| i.label().starts_with("core_functions (")).expect("core_functions in the Ext menu");
    let MenuNode::Sub(_, children) = &items[core] else { panic!("extension is a submenu") };
    assert_eq!(children[0].label(), "all core_functions functions (as a sheet)");
    let MenuNode::Sub(cat, funcs) = &children[1] else { panic!("categories are submenus") };
    assert!(cat.ends_with(')'), "{cat}");
    assert!(funcs.iter().all(|f| matches!(f, MenuNode::Item(i) if matches!(i.act, MenuAct::UseFunction { .. }))));
    // all functions as a sheet, find upper, Enter: back on the data with = prefilled
    t.keys(&["Enter"]);
    assert_eq!(t.sheet().name, "all_functions");
    assert!(t.sheet().nrows > 300, "{}", t.sheet().nrows);
    assert_eq!(t.names(), v(&["function", "extension", "type", "signature", "returns", "description", "examples"]));
    t.keys(&["/", "^upper$", "Enter"]);
    let r = t.sheet().cur_row as usize;
    assert_eq!(t.strs("signature")[r], "upper(string VARCHAR)");
    t.keys(&["Enter", "Enter"]);
    assert_eq!(t.sheet().name, "people");
    assert_eq!(t.strs("upper(\"name\")")[0], "ALICE");
    // an aggregate opens a query
    t.goto("amount");
    t.keys(&["M-x", "Enter", "/", "^max$", "Enter", "Enter", "Enter"]);
    assert_eq!(t.sheet().name, "query");
    assert_eq!(t.col(&t.names()[0]), vec![Some("10".to_string())]);
    // one extension's functions, through its submenu
    t.keys(&["q", "M-x"]);
    for _ in 0..core {
        t.keys(&["Down"]);
    }
    t.keys(&["Right", "Enter"]);
    assert_eq!(t.sheet().name, "core_functions_functions");
    assert!(t.strs("extension").iter().all(|e| e == "core_functions"));
}

#[test]
fn columns_sheet_unhides_and_edits() {
    let mut t = T::with_csv("colsheet");
    t.goto("city");
    t.keys(&["-"]);
    t.keys(&[]);
    assert!(t.screen().contains("+1 hidden (gv, C)"), "{}", t.screen());
    // hidden columns are listed last; e on "hidden" shows the column again
    t.keys(&["C"]);
    assert_eq!(t.strs("name"), v(&["name", "amount", "price", "city"]));
    t.keys(&["gj"]);
    t.goto("hidden");
    t.keys(&["e", "^u", "false", "Enter"]);
    assert_eq!(t.strs("hidden")[3], "false");
    assert!(!t.app.sheets[0].cols.iter().find(|c| c.name == "city").unwrap().hidden);
    // name and width are set on the sheet too; bad values are refused
    t.keys(&["gk"]);
    t.goto("name");
    t.keys(&["e", "^u", "who", "Enter"]);
    assert_eq!(t.app.sheets[0].cols[0].name, "who");
    t.goto("width");
    t.keys(&["e", "^u", "abc", "Enter"]);
    assert!(t.app.status.contains("not a width"), "{}", t.app.status);
    t.goto("type");
    t.keys(&["e"]);
    assert!(t.app.status.contains("can't be changed here"), "{}", t.app.status);
    // key: the column moves to the front and the list is rebuilt with the new order
    t.keys(&["j"]);
    t.goto("key");
    t.keys(&["e", "^u", "true", "Enter"]);
    assert_eq!(t.app.sheets[0].cols[0].name, "amount");
    assert_eq!(t.strs("name")[0], "amount");
    assert!(matches!(t.sheet().kind, crate::app::SheetKind::Columns { .. }));
    // Enter on a hidden column shows it again and goes to it
    t.keys(&["q"]);
    t.goto("price");
    t.keys(&["-", "C", "gj", "Enter"]);
    assert_eq!(t.sheet().name, "people");
    assert_eq!(t.names()[t.sheet().cur_col], "price");
    t.keys(&["U"]);
    assert!(t.sheet().cols.iter().find(|c| c.name == "price").unwrap().hidden, "undo hides it again");
}

#[test]
fn failing_cells_show_their_error() {
    let mut t = T::with_csv("cellerr");
    t.goto("amount");
    t.keys(&["=", "CASE WHEN amount > 5 THEN error('boom') ELSE amount END", "Enter"]);
    t.keys(&[]);
    let s = t.sheet();
    let cache = s.cache.as_ref().unwrap();
    let j = s.vis().iter().position(|&i| s.cols[i].name.starts_with("CASE")).unwrap();
    // rows: alice 10, bob 3, carol 7, dave 7, eve 1
    let errs: Vec<bool> = cache.rows.iter().map(|r| r.errs.contains(&j)).collect();
    assert_eq!(errs, vec![true, false, true, true, false]);
    assert!(cache.rows[0].cells[j].as_deref().unwrap().contains("boom"));
    assert_eq!(cache.rows[1].cells[j].as_deref(), Some("3"));
    // the other columns are shown as usual
    assert_eq!(cache.rows[0].cells[0].as_deref(), Some("alice"));
    assert!(t.screen().contains("alice") && t.screen().contains("boom"), "{}", t.screen());
    // a function TRY accepts (a conversion): the working cells come from one query
    t.goto("amount");
    t.keys(&["=", "CAST(CASE WHEN amount > 5 THEN 'x' ELSE CAST(amount AS VARCHAR) END AS INTEGER)", "Enter"]);
    t.keys(&[]);
    let s = t.sheet();
    let cache = s.cache.as_ref().unwrap();
    let j = s.vis().iter().position(|&i| s.cols[i].name.starts_with("CAST(CASE")).unwrap();
    let errs: Vec<bool> = cache.rows.iter().map(|r| r.errs.contains(&j)).collect();
    assert_eq!(errs, vec![true, false, true, true, false]);
    assert!(cache.rows[0].cells[j].as_deref().unwrap().contains("Conversion"), "{:?}", cache.rows[0].cells[j]);
    assert_eq!((cache.rows[1].cells[j].as_deref(), cache.rows[4].cells[j].as_deref()), (Some("3"), Some("1")));
}

#[test]
fn unnest_expression_opens_a_sheet() {
    let mut t = T::with_csv("unnest");
    t.keys(&["=", "unnest(regexp_extract_all(name, '[aeiou]'))", "Enter"]);
    assert_eq!(t.sheet().name, "people_unnested");
    // alice: a i e, bob: o, carol: a o, dave: a e, eve: e e
    assert_eq!(t.sheet().nrows, 10);
    assert_eq!(t.strs("name")[..3], v(&["alice", "alice", "alice"]));
    assert_eq!(t.strs("unnest(regexp_extract_all(name, '[aeiou]'))")[..3], v(&["a", "i", "e"]));
    t.keys(&["q"]);
    assert_eq!(t.names().len(), 4, "the sheet itself is unchanged");
    t.keys(&["=", "sum(amount)", "Enter"]);
    assert!(t.app.status.contains("aggregate"), "{}", t.app.status);
    // a list column where many lists are empty or null: fewer rows than the sheet, still unnest
    let p = t.file("urls.jsonl", "{\"id\": 1, \"url_list\": [\"a\", \"b\"]}\n{\"id\": 2, \"url_list\": []}\n{\"id\": 3, \"url_list\": null}\n{\"id\": 4, \"url_list\": []}\n");
    t.app.open(&p).unwrap();
    t.keys(&["=", "unnest(url_list)", "Enter"]);
    assert_eq!(t.sheet().name, "urls_unnested", "{}", t.app.status);
    assert_eq!((t.strs("id"), t.strs("unnest(url_list)")), (v(&["1", "1"]), v(&["a", "b"])));
    // count(*) is still recognized as an aggregate
    t.keys(&["q", "=", "count(*)", "Enter"]);
    assert!(t.app.status.contains("aggregate"), "{}", t.app.status);
}

#[test]
fn sql_uses_column_names_as_shown() {
    use crate::app::resolve_names;
    let mut t = T::with_csv("names");
    t.goto("amount");
    t.keys(&["^", "^u", "qty", "Enter"]);
    // a renamed column by its new name
    t.keys(&["=", "qty * 2", "Enter"]);
    assert_eq!(t.strs("qty * 2")[0], "20");
    // a computed column by its name (quoted, it has spaces)
    t.keys(&["=", "\"qty * 2\" + 1", "Enter"]);
    assert_eq!(t.strs("\"qty * 2\" + 1")[0], "21");
    // a typed column: its typed value
    t.goto("price");
    t.keys(&["$", "z|", "price > 10", "Enter"]);
    assert_eq!(t.sheet().nsel, 2);
    // strings, function calls and qualified names are left alone
    let cols = &t.sheet().cols;
    assert_eq!(resolve_names(&t.app.db.conn, cols, "'qty' || qty"), "'qty' || (\"amount\")");
    assert_eq!(resolve_names(&t.app.db.conn, cols, "qty(1) + s.qty + qty.x"), "qty(1) + s.qty + qty.x");
    assert_eq!(resolve_names(&t.app.db.conn, cols, "name || 'it''s qty'"), "name || 'it''s qty'");
    // cases a hand-written scanner gets wrong: dollar strings, comments
    assert_eq!(resolve_names(&t.app.db.conn, cols, "qty || $$qty$$"), "(\"amount\") || $$qty$$");
    assert_eq!(resolve_names(&t.app.db.conn, cols, "qty /* qty */ + 1"), "(\"amount\") /* qty */ + 1");
    // unparseable text is left as it is (running it reports the error)
    assert_eq!(resolve_names(&t.app.db.conn, cols, "qty +"), "qty +");
    // X: sheets by name, with their columns as shown
    t.keys(&["X", "SELECT name, qty FROM people WHERE qty > 5", "Enter"]);
    assert_eq!(t.sheet().name, "query");
    assert_eq!(t.names(), v(&["name", "qty"]));
    assert_eq!(t.strs("name"), v(&["alice", "carol", "dave"]));
    // the views are dropped after the query: later work on the tables is unaffected
    t.keys(&["q", "[", "q"]);
    assert_eq!(t.app.status, "");
}

#[test]
fn datetime_type_and_formats() {
    let mut t = T::new("dates");
    let p = t.file("d.csv", "when,x\n\"2024-01-02\",1.5\n\"2024-03-04 05:06:07.891\",2.25\nnot a date,3\n");
    t.app.open(&p).unwrap();
    t.goto("when");
    t.keys(&["@"]);
    assert_eq!(t.strs("when"), v(&["2024-01-02 00:00:00", "2024-03-04 05:06:07", "NULL"]));
    // sorting uses the time, not the text
    t.keys(&["]"]);
    assert_eq!(t.strs("when")[0], "2024-03-04 05:06:07");
    t.keys(&["zf", "^u", "%d/%m/%Y", "Enter"]);
    assert_eq!(t.strs("when")[..2], v(&["04/03/2024", "02/01/2024"]));
    // numbers: printf
    t.goto("x");
    t.keys(&["zf", "^u", "%.3f", "Enter"]);
    assert!(t.app.status.is_empty(), "{}", t.app.status);
    assert_eq!(t.strs("x"), v(&["2.250", "1.500", "3.000"]));
    // empty format: back to the default
    t.keys(&["zf", "^u", "Enter"]);
    assert_eq!(t.strs("x")[0], "2.25");
    // a format that does not apply is refused before it is kept
    t.keys(&["zf", "^u", "%s %s", "Enter"]);
    assert!(!t.app.status.is_empty());
    assert_eq!(t.strs("x")[0], "2.25");
    // saving keeps the real values
    let out = format!("{}/out.csv", t.dir.display());
    t.goto("when");
    t.keys(&["^s", "^u", &out, "Enter"]);
    assert!(std::fs::read_to_string(&out).unwrap().contains("2024-03-04 05:06:07.891"));
}

#[test]
fn reader_options_per_file() {
    let mut t = T::new("readeropts");
    let p = t.file("a.csv", "x;y\n1;2\n");
    // all_varchar for this file only
    t.app.open_with(&p, Some("delim = ';', all_varchar = true".into())).unwrap();
    assert_eq!(t.sheet().cols[0].ty, "VARCHAR");
    assert_eq!(t.app.opts.reader_opts, None, "the global options are unchanged");
    t.app.open(&p).unwrap();
    assert_eq!(t.sheet().cols[0].ty, "BIGINT", "without the option, DuckDB types the column");
    // zo asks for the options; a wrong one is reported
    t.keys(&["zo", &p, "Enter", "nosuch_option = 1", "Enter"]);
    assert!(t.app.status.to_lowercase().contains("nosuch_option"), "{}", t.app.status);
    // a JSON whose later rows add a key: sample_size=-1 reads them all to find it
    let mut json = String::new();
    for i in 0..30000 {
        json.push_str(&format!("{{\"id\": {i}}}\n"));
    }
    json.push_str("{\"id\": 1, \"late\": \"x\"}\n");
    let j = t.file("big.jsonl", &json);
    t.app.open_with(&j, Some("sample_size = -1".into())).unwrap();
    assert!(t.names().contains(&"late".to_string()), "{:?}", t.names());
}

#[test]
fn directory_sheet() {
    let mut t = T::new("dirsheet");
    std::fs::create_dir_all(t.dir.join("sub")).unwrap();
    t.file("b.csv", "n\n1\n2\n");
    t.file("A.json", "[{\"k\": 1}]");
    t.file("sub/inner.csv", "z\n9\n");
    t.app.open(&t.dir.to_string_lossy()).unwrap();
    assert_eq!(t.strs("name"), v(&["../", "sub/", "A.json", "b.csv"]));
    assert_eq!(t.strs("type"), v(&["dir", "dir", "file", "file"]));
    assert_eq!(t.strs("size")[3], "6");
    // Enter on a folder: its listing; on a file: the file
    t.keys(&["j", "Enter"]);
    assert_eq!(t.strs("name"), v(&["../", "inner.csv"]));
    t.keys(&["j", "Enter"]);
    assert_eq!(t.strs("z"), v(&["9"]));
    // .. goes up; zEnter asks for reader options
    t.keys(&["q", "q", "j", "j", "j", "z", "Enter", "all_varchar = true", "Enter"]);
    assert_eq!(t.sheet().cols[0].ty, "VARCHAR");
    t.keys(&["q", "gk", "Enter"]);
    assert!(t.sheet().name.ends_with(&*t.dir.parent().unwrap().file_name().unwrap().to_string_lossy()), "{}", t.sheet().name);
}

#[test]
fn unfurl_columns_into_rows() {
    let mut t = T::new("unfurl");
    let p = t.file(
        "u.jsonl",
        "{\"id\": 1, \"tags\": [\"a\", \"b\"], \"meta\": {\"x\": 1, \"y\": \"two\"}}\n{\"id\": 2, \"tags\": [\"c\"], \"meta\": {\"x\": 3}}\n{\"id\": 3, \"tags\": [], \"meta\": {}}\n",
    );
    t.app.open(&p).unwrap();
    // a list: one row per item, the other columns repeated, the list itself hidden
    t.goto("tags");
    t.keys(&["zM"]);
    assert_eq!(t.sheet().name, "u_tags_unfurled");
    assert_eq!(t.names(), v(&["id", "tags_item", "meta"]));
    assert_eq!(t.strs("id"), v(&["1", "1", "2"]));
    assert_eq!(t.strs("tags_item"), v(&["a", "b", "c"]));
    t.keys(&["q"]);
    // a struct: one row per key, key and value
    t.goto("meta");
    t.keys(&["zM"]);
    assert_eq!(t.names(), v(&["id", "tags", "meta_key", "meta_value"]));
    // a struct always has all its fields: the empty one too, with nulls
    assert_eq!(t.strs("meta_key"), v(&["x", "y", "x", "y", "x", "y"]));
    assert_eq!(t.strs("meta_value"), v(&["1", "two", "3", "NULL", "NULL", "NULL"]));
    t.keys(&["q"]);
    // JSON objects and arrays, and text holding JSON
    let p = t.file("j.csv", "id,obj,arr\n1,\"{\"\"k\"\": 1, \"\"l\"\": 2}\",\"[10, 20]\"\n2,\"{\"\"k\"\": 3}\",\"[]\"\n");
    t.app.open(&p).unwrap();
    t.goto("obj");
    t.keys(&["zM"]);
    assert_eq!((t.strs("obj_key"), t.strs("obj_value")), (v(&["k", "l", "k"]), v(&["1", "2", "3"])));
    t.keys(&["q"]);
    t.goto("arr");
    t.keys(&["zM"]);
    assert_eq!((t.strs("id"), t.strs("arr_item")), (v(&["1", "1"]), v(&["10", "20"])));
    t.keys(&["q"]);
    // a plain column: nothing to unfurl
    t.goto("id");
    t.keys(&["zM"]);
    assert!(t.app.status.contains("nothing to unfurl"), "{}", t.app.status);
}

#[test]
fn selecting_bins_selects_their_rows() {
    let mut t = T::with_csv("freqsel");
    // rows: alice Paris, bob Lyon, carol Paris, dave (no city), eve Lyon
    t.goto("city");
    t.keys(&["F"]);
    assert_eq!(t.strs("city"), v(&["Lyon", "Paris", "NULL"]));
    // s on the Paris bin selects alice and carol in people
    t.keys(&["j", "s"]);
    assert_eq!(t.app.status, "2 rows selected in people");
    t.keys(&["q"]);
    assert_eq!(t.sheet().name, "people");
    assert_eq!(t.sheet().nsel, 2, "the selection stays after closing the frequency sheet");
    t.keys(&["z|", "rowid IN (0, 2)", "Enter"]);
    assert_eq!(t.sheet().nsel, 2, "exactly alice and carol");
    // a row selected by hand is kept when another bin is unselected
    t.keys(&["gk", "j", "s"]); // bob (Lyon)
    assert_eq!(t.sheet().nsel, 3);
    t.keys(&["F", "j", "u", "q"]); // unselect the Paris bin
    assert_eq!(t.sheet().nsel, 1, "only bob is left");
    // after a sort of people, bins still select the right rows (its current table)
    t.goto("name");
    t.keys(&["gu", "]"]);
    t.goto("city");
    t.keys(&["F", "|", "^ly", "Enter"]);
    assert!(t.app.status.ends_with("(2 rows selected in people)"), "{}", t.app.status);
    t.keys(&["q"]);
    let sel: Vec<String> = {
        let s = t.sheet();
        let sql = format!("SELECT name FROM {} WHERE {} ORDER BY rowid", s.table.q(), crate::engine::q(crate::engine::SEL));
        let mut st = t.app.db.conn.prepare(&sql).unwrap();
        st.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
    };
    assert_eq!(sel, v(&["eve", "bob"]), "sorted by name descending");
    // gs / gu on the frequency sheet: all rows
    t.keys(&["F", "gs", "q"]);
    assert_eq!(t.sheet().nsel, 5);
    t.keys(&["F", "gu", "q"]);
    assert_eq!(t.sheet().nsel, 0);
    // a frequency over two key columns
    t.goto("amount");
    t.keys(&["!"]);
    t.goto("city");
    t.keys(&["!", "gF", "/", "Paris", "Enter", "s", "q"]);
    assert_eq!(t.sheet().nsel, 1, "one Paris row per amount bin");
    // the counted sheet closed: selecting bins still works on the frequency sheet itself
    t.keys(&["gu", "F", "S", "Enter"]); // people (first in the list) back on top
    assert_eq!(t.sheet().name, "people");
    t.keys(&["q", "s"]); // close people: the frequency sheet is left
    assert!(t.sheet().name.ends_with("_freq"), "{}", t.sheet().name);
    assert_eq!(t.sheet().nsel, 1, "{}", t.app.status);
}

#[test]
fn prompt_shell_keys_and_history_search() {
    let mut t = T::with_csv("promptkeys");
    // Ctrl-W cuts the last word, Ctrl-A / Ctrl-E move, Ctrl-K cuts to the end
    t.keys(&["X", "SELECT 1 AS wrong", "^w", "right", "Enter"]);
    assert_eq!(t.names(), v(&["right"]));
    t.keys(&["q", "X", "SELECT 2 AS two FROM nowhere", "^a", "^f", "^f", "^f", "^f", "^f", "^f", "^f", "^f", "^f", "^f", "^f", "^f", "^f", "^f", "^f", "^k", "Enter"]);
    assert_eq!(t.names(), v(&["two"]), "{}", t.app.status);
    // Ctrl-R: fuzzy search in this prompt's history, Enter takes the match, Enter again runs it
    t.keys(&["q", "X", "^r", "rgt", "Enter", "Enter"]);
    assert_eq!(t.names(), v(&["right"]));
    // Esc leaves the search with the line as it was
    t.keys(&["q", "X", "SELECT 3 AS three", "^r", "two", "Esc", "Enter"]);
    assert_eq!(t.names(), v(&["three"]));
    // Up in the search goes to the next match
    t.keys(&["q", "X", "^r", "SELECT", "Up", "Enter", "Enter"]);
    // matches, most recent first: three, right (run again just above), two
    assert_eq!(t.names(), v(&["right"]), "the second match");
}

#[test]
fn history_window_is_drawn_above_the_prompt() {
    use crate::app::Popup;
    let mut t = T::with_csv("histwin");
    t.app.prompt_line = Some(("SQL: ".into(), "SELECT 2".into(), 8));
    t.app.prompt_popup = Some(Popup { title: "history · ↑↓".into(), items: v(&["SELECT 2", "SELECT 1"]), sel: 0 });
    t.app.draw();
    let s = t.screen();
    let lines: Vec<&str> = s.lines().collect();
    let n = lines.len();
    // status line (prompt), then the window: bottom border, newest entry, older one, top border
    assert!(lines[n - 1].starts_with("SQL: SELECT 2"), "{s}");
    assert!(lines[n - 2].starts_with('╰'), "{s}");
    assert!(lines[n - 3].contains("SELECT 2") && lines[n - 4].contains("SELECT 1"), "{s}");
    assert!(lines[n - 5].starts_with('╭') && lines[n - 5].contains("history"), "{s}");
}

#[test]
fn freeze_columns() {
    use crate::engine::Src;
    let mut t = T::with_csv("freeze");
    t.goto("amount");
    t.keys(&["=", "amount * 2", "Enter"]);
    // ' adds a frozen copy right after: a table column with the computed values
    t.keys(&["'"]);
    assert_eq!(t.names(), v(&["name", "city", "amount", "amount * 2", "amount * 2_frozen", "price"]));
    let frozen = t.sheet().cols.iter().find(|c| c.name == "amount * 2_frozen").unwrap().clone();
    assert!(matches!(frozen.src, Src::Base(_)));
    assert_eq!(t.strs("amount * 2_frozen"), v(&["20", "6", "14", "14", "2"]));
    assert_eq!(t.names()[t.sheet().cur_col], "amount * 2_frozen", "cursor on the frozen column");
    // frozen values can be edited, unlike the expression
    t.keys(&["e", "^u", "99", "Enter"]);
    assert_eq!(t.strs("amount * 2_frozen")[0], "99");
    // z' replaces the computed column by its values, same name and place
    t.keys(&["h", "z'"]);
    assert_eq!(t.names(), v(&["name", "city", "amount", "amount * 2", "amount * 2_frozen", "price"]));
    assert!(matches!(t.sheet().cols[3].src, Src::Base(_)), "now a table column");
    t.keys(&["e", "^u", "1", "Enter"]);
    assert_eq!(t.strs("amount * 2")[0], "1");
    // z' on a typed column stores the converted values
    t.goto("price");
    t.keys(&["$", "z'"]);
    let price = t.sheet().cols.iter().find(|c| c.name == "price").unwrap().clone();
    assert_eq!((price.cast, price.ty.as_str()), (None, "DOUBLE"));
    assert_eq!(t.strs("price")[0], "1200.5");
    // U undoes a freeze
    t.keys(&["U"]);
    assert_eq!(t.sheet().cols.iter().find(|c| c.name == "price").unwrap().ty, "VARCHAR");
    // a date-time column keeps how it is shown
    let p = t.file("d.csv", "when\n2024-01-02\n2024-03-04 05:06:07.891\n");
    t.app.open(&p).unwrap();
    t.keys(&["@", "z'"]);
    assert_eq!(t.sheet().cols[0].ty, "TIMESTAMP");
    assert_eq!(t.strs("when"), v(&["2024-01-02 00:00:00", "2024-03-04 05:06:07"]));
    // an expression failing on some rows: frozen anyway, those cells empty
    t.keys(&["q"]);
    t.keys(&["=", "CAST(CASE WHEN amount > 5 THEN 'x' ELSE CAST(amount AS VARCHAR) END AS INTEGER)", "Enter", "'"]);
    assert!(t.app.status.contains("cells whose value failed are empty"), "{}", t.app.status);
    let n = t.names()[t.sheet().cur_col].clone();
    assert_eq!(t.strs(&n), v(&["NULL", "3", "NULL", "NULL", "1"]));
}

#[test]
fn history_is_kept_per_kind_of_prompt() {
    let mut t = T::with_csv("histkinds");
    let file = t.dir.join("state/history");
    // a file from before the kinds: full labels; a cell label and a y/n answer are dropped
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "SQL: \tSELECT 9 AS old\nprice: \t$1\nx exists, overwrite? (y/n) \ty\n").unwrap();
    t.app.load_history(file.clone());
    t.keys(&["X", "Up", "Enter"]);
    assert_eq!(t.names(), v(&["old"]), "old SQL entries are found under sql");
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(saved.starts_with("sql\tSELECT 9 AS old") && !saved.contains("price") && !saved.contains("overwrite"), "{saved}");
    // edits of different columns share one history of values
    t.keys(&["q"]);
    t.goto("city");
    t.keys(&["e", "^u", "Rome", "Enter"]);
    t.goto("name");
    t.keys(&["j", "e", "^u", "Up", "Enter"]);
    assert_eq!(t.strs("name")[1], "Rome");
    // a yes/no question is not kept
    let out = format!("{}/o.csv", t.dir.display());
    t.keys(&["^s", "^u", &out, "Enter", "^s", "^u", &out, "Enter", "y", "Enter"]);
    assert!(!std::fs::read_to_string(&file).unwrap().contains("\ty\n"));
}

#[test]
fn undo_keeps_a_bounded_amount_of_old_tables() {
    // in tests the budget is 30 rows of old tables per sheet
    let mut t = T::new("undobudget");
    let csv: String = std::iter::once("n\n".to_string()).chain((0..20).map(|i| format!("{i}\n"))).collect();
    let p = t.file("n.csv", &csv);
    t.app.open(&p).unwrap();
    t.keys(&["]"]);
    assert_eq!(t.sheet().undo.len(), 1);
    // a second sort would keep 2 x 20 rows: the oldest step goes
    t.keys(&["["]);
    assert_eq!(t.sheet().undo.len(), 1);
    t.keys(&["U"]);
    assert_eq!(t.strs("n")[0], "19", "back to the descending sort");
    // ^G tells the steps left and the size of the working database
    t.keys(&["^g"]);
    assert!(t.app.status.contains("0 undo steps") && t.app.status.contains("working database:"), "{}", t.app.status);
}

#[test]
fn a_view_on_top_follows_its_source() {
    let mut t = T::with_csv("viewfresh");
    t.goto("city");
    t.keys(&["|", "lyon", "Enter", "z\""]);
    assert!(t.sheet().table.view);
    assert_eq!(t.sheet().nrows, 2);
    // the source changes while the view stays on top: all rows selected there
    let source = t.app.sheets[0].table.name.clone();
    t.keys(&["X", &format!("UPDATE \"{source}\" SET __rd_sel = true"), "Enter"]);
    assert_eq!(t.sheet().nrows, 5, "recounted without leaving the view");
    assert_eq!(t.strs("name").len(), 5);
    // nothing changed: no recount needed, the count stays
    t.keys(&["j", "j"]);
    assert_eq!(t.sheet().nrows, 5);
}

#[test]
fn cancelling_is_not_an_error() {
    let mut t = T::with_csv("cancel");
    t.keys(&["X", "SELECT 1", "Esc"]);
    assert_eq!((t.app.status.as_str(), t.app.status_err), ("cancelled", false));
    t.keys(&["X", "NOT SQL", "Enter"]);
    assert!(t.app.status_err, "a real error is one");
}
