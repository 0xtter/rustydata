//! Loading, drawing, moving, keys, large tables.

use super::*;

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
fn shift_arrows_move_columns() {
    let mut t = T::with_csv("shiftmove");
    t.keys(&["S-Right"]);
    assert_eq!(t.names(), v(&["city", "name", "amount", "price"]));
    assert_eq!(t.sheet().cur_col, 1, "the cursor follows the column");
    t.keys(&["S-Right", "S-Left", "S-Left"]);
    assert_eq!(t.names(), v(&["name", "city", "amount", "price"]));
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
