//! Files, databases and SQL: saving, catalogs, X, extensions, reader options, directories.

use super::*;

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
    // g^S: the settings in a list (Up moves down it, Enter edits one, "save" saves)
    let path = format!("{dir}/semi.csv");
    t.keys(&["g", "^s", "Up", "Enter", "^u", &path, "Enter",
        "Up", "Enter", "^u", ";", "Enter", "Up", "Enter", "^u", "false", "Enter", "Up", "Up", "Enter", "NA", "Enter", "save", "Enter"]);
    assert_eq!(t.app.status, format!("saved {path}"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "eve;Lyon;1\nbob;Lyon;3\ncarol;Paris;7\ndave;NA;7\nalice;Paris;10\n");
    // a .tsv path: the delimiter follows (a tab), the header is on by default
    let path = format!("{dir}/tab.tsv");
    t.keys(&["g", "^s", "Up", "Enter", "^u", &path, "Enter", "save", "Enter"]);
    assert_eq!(std::fs::read_to_string(&path).unwrap().lines().next(), Some("name\tcity\tamount"));
    // Esc closes the list without saving
    t.keys(&["g", "^s", "Esc"]);
    assert_eq!(t.app.status, "cancelled");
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
fn reader_options_per_file() {
    let mut t = T::new("readeropts");
    let p = t.file("a.csv", "x;y\n1;2\n");
    // all_varchar for this file only
    t.app.open_with(&p, Some("delim = ';', all_varchar = true".into())).unwrap();
    assert_eq!(t.sheet().cols[0].ty, "VARCHAR");
    assert_eq!(t.app.opts.reader_opts, None, "the global options are unchanged");
    t.app.open(&p).unwrap();
    assert_eq!(t.sheet().cols[0].ty, "BIGINT", "without the option, DuckDB types the column");
    // zo: the path and settings in a list (typing filters it); a wrong option is reported
    t.keys(&["zo", "Up", "Enter", &p, "Enter", "all", "Enter", "true", "Enter", "open", "Enter"]);
    assert_eq!(t.sheet().cols[0].ty, "VARCHAR");
    assert_eq!(t.names(), v(&["x", "y"]));
    // delimiter and header row set by hand
    let c = t.file("c.txt", "1;2\n3;4\n");
    t.keys(&["zo", "Up", "Enter", &c, "Enter", "Up", "Enter", ";", "Enter", "Up", "Enter", "false", "Enter", "open", "Enter"]);
    assert_eq!((t.names().len(), t.sheet().nrows), (2, 2), "{}", t.app.status);
    t.keys(&["zo", "Up", "Enter", &p, "Enter", "other", "Enter", "nosuch_option = 1", "Enter", "open", "Enter"]);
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
    t.keys(&["q", "q", "j", "j", "j", "z", "Enter", "all", "Enter", "true", "Enter", "open", "Enter"]);
    assert_eq!(t.sheet().cols[0].ty, "VARCHAR");
    t.keys(&["q", "gk", "Enter"]);
    assert!(t.sheet().name.ends_with(&*t.dir.parent().unwrap().file_name().unwrap().to_string_lossy()), "{}", t.sheet().name);
}

#[test]
fn reopening_a_saved_session_script() {
    let mut t = T::with_csv("reopen");
    t.goto("amount");
    t.keys(&["]", "=", "amount * 2", "Enter"]);
    t.goto("price");
    t.keys(&["-"]);
    t.goto("city");
    t.keys(&["^", "^u", "town", "Enter"]);
    let expect_names = t.names();
    let expect_rows = t.strs("name");
    let script = format!("{}/session.sql", t.dir.display());
    t.keys(&["^s", "^u", &script, "Enter"]);
    // opened in the same session: the script's tables (t1, t2...) cannot meet the session's
    t.app.open(&script).unwrap();
    assert_eq!(t.sheet().name, "session");
    assert_eq!(t.names(), expect_names);
    assert_eq!(t.strs("name"), expect_rows);
    assert_eq!(t.strs("amount * 2")[0], "20");
    // its SQL history replays in a fresh DuckDB
    let lines = {
        let s = t.sheet();
        s.sql_lines()
    };
    let (setup, view) = lines.split_at(lines.len() - 1);
    let c = duckdb::Connection::open_in_memory().unwrap();
    c.execute_batch(&setup.join("\n")).unwrap();
    let names: Vec<String> = {
        let mut st = c.prepare(view[0].trim_end_matches(';')).unwrap();
        st.query_map([], |r| r.get::<_, String>(0)).unwrap().collect::<Result<_, _>>().unwrap()
    };
    assert_eq!(names, expect_rows);
    // a script must end with a query
    let bad = t.file("bad.sql", "CREATE TABLE x AS SELECT 1;");
    assert!(t.app.open(&bad).unwrap_err().contains("end with a query"));
}

#[test]
fn bin_selection_replays_without_the_frequency_table() {
    let mut t = T::with_csv("binsql");
    t.goto("city");
    // F, select the first two bins (Lyon, Paris), back to the sheet: its rows are selected
    t.keys(&["F", "s", "s", "q"]);
    assert_eq!(t.sheet().nsel, 4);
    // then a frequency sheet of the selected sheet, like after a manual exploration
    t.goto("amount");
    t.keys(&["F"]);
    let lines = t.sheet().sql_lines();
    assert!(lines.iter().all(|l| !l.contains("FROM \"t2\"")), "{lines:#?}");
    let parent = t.app.sheets[0].table.name.clone();
    // the whole script runs in a fresh DuckDB, the selection included
    let c = duckdb::Connection::open_in_memory().unwrap();
    c.execute_batch(&lines.join("\n")).unwrap();
    let n: i64 = c.query_row(&format!("SELECT count(*) FROM \"{parent}\" WHERE __rd_sel"), [], |r| r.get(0)).unwrap();
    assert_eq!(n, 4);
}

/// Needs the quack extension (downloaded on first use).
#[test]
#[ignore]
fn quack_server_opens_like_a_database() {
    let mut t = T::new("quack");
    let file = t.dir.join("served.duckdb");
    let server = duckdb::Connection::open(&file).unwrap();
    let port = 40000 + std::process::id() % 20000;
    let uri = format!("quack://127.0.0.1:{port}");
    server
        .execute_batch(&format!(
            "INSTALL quack; LOAD quack; CREATE TABLE people AS SELECT range AS id, 'p' || range AS name FROM range(5); \
             CREATE TABLE towns AS SELECT 'Paris' AS town; \
             SELECT * FROM quack_serve('{uri}', disable_ssl := true, token := 'secret-token');"
        ))
        .unwrap();
    t.app.opts.reader_opts = Some("TOKEN 'secret-token', DISABLE_SSL true".into());
    t.app.open(&uri).unwrap();
    // two tables: the list of them, Enter opens one
    assert_eq!(t.strs("name"), v(&["people", "towns"]));
    t.keys(&["Enter"]);
    assert_eq!(t.strs("name"), v(&["p0", "p1", "p2", "p3", "p4"]));
    // the client goes first: a server stopping waits for the clients still attached
    drop(t);
    drop(server);
}

#[test]
fn sessions_are_kept_and_reopened() {
    let mut t = T::with_csv("sessions");
    let dir = t.dir.join("sessions");
    t.app.backup_dir = Some(dir.clone());
    // a sort, a computed column, a frequency sheet on top: written after each command
    t.goto("amount");
    t.keys(&["]", "=", "amount * 2", "Enter"]);
    t.goto("city");
    t.keys(&["F"]);
    let folders: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).collect();
    assert_eq!(folders.len(), 1);
    let mut files: Vec<String> = std::fs::read_dir(&folders[0]).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    files.sort();
    assert_eq!(files.len(), 2, "{files:?}");
    assert!(files[0].starts_with("01-people") && files[1].starts_with("02-"), "{files:?}");
    let names: Vec<String> = t.app.sheets.iter().map(|s| s.name.clone()).collect();
    // quit by mistake: another run reopens the sheets, in their order
    let mut u = T::new("sessions2");
    u.app.backup_dir = Some(dir.clone());
    u.app.restore_session(true).unwrap();
    let got: Vec<String> = u.app.sheets.iter().map(|s| s.name.clone()).collect();
    assert_eq!(got, names);
    assert_eq!(u.strs("city"), t.strs("city"));
    u.keys(&["q"]);
    assert_eq!(u.strs("amount * 2"), ["20", "14", "14", "6", "2"]);
    // zR lists the earlier session, not the one running
    u.keys(&["zR"]);
    let s = u.last_screen.borrow().clone().unwrap();
    let text: String = (0..s.area.height).map(|y| (0..s.area.width).map(|x| s[(x, y)].symbol()).collect::<String>()).collect();
    assert!(text.contains("UTC  people,") && text.contains("1/1"), "{text}");
}
