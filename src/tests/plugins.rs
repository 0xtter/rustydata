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


/// The default repository on GitHub: `cargo test -- --ignored` (network).
#[test]
#[ignore]
fn audit_log_from_the_default_repository() {
    let mut t = T::new("github");
    t.app.plugin_repos = vec![crate::plugin::DEFAULT_REPO.to_string()];
    t.app.plugin_cache = Some(t.dir.join("cache"));
    // what rustydata does at start
    assert_eq!(t.app.update_plugins(false), Vec::<String>::new());
    let f = t.file("audit.log", "type=USER_LOGIN msg=audit(1709287200.123:456): pid=1 uid=0 msg='op=login acct=\"root\" res=failed'\n");
    t.app.open(&f).unwrap();
    assert!(t.app.status.starts_with("read as auditd (plugin logs"), "{}", t.app.status);
    assert_eq!(t.strs("type"), ["USER_LOGIN"]);
}

#[test]
fn repositories_updated_at_start() {
    let mut t = T::new("updates");
    let repo = repo(&t);
    let cache = t.dir.join("cache");
    // a URL repository (file:// here: the way of any host)
    let url = format!("file://{repo}");
    t.app.plugin_repos = vec![url.clone()];
    t.app.plugin_cache = Some(cache.clone());
    assert_eq!(t.app.update_plugins(false), Vec::<String>::new());
    assert!(cache.join("keyval.yaml").is_file());
    // then a file opens with it, nothing loaded before
    let f = t.file("who.log", "user=alice id=1\nuser=bob id=2\n");
    t.app.open(&f).unwrap();
    assert_eq!(t.strs("user"), ["alice", "bob"], "{}", t.app.status);
    // the repository did not change (its index.yaml): nothing downloaded again
    let plugin = std::path::Path::new(&repo).join("plugins/keyval.yaml");
    let first = std::fs::read_to_string(&plugin).unwrap();
    std::fs::write(&plugin, first.replace("key=value lines", "changed")).unwrap();
    t.app.update_plugins(false);
    assert!(std::fs::read_to_string(cache.join("keyval.yaml")).unwrap().contains("key=value lines"));
    // it changed: downloaded again
    let index = std::path::Path::new(&repo).join("index.yaml");
    std::fs::write(&index, std::fs::read_to_string(&index).unwrap() + "# v2\n").unwrap();
    t.app.update_plugins(false);
    assert!(std::fs::read_to_string(cache.join("keyval.yaml")).unwrap().contains("changed"));
    // a plugin the repository no longer lists leaves the cache
    std::fs::write(&index, "plugins: []\n").unwrap();
    t.app.update_plugins(false);
    assert!(!cache.join("keyval.yaml").exists());
    std::fs::write(&index, "plugins:\n  - name: keyval\n    file: plugins/keyval.yaml\n").unwrap();
    t.app.update_plugins(false);
    assert!(cache.join("keyval.yaml").is_file(), "listed again: back");
    // a cached plugin deleted comes back, even with the same revision
    std::fs::remove_file(cache.join("keyval.yaml")).unwrap();
    t.app.update_plugins(false);
    assert!(cache.join("keyval.yaml").is_file());
    // daily: checked once a day
    std::fs::remove_file(cache.join("keyval.yaml")).unwrap();
    t.app.update_plugins(true);
    assert!(!cache.join("keyval.yaml").exists());
    // offline: no network at all, said by zL; the cache still works
    t.app.update_plugins(false);
    t.app.offline = true;
    let failed = t.app.update_plugins(false);
    assert!(failed.len() == 1 && failed[0].contains("offline"), "{failed:?}");
    t.keys(&["zL"]);
    assert!(last_text(&t).contains("repository not reached: file://"), "{}", last_text(&t));
    t.app.load_plugin("keyval").unwrap();
}

/// The default repository on GitHub, by its last commit: `cargo test -- --ignored` (network).
#[test]
#[ignore]
fn github_repository_by_its_commit() {
    let mut t = T::new("githubrev");
    let cache = t.dir.join("cache");
    t.app.plugin_repos = vec![crate::plugin::DEFAULT_REPO.to_string()];
    t.app.plugin_cache = Some(cache.clone());
    assert_eq!(t.app.update_plugins(false), Vec::<String>::new());
    let state = std::fs::read_to_string(cache.join("repos.txt")).unwrap();
    let sha = state.split('\t').next().unwrap();
    assert!(sha.len() == 40 && state.contains("logs"), "{state}");
    // the same commit: nothing downloaded again
    let logs = cache.join("logs.yaml");
    let when = std::fs::metadata(&logs).unwrap().modified().unwrap();
    t.app.update_plugins(false);
    assert_eq!(std::fs::metadata(&logs).unwrap().modified().unwrap(), when);
}

/// A plugin repository folder, its files opened the way rustydata opens them (formats of every
/// plugin in competition): `RD_PLUGINS=../rustydata_plugins cargo test --release repo_files -- --ignored`.
#[test]
#[ignore]
fn repo_files_open_with_the_right_format() {
    let Ok(repo) = std::env::var("RD_PLUGINS") else { return };
    let mut t = T::new("repofiles");
    t.app.plugin_repos = vec![std::fs::canonicalize(repo).unwrap().to_string_lossy().into_owned()];
    t.app.plugin_cache = Some(t.dir.join("cache"));
    assert_eq!(t.app.update_plugins(false), Vec::<String>::new());
    for (name, text, want) in [
        ("ufw.log", "Mar  1 10:00:00 fw kernel: [1.2] [UFW BLOCK] IN=eth0 OUT= SRC=1.2.3.4 DST=10.0.0.1 PROTO=TCP SPT=1 DPT=22\n", "iptables"),
        ("k.out", "Mar  1 10:00:00 fw kernel: [1.2] [UFW BLOCK] IN=eth0 OUT= SRC=1.2.3.4 DST=10.0.0.1 PROTO=TCP SPT=1 DPT=22\n", "iptables"),
        ("d.out", "Mar  1 10:00:00 gw dhcpd[7]: DHCPACK on 10.0.0.5 to aa:bb:cc:dd:ee:ff (x) via eth0\n", "dhcpd"),
        ("s.out", "Mar  1 10:00:00 h systemd[1]: Started x.\n", "syslog"),
        ("a.out", "Mar  1 10:00:00 fw01 %ASA-6-302013: Built inbound TCP connection 1 for outside:1.2.3.4/5 (1.2.3.4/5) to inside:10.0.0.5/443 (10.0.0.5/443)\n", "cisco-asa"),
        ("conn.log", "#separator \\x09\n#fields\tts\tuid\n1709287200.0\tC1\n", "zeek-conn"),
        ("events.json", "{\"eventVersion\":\"1.08\",\"eventTime\":\"2024-03-01T10:00:00Z\",\"eventSource\":\"iam.amazonaws.com\",\"eventName\":\"CreateUser\"}\n", "cloudtrail"),
        ("audit.log", "type=USER_LOGIN msg=audit(1709287200.123:456): pid=1\n", "auditd"),
    ] {
        let f = t.file(name, text);
        t.app.open(&f).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(t.app.status.starts_with(&format!("read as {want} ")), "{name}: {}", t.app.status);
    }
}
