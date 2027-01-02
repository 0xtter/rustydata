//! Plugins (a plugin file, repositories and their cache, the bundled text), categories of rows,
//! time zones. The field-specific plugins test themselves (rustydata --check-plugin).

use super::*;

#[test]
fn plugin_file_and_keys() {
    let mut t = T::with_csv("pluginfile");
    let yaml = "name: mine\nmacros:\n  - name: shout\n    args: [s]\n    sql: upper(s) || '!'\ncommands:\n  - name: shout-col\n    key: zK\n    column: shout({col})\n  - name: select-value\n    key: zJ\n    ask: [\"value: \"]\n    select: \"{col} = {1}\"\n  - name: same-city\n    key: gK\n    open: \"SELECT name FROM {table} WHERE city = {value} ORDER BY name\"\n";
    let p = t.file("mine.yaml", yaml);
    t.app.plugin_dir = Some(t.dir.clone());
    // by name in the plugins folder
    t.app.load_plugin("mine").unwrap();
    t.goto("name");
    t.keys(&["zK"]);
    assert_eq!(t.strs("name_shout-col"), ["ALICE!", "BOB!", "CAROL!", "DAVE!", "EVE!"]);
    t.goto("city");
    t.keys(&["zJ", "Lyon", "Enter"]);
    assert_eq!(t.sheet().nsel, 2, "{}", t.app.status);
    t.keys(&["gK"]);
    assert_eq!(t.strs("name"), ["alice", "carol"]);
    // loaded again from its file: replaced, not doubled
    t.app.load_plugin(&p).unwrap();
    assert_eq!(t.app.plugins.len(), 1);
    // the Ext menu lists it, and the palette its commands
    t.keys(&["q", " ", "shout-col"]);
    let s = t.last_screen.borrow().clone().unwrap();
    let text: String = (0..s.area.height).map(|y| (0..s.area.width).map(|x| s[(x, y)].symbol()).collect::<String>()).collect();
    assert!(text.contains("plugin mine"), "{text}");
    assert!(t.app.load_plugin("nope").unwrap_err().contains("not bundled (text)"));
}

#[test]
fn categories_of_rows() {
    let mut t = T::with_csv("cats");
    // a new category for the cursor row: the column appears, the row is colored
    t.keys(&["j", "b", "suspicious", "Enter"]);
    assert_eq!(t.strs("category"), ["NULL", "suspicious", "NULL", "NULL", "NULL"]);
    assert_eq!(t.names()[0], "category", "shown first");
    // selected rows (s selects and moves down): an existing category picked by a part of its name
    t.keys(&["gk", "s", "j", "s", "gb", "susp", "Up", "Enter"]);
    assert_eq!(t.strs("category"), ["suspicious", "suspicious", "suspicious", "NULL", "NULL"]);
    t.keys(&["gu", "gj", "b", "benign", "Enter"]);
    assert_eq!(t.strs("category")[4], "benign");
    assert_eq!(t.app.categories, ["suspicious", "benign"]);
    // each category its color: in the gutter and the category cell
    let buf = t.buffer();
    let gutter = |y: u16| (buf[(0, y)].symbol().to_string(), buf[(0, y)].fg);
    assert_eq!(gutter(2).0, "▌");
    assert_ne!(gutter(2).1, buf[(2, 6)].bg);
    assert_eq!(buf[(2, 2)].bg, gutter(2).1);
    // (none): out of the category; undo puts it back
    t.keys(&["b", "(none)", "Enter"]);
    assert_eq!(t.strs("category")[4], "NULL");
    t.keys(&["U"]);
    assert_eq!(t.strs("category")[4], "benign");
}

#[test]
fn utc_times() {
    let mut t = T::new("utc");
    let p = t.file("t.csv", "t\n2024-03-01 10:00:00\n2024-03-01T10:00:00+02:00\n");
    t.app.open(&p).unwrap();
    t.keys(&["z@"]);
    // without zT: shown in UTC; a written offset is kept
    assert_eq!(t.strs("t"), ["2024-03-01 10:00:00 +00", "2024-03-01 08:00:00 +00"]);
}

/// zT needs DuckDB's icu extension (downloaded once): `cargo test -- --ignored`.
#[test]
#[ignore]
fn time_zone() {
    let mut t = T::new("tz");
    let p = t.file("t.csv", "t\n2024-03-01 10:00:00\n");
    t.app.open(&p).unwrap();
    t.keys(&["z@"]);
    t.app.use_timezone("Europe/Paris").unwrap();
    t.app.draw();
    assert_eq!(t.strs("t"), ["2024-03-01 11:00:00 +01"]);
    t.keys(&["zT", "Asia/Tokyo", "Enter"]);
    assert_eq!(t.strs("t"), ["2024-03-01 19:00:00 +09"]);
}

#[test]
fn open_as_from_a_directory() {
    let mut t = T::new("openas");
    t.file("notes.txt", "first line, with a comma\nsecond\n");
    t.file("other.txt", "x\n");
    let dir = t.dir.to_string_lossy().into_owned();
    t.app.open(&dir).unwrap();
    // the cursor on notes.txt: O, a format from the list, no path to type
    let row = t.strs("name").iter().position(|n| n == "notes.txt").unwrap();
    t.app.sheets.last_mut().unwrap().cur_row = row as u64;
    t.keys(&["O", "lines", "Enter"]);
    assert_eq!(t.strs("line"), ["first line, with a comma", "second"], "{}", t.app.status);
    // the selected files, each as a sheet; a built-in reader too
    t.keys(&["q"]);
    let first = t.strs("name").iter().position(|n| n == "notes.txt").unwrap().min(t.strs("name").iter().position(|n| n == "other.txt").unwrap());
    t.app.sheets.last_mut().unwrap().cur_row = first as u64;
    t.keys(&["s", "s"]);
    let n = t.app.sheets.len();
    t.keys(&["O", "csv  (built", "Enter"]);
    assert_eq!(t.app.sheets.len(), n + 2, "{}", t.app.status);
}

/// A plugin repository (a folder here; a URL works the same): an index.yaml and a plugin that
/// requires the bundled text plugin and recognizes its files by their content.
fn repo(t: &T) -> String {
    let dir = t.dir.join("repo");
    std::fs::create_dir_all(dir.join("plugins")).unwrap();
    std::fs::write(dir.join("index.yaml"), "plugins:\n  - name: keyval\n    file: plugins/keyval.yaml\n    description: key=value lines\n").unwrap();
    let plugin = "name: keyval\ndescription: key=value lines\nrequires: [text]\nmacros:\n  - name: read_keyval\n    args: [path]\n    table: SELECT kv_json(line)->>'user' AS user FROM read_lines(path)\nformats:\n  - name: keyval\n    macro: read_keyval\n    detect: '^user=\\w+ '\n";
    std::fs::write(dir.join("plugins/keyval.yaml"), plugin).unwrap();
    dir.to_string_lossy().into_owned()
}

fn last_text(t: &T) -> String {
    let s = t.last_screen.borrow().clone().unwrap();
    (0..s.area.height).map(|y| (0..s.area.width).map(|x| s[(x, y)].symbol()).collect::<String>() + "\n").collect()
}

#[test]
fn plugins_from_a_repository() {
    let mut t = T::sized("repos", 140, 20);
    let repo = repo(&t);
    let cache = t.dir.join("cache");
    t.app.plugin_repos = vec![repo.clone()];
    t.app.plugin_cache = Some(cache.clone());
    let p = t.file("a.csv", "x\n1\n");
    t.app.open(&p).unwrap();
    // zL: the repository's plugins and the bundled ones
    t.keys(&["zL"]);
    let s = last_text(&t);
    assert!(s.contains("keyval") && s.contains("key=value lines") && s.contains("[bundled]"), "{s}");
    // Enter downloads it (kept in the cache) and loads it, the plugin it requires first
    t.keys(&["zL", "keyval", "Enter"]);
    let names: Vec<&str> = t.app.plugins.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["text", "keyval"], "{}", t.app.status);
    assert!(cache.join("keyval.yaml").is_file());
    // another run, no repository reachable: the downloaded plugin opens its files by their content
    let mut u = T::new("repos2");
    u.app.plugin_cache = Some(cache.clone());
    let f = u.file("who.txt", "user=alice id=1\nuser=bob id=2\n");
    u.app.open(&f).unwrap();
    assert_eq!(u.strs("user"), ["alice", "bob"]);
    assert!(u.app.status.starts_with("read as keyval (plugin keyval"), "{}", u.app.status);
    // a repository that cannot be reached is said; the others are listed
    t.app.plugin_repos = vec![t.dir.join("nowhere").to_string_lossy().into_owned(), repo];
    t.keys(&["zL"]);
    let s = last_text(&t);
    assert!(s.contains("not reached") && s.contains("keyval"), "{s}");
    // by name (-p, plugins: in config.yaml): the plugins folder first, then bundled, cache, repositories
    t.app.plugin_dir = Some(t.dir.clone());
    t.file("keyval.yaml", "name: keyval\ndescription: my own\n");
    t.app.load_plugin("keyval").unwrap();
    assert_eq!(t.app.plugins.iter().find(|p| p.name == "keyval").unwrap().description, "my own");
}

#[test]
fn a_log_opens_with_nothing_downloaded_before() {
    let mut t = T::new("sync");
    let repo = repo(&t);
    let cache = t.dir.join("cache");
    t.app.plugin_repos = vec![repo];
    t.app.plugin_cache = Some(cache.clone());
    // a CSV does not reach the repositories
    let c = t.file("a.csv", "x\n1\n");
    t.app.open(&c).unwrap();
    assert!(!cache.exists());
    // a file no local plugin knows: the repositories' plugins come into the cache, one opens it
    let f = t.file("who.log", "user=alice id=1\nuser=bob id=2\n");
    t.app.open(&f).unwrap();
    assert_eq!(t.strs("user"), ["alice", "bob"], "{}", t.app.status);
    assert!(cache.join("keyval.yaml").is_file() && cache.join(".synced").is_file());
    // once a day: another run does not download again
    std::fs::remove_file(cache.join("keyval.yaml")).unwrap();
    let mut u = T::new("sync2");
    u.app.plugin_repos = t.app.plugin_repos.clone();
    u.app.plugin_cache = Some(cache.clone());
    let g = u.file("other.log", "nothing known\n");
    u.app.open(&g).unwrap();
    assert!(!cache.join("keyval.yaml").exists(), "not downloaded again: the cache is fresh");
}

/// The default repository on GitHub: `cargo test -- --ignored` (network).
#[test]
#[ignore]
fn audit_log_from_the_default_repository() {
    let mut t = T::new("github");
    t.app.plugin_repos = vec![crate::plugin::DEFAULT_REPO.to_string()];
    t.app.plugin_cache = Some(t.dir.join("cache"));
    let f = t.file("audit.log", "type=USER_LOGIN msg=audit(1709287200.123:456): pid=1 uid=0 msg='op=login acct=\"root\" res=failed'\n");
    t.app.open(&f).unwrap();
    assert!(t.app.status.starts_with("read as auditd (plugin logs"), "{}", t.app.status);
    assert_eq!(t.strs("type"), ["USER_LOGIN"]);
}
