//! Menus, prompts, history.

use super::*;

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
    t.keys(&["F10", "Left", "Down", "Down", "Enter"]); // Help: the two palettes, then the list of commands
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
fn backspace_menu_does_not_inherit_row_colors() {
    use ratatui::style::Color;
    let mut t = T::with_csv("menucolor");
    // cursor on row 0 (screen row 2) has the gray band; the menu box covers it
    t.keys(&["Bksp", "Down"]);
    assert_eq!(t.app.menu, Some(vec![0, 1]));
    let buf = t.buffer();
    // the cursor row: where the gray band is, beside the menu
    let band = (1..buf.area.height).find(|&y| buf[(buf.area.width - 1, y)].bg == Color::DarkGray).expect("a cursor band");
    // the menu box on that row: between its two (blue) borders
    let borders: Vec<u16> = (0..buf.area.width).filter(|&x| buf[(x, band)].symbol() == "│" && buf[(x, band)].fg == Color::Blue).collect();
    assert_eq!(borders.len(), 2, "the menu box crosses the cursor row");
    let inside: Vec<&ratatui::buffer::Cell> = (borders[0] + 1..borders[1]).map(|x| &buf[(x, band)]).collect();
    assert!(inside.iter().any(|c| c.symbol() != " "), "an entry is drawn there");
    // that entry is not the selected one: none of its cells keeps the band's gray
    assert!(inside.iter().all(|c| c.bg == Color::Reset), "menu text must not keep the cursor band");
    t.keys(&["Bksp"]);
    assert_eq!(t.app.menu, None, "Backspace closes it again");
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
fn command_palette() {
    let mut t = T::with_csv("palette");
    t.goto("amount");
    // Space, a few letters (spaces ignored), Enter: the best match runs
    t.keys(&[" ", "sort desc", "Enter"]);
    assert_eq!(t.strs("amount"), v(&["10", "7", "7", "3", "1"]));
    // a word of the description works too: "frequency" finds freq-col
    t.keys(&[" ", "frequency table of this", "Enter"]);
    assert!(t.sheet().name.ends_with("_freq"), "{}", t.sheet().name);
    // Esc closes it without running anything
    t.keys(&["q", " ", "quit", "Esc"]);
    assert_eq!((t.app.sheets.len(), t.app.prompt_popup.is_none()), (1, true));}

#[test]
fn mouse_clicks_and_wheel() {
    use ratatui::crossterm::event::{MouseButton, MouseEventKind as M};
    let mut t = T::with_csv("mouse");
    t.keys(&[]);
    let line = |t: &T, y: usize| t.screen().lines().nth(y).unwrap().to_string();
    let x_of = |s: &str, word: &str| s[..s.find(word).unwrap()].chars().count() as u16;
    // a click on a cell: that row and that column (rows start on screen line 2)
    let header = line(&t, 1);
    t.mouse(M::Down(MouseButton::Left), x_of(&header, "city") + 1, 4);
    assert_eq!((t.sheet().cur_row, t.names()[t.sheet().cur_col].as_str()), (2, "city"));
    // a click on a header: that column, same row
    t.mouse(M::Down(MouseButton::Left), x_of(&header, "price") + 1, 1);
    assert_eq!((t.sheet().cur_row, t.names()[t.sheet().cur_col].as_str()), (2, "price"));
    // the wheel moves the cursor
    t.mouse(M::ScrollUp, 10, 5);
    assert_eq!(t.sheet().cur_row, 0);
    t.mouse(M::ScrollDown, 10, 5);
    assert_eq!(t.sheet().cur_row, 3);
    // the menu bar: a click opens a category, a click on an entry runs it
    t.goto("amount");
    let bar = line(&t, 0);
    t.mouse(M::Down(MouseButton::Left), x_of(&bar, "Sort") + 1, 0);
    assert_eq!(t.app.menu, Some(vec![6, 0]));
    let descending = t.screen().lines().position(|l| l.contains("sort descending by this column")).unwrap() as u16;
    let x = x_of(&line(&t, descending as usize), "sort descending");
    t.mouse(M::Down(MouseButton::Left), x, descending);
    assert_eq!(t.app.menu, None);
    assert_eq!(t.strs("amount"), v(&["10", "7", "7", "3", "1"]));
    // a click on a submenu opens it; a click elsewhere closes the menu
    let bar = line(&t, 0);
    t.mouse(M::Down(MouseButton::Left), x_of(&bar, "Column") + 1, 0);
    let ty = t.screen().lines().position(|l| l.contains("Type and format")).unwrap() as u16;
    t.mouse(M::Down(MouseButton::Left), x_of(&line(&t, ty as usize), "Type and format"), ty);
    assert_eq!(t.app.menu, Some(vec![3, 2, 0]));
    t.mouse(M::Down(MouseButton::Left), 0, 18);
    assert_eq!(t.app.menu, None);
    // the wheel in a menu moves its selection
    t.mouse(M::Down(MouseButton::Left), x_of(&bar, "Sort") + 1, 0);
    t.mouse(M::ScrollDown, 50, 5);
    assert_eq!(t.app.menu, Some(vec![6, 1]));
}

#[test]
fn graphs_follow_the_key_columns() {
    let mut t = T::with_csv("graphs");
    // no key: the distribution, in bins for a number; q closes it
    t.goto("amount");
    t.keys(&["."]);
    assert!(t.screen().contains("amount: distribution"), "{}", t.screen());
    assert_eq!(t.app.status, "q or Esc closes the graph");
    t.keys(&["j"]);
    assert!(t.app.graph.is_some(), "other keys leave the graph open");
    t.keys(&["q"]);
    assert!(t.app.graph.is_none() && t.screen().contains("alice"));
    // text: its most frequent values
    t.goto("city");
    t.keys(&["."]);
    let s = t.screen();
    assert!(s.contains("city: distribution") && s.contains("Paris") && s.contains("Lyon"), "{s}");
    // a text key: bars of the column's aggregator (sum by default) per value
    t.keys(&["Esc", "!"]);
    t.goto("amount");
    t.keys(&["."]);
    let s = t.screen();
    assert!(s.contains("sum amount by city") && s.contains("17") && s.contains("Paris"), "{s}");
    // the same frame as every graph: a cursor (↓) and the panel with its bar's value and share
    t.keys(&["Down"]);
    let (_, groups, cur) = intervals(&t);
    assert_eq!(cur, 1);
    let s = t.screen();
    assert!(s.contains("bar 2 of 3") && s.contains(&groups[1].0) && s.contains("q close"), "{s}");
    // several aggregators on the column: one series each (Paris: mean 8.5, max 10)
    t.keys(&["q", "+", "mean", "Enter", "+", "max", "Enter", "."]);
    let s = t.screen();
    assert!(s.contains("mean amount, max amount by city") && s.contains("8.50") && s.contains("10"), "{s}");
    t.keys(&["q", "+", "mean", "Enter", "+", "max", "Enter"]);
    // a number key: points, one series per value of the other key (city)
    t.goto("price");
    t.keys(&["$"]);
    t.goto("amount");
    t.keys(&["!"]);
    t.goto("price");
    t.keys(&["."]);
    let s = t.screen();
    assert!(s.contains("price by amount") && s.contains("Paris") && s.contains("Lyon"), "{s}");
    assert!(s.chars().any(|c| ('\u{2801}'..='\u{28ff}').contains(&c)), "braille points: {s}");
    // g.: every numeric column (price only, amount is the key)
    t.keys(&["q", "g."]);
    assert!(t.screen().contains("price by amount"), "{}", t.screen());
    // a text column against a number key: the rows per interval of the key, one color per name
    t.keys(&["q"]);
    t.goto("name");
    t.keys(&["."]);
    assert!(t.screen().contains("rows per 1 of amount, by name"), "{}", t.screen());
    // zoom on numbers: 1, 2, 5 times a power of ten
    t.keys(&["-", "-"]);
    assert!(t.screen().contains("rows per 5 of amount"), "{}", t.screen());
    t.keys(&["+", "+", "+"]);
    assert!(t.screen().contains("rows per 0.5 of amount"), "{}", t.screen());
    // z.: the settings in a list (typing filters it), kept for the session: a distribution even
    // with keys, 2 bars, in label order (all names count 1: alice and bob)
    t.keys(&["q", "z.", "Up", "Enter", "distribution", "Enter", "bars shown", "Enter", "^u", "2", "Enter", "sorted", "Enter", "label", "Enter", "plot", "Enter"]);
    let s = t.screen();
    assert!(s.contains("name: distribution") && s.contains("alice") && s.contains("bob") && !s.contains("carol"), "{s}");
    t.keys(&["q", "."]);
    assert!(t.screen().contains("name: distribution"), "kept for .: {}", t.screen());
    // a count that is not a number
    t.keys(&["q", "z.", "bars shown", "Enter", "^u", "x", "Enter", "plot", "Enter"]);
    assert!(t.app.status.contains("bars shown: a number above 0"), "{}", t.app.status);
}


/// The current graph: its series, (label, values) per group and the cursor.
fn intervals(t: &T) -> (Vec<String>, Vec<(String, Vec<f64>)>, usize) {
    match &t.app.graph {
        Some(g) => (g.series.clone(), g.groups.clone(), g.cur),
        None => panic!("no graph: {}", t.screen()),
    }
}

#[test]
fn interval_charts_over_a_date() {
    let mut t = T::new("intervals");
    let p = t.file("ev.csv", "day,type,ms\n2024-01-01,err,10\n2024-01-01,ok,20\n2024-01-01,ok,30\n2024-01-03,err,40\n2024-01-04,warn,50\n");
    t.app.open(&p).unwrap();
    // the date column alone: rows over time, one series
    t.goto("day");
    t.keys(&["."]);
    let (series, groups, _) = intervals(&t);
    assert_eq!(series, ["rows"]);
    assert_eq!(groups.iter().map(|g| g.1[0]).sum::<f64>(), 5.0);
    assert!(t.screen().contains("rows per 6 hours of day"), "{}", t.screen());
    // a date key and a text column: one color per type; the panel lists the cursor's interval
    t.keys(&["q", "!"]);
    t.goto("type");
    t.keys(&["z.", "interval", "Enter", "^u", "day", "Enter", "plot", "Enter"]);
    let (series, groups, cur) = intervals(&t);
    assert_eq!(series, ["err", "ok", "warn"]);
    let days: Vec<(&str, &[f64])> = groups.iter().map(|g| (g.0.as_str(), g.1.as_slice())).collect();
    assert_eq!(days, [("2024-01-01", &[1.0, 2.0, 0.0][..]), ("2024-01-02", &[0.0, 0.0, 0.0]), ("2024-01-03", &[1.0, 0.0, 0.0]), ("2024-01-04", &[0.0, 0.0, 1.0])]);
    assert_eq!(cur, 0);
    let s = t.screen();
    assert!(s.contains("rows per day of day, by type") && s.contains("rows: 3") && s.contains(" 67%") && s.contains("▲"), "{s}");
    // → moves the cursor: the panel follows
    t.keys(&["Right", "Right"]);
    assert_eq!(intervals(&t).2, 2);
    assert!(t.screen().contains("until 2024-01-04") && t.screen().contains("rows: 1"), "{}", t.screen());
    // + and -: a shorter or longer interval, the cursor on the same date
    t.keys(&["Tab", "+"]);
    let (series, groups, cur) = intervals(&t);
    assert_eq!((groups[cur].0.as_str(), t.app.graph.as_ref().unwrap().sel), ("2024-01-03 00:00", Some(0)));
    assert_eq!(series[0], "err");
    assert!(t.screen().contains("rows per 12 hours of day") && t.screen().contains("+/- zoom"), "{}", t.screen());
    t.keys(&["-", "-"]);
    let (_, groups, cur) = intervals(&t);
    assert_eq!((groups.len(), cur, t.app.status.as_str()), (1, 0, "interval: 7 days"));
    t.keys(&["-", "-", "-", "-", "-"]);
    assert_eq!(t.app.status, "interval: 2 years");
    t.keys(&["Esc"]);
    // 2 series: the rest is "(other)"; cumulative adds up
    t.keys(&["q", "z.", "series shown", "Enter", "^u", "2", "Enter", "cumulative", "Enter", "true", "Enter", "plot", "Enter"]);
    let (series, groups, _) = intervals(&t);
    assert_eq!(series, ["err", "ok", "(other)"]);
    assert_eq!(groups.last().unwrap().1, [2.0, 2.0, 1.0]);
    // lines, one color per type
    t.keys(&["q", "z.", "cumulative", "Enter", "false", "Enter", "intervals drawn", "Enter", "lines", "Enter", "plot", "Enter"]);
    let s = t.screen();
    assert!(s.chars().any(|c| ('\u{2801}'..='\u{28ff}').contains(&c)) && s.contains("■ err"), "{s}");
    // 100% bars: the panel keeps the true values
    t.keys(&["q", "z.", "intervals drawn", "Enter", "100%", "Enter", "plot", "Enter"]);
    assert!(t.screen().contains("100"), "{}", t.screen());
    // overlaid bars: each from 0, so the axis goes to the largest value (2), not the total (3)
    t.keys(&["q", "z.", "intervals drawn", "Enter", "overlaid", "Enter", "plot", "Enter"]);
    assert!(t.screen().contains("1.5"), "{}", t.screen());
    // a few integers (codes: HTTP status, event id...): one color each, like text
    t.keys(&["q", "z.", "intervals drawn", "Enter", "auto", "Enter", "plot", "Enter", "q"]);
    t.goto("ms");
    t.keys(&["z.", "chart", "Enter", "intervals", "Enter", "plot", "Enter"]);
    let (series, groups, _) = intervals(&t);
    assert_eq!((series, groups[0].1.iter().sum::<f64>()), (v(&["10", "20", "(other)"]), 3.0), "2 series shown, set above");
    // a numeric column summed when asked (by the other keys: none), its mean as lines
    t.keys(&["q", "z.", "interval value", "Enter", "sum", "Enter", "plot", "Enter"]);
    let (series, groups, _) = intervals(&t);
    assert_eq!((series[0].as_str(), groups[0].1[0]), ("sum ms", 60.0));
    t.keys(&["q", "z.", "interval value", "Enter", "mean", "Enter", "plot", "Enter"]);
    let (_, groups, _) = intervals(&t);
    assert_eq!(groups[0].1[0], 20.0);
    assert!(groups[1].1[0].is_nan(), "no row: no mean");
    // count distinct, of any column: 2 types the first day
    t.keys(&["q", "z.", "interval value", "Enter", "count distinct", "Enter", "plot", "Enter", "q"]);
    t.goto("type");
    t.keys(&["."]);
    let (series, groups, _) = intervals(&t);
    assert_eq!((series[0].as_str(), groups[0].1[0]), ("distinct type", 2.0), "{}", t.app.status);
    t.keys(&["q", "z.", "interval value", "Enter", "auto", "Enter", "plot", "Enter"]);
    // too many intervals
    t.keys(&["q", "z.", "interval", "Enter", "^u", "1 second", "Enter", "plot", "Enter"]);
    assert!(t.app.status.contains("more than 1000 intervals"), "{}", t.app.status);
}

#[test]
fn interval_legend_scrolls() {
    let mut t = T::new("legend");
    let rows: String = (0..30).map(|i| format!("2024-01-01,type{i:02}\n")).collect();
    let p = t.file("ev.csv", &format!("day,type\n{rows}"));
    t.app.open(&p).unwrap();
    t.goto("day");
    t.keys(&["!"]);
    t.goto("type");
    t.keys(&["z.", "series shown", "Enter", "^u", "40", "Enter", "plot", "Enter"]);
    let s = t.screen();
    assert!(s.contains("type00") && !s.contains("type29") && s.contains("↓"), "{s}");
    t.keys(&["PgDn", "PgDn", "PgDn", "PgDn"]);
    let s = t.screen();
    assert!(s.contains("type29") && s.contains("↑"), "{s}");
}

#[test]
fn graph_rows_and_save() {
    let mut t = T::with_csv("graphrows");
    // Enter on a bar: its rows as a sheet (as many as a count says); q: back to the graph
    let check = |t: &mut T, moves: &[&str]| {
        t.keys(moves);
        let g = t.app.graph.as_ref().unwrap_or_else(|| panic!("no graph: {}", t.screen()));
        let (cur, want) = (g.cur, (g.series[0] == "rows").then_some(g.groups[g.cur].1[0]));
        t.keys(&["Enter"]);
        assert!(t.app.graph.is_none(), "{}", t.app.status);
        assert!(want.is_none_or(|n| n == t.sheet().nrows as f64), "{}", t.app.status);
        let rows = t.strs("name");
        t.keys(&["q"]);
        assert_eq!(t.app.graph.as_ref().map(|g| g.cur), Some(cur), "back to the graph, on the same bar");
        rows
    };
    // a text column: its values
    t.goto("city");
    assert_eq!(check(&mut t, &["."]), ["bob", "eve"]);
    // a number: its bins (one per value from 1 to 10): 7
    t.keys(&["q"]);
    t.goto("amount");
    assert_eq!(check(&mut t, &[".", "j", "j", "j", "j", "j", "j"]), ["carol", "dave"]);
    // bars by a key: that key's rows
    t.keys(&["q"]);
    t.goto("city");
    t.keys(&["!"]);
    t.goto("amount");
    let rows = check(&mut t, &["."]);
    assert_eq!(rows, ["alice", "carol"], "Paris: the largest sum first");
    // s: the graph as an SVG image
    let path = t.dir.join("g.svg");
    t.keys(&["s", "^u", path.to_str().unwrap(), "Enter"]);
    assert!(std::fs::read_to_string(&path).unwrap().starts_with("<svg"), "{}", t.app.status);
    assert!(t.app.graph.is_some());
}

#[test]
fn rows_of_every_bin_of_decimals() {
    let mut t = T::new("decbins");
    let p = t.file("x.csv", "x\n0.1\n0.25\n0.7\n1.3\n1.3\n0.333\n");
    t.app.open(&p).unwrap();
    t.keys(&["."]);
    let n = t.app.graph.as_ref().unwrap().groups.len();
    let mut total = 0;
    for _ in 0..n {
        let g = t.app.graph.as_ref().unwrap();
        let want = g.groups[g.cur].1[0];
        t.keys(&["Enter"]);
        assert_eq!(t.sheet().nrows as f64, want, "bin {}", t.app.status);
        total += t.sheet().nrows;
        t.keys(&["q", "j"]);
    }
    assert_eq!(total, 6, "every row in one bin");
}

#[test]
fn interval_rows_of_a_series() {
    let mut t = T::new("intervalrows");
    let p = t.file("ev.csv", "day,type\n2024-01-01,err\n2024-01-01,ok\n2024-01-01,ok\n2024-01-03,err\n");
    t.app.open(&p).unwrap();
    t.goto("day");
    t.keys(&["!"]);
    t.goto("type");
    t.keys(&["z.", "interval", "Enter", "^u", "day", "Enter", "plot", "Enter"]);
    // the first day: all its rows, then only the picked series ("ok", the second)
    t.keys(&["Enter"]);
    assert_eq!(t.strs("type"), ["err", "ok", "ok"]);
    t.keys(&["q", "Tab", "Tab", "Enter"]);
    assert_eq!(t.strs("type"), ["ok", "ok"]);
    t.keys(&["q", "Right", "Right", "Enter"]);
    assert_eq!(t.sheet().nrows, 0, "no ok on the third day");
}

#[test]
fn lists_say_what_is_out_of_view() {
    let mut t = T::sized("listmore", 100, 12);
    let p = t.file("a.csv", "a\n1\n");
    t.app.open(&p).unwrap();
    // 12 settings and "plot" on 8 rows: the 5 at the top are out of view
    t.keys(&["z."]);
    let s = t.last_screen.borrow().clone().unwrap();
    let text: String = (0..s.area.height).map(|y| (0..s.area.width).map(|x| s[(x, y)].symbol()).collect::<String>() + "\n").collect();
    assert!(text.contains("↑ 5 more") && text.matches("more").count() == 1, "{text}");
    t.keys(&["z.", "Up", "Up", "Up", "Up", "Up", "Up", "Up", "Up", "Up", "Up", "Up", "Up"]);
    let s = t.last_screen.borrow().clone().unwrap();
    let text: String = (0..s.area.height).map(|y| (0..s.area.width).map(|x| s[(x, y)].symbol()).collect::<String>() + "\n").collect();
    assert!(text.contains("↓ 5 more") && text.matches("more").count() == 1, "{text}");
}

#[test]
fn interval_series_picked_and_half_lines() {
    let mut t = T::new("pick");
    let rows: String = (0..30).map(|i| format!("2024-01-01,type{i:02}\n")).collect();
    let p = t.file("ev.csv", &format!("day,type\n{rows}"));
    t.app.open(&p).unwrap();
    t.goto("day");
    t.keys(&["!"]);
    t.goto("type");
    t.keys(&["z.", "series shown", "Enter", "^u", "40", "Enter", "plot", "Enter"]);
    // 30 series of one row on about 14 lines: two per line
    let s = t.screen();
    assert!(s.contains('▄') && s.contains("Tab series"), "{s}");
    let sel = |t: &T| t.app.graph.as_ref().unwrap().sel;
    t.keys(&["Tab", "Tab"]);
    assert_eq!(sel(&t), Some(1));
    // backwards from none: the last one, scrolled into the panel
    t.keys(&["Esc", "S-Tab"]);
    assert_eq!(sel(&t), Some(29));
    assert!(t.screen().contains("type29"), "{}", t.screen());
    let g = t.app.graph.as_ref().unwrap();
    assert!((0..30).all(|i| (g.color(i) == ratatui::style::Color::DarkGray) == (i != 29)));
    // Esc: all the series again, then closes
    t.keys(&["Esc"]);
    assert!(t.app.graph.as_ref().is_some_and(|g| g.sel.is_none()));
    t.keys(&["Esc"]);
    assert!(t.app.graph.is_none());
}

#[test]
fn small_terminals_do_not_crash() {
    // a graph's panel, lists and menus, down to a few columns and lines
    for (w, h) in [(63, 20), (55, 12), (40, 10), (25, 6), (12, 4)] {
        let mut t = T::sized("small", w, h);
        let p = t.file("e.csv", "day,type\n2024-01-01,a\n2024-01-02,b\n");
        t.app.open(&p).unwrap();
        t.goto("day");
        t.keys(&["!", "l", "."]);
        t.keys(&["q", "z."]);
        t.keys(&["F10", "Down"]);
    }
}

#[test]
fn interval_value_of_another_column() {
    let mut t = T::new("valuecol");
    let p = t.file("w.csv", "day,status,ip,bytes\n2024-01-01,200,1.1.1.1,10\n2024-01-01,200,1.1.1.1,20\n2024-01-01,200,2.2.2.2,5\n2024-01-01,404,3.3.3.3,1\n2024-01-02,404,3.3.3.3,7\n");
    t.app.open(&p).unwrap();
    t.goto("day");
    t.keys(&["!"]);
    // colors by status (the cursor), distinct IPs per day: the value column, picked from the columns
    t.goto("status");
    t.keys(&["z.", "interval", "Enter", "^u", "day", "Enter", "value column", "Enter", "ip", "Enter", "interval value", "Enter", "count distinct", "Enter", "plot", "Enter"]);
    let (series, groups, _) = intervals(&t);
    assert_eq!(series, ["200", "404"], "{}", t.app.status);
    assert_eq!(groups[0].1, [2.0, 1.0]);
    assert!(t.screen().contains("distinct ip per day of day, by status"), "{}", t.screen());
    // auto: a text column is counted distinct, a number added up
    t.keys(&["q", "z.", "interval value", "Enter", "auto", "Enter", "plot", "Enter"]);
    assert_eq!(intervals(&t).1[0].1, [2.0, 1.0]);
    t.keys(&["q", "z.", "value column", "Enter", "bytes", "Enter", "plot", "Enter"]);
    assert_eq!(intervals(&t).1[0].1, [35.0, 1.0]);
    // (cursor): as before, the rows by status
    t.keys(&["q", "z.", "value column", "Enter", "(cursor)", "Enter", "plot", "Enter"]);
    assert_eq!(intervals(&t).1[0].1, [3.0, 1.0]);
}
