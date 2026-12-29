//! Sheets made from sheets: frequency, pivot, melt, join, describe, views, unnest/unfurl, JSON.

use super::*;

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
    // list aggregators: the values of each bin (picked in the list: a few letters, or Down)
    t.keys(&["q"]);
    t.goto("name");
    t.keys(&["+", "list_distinct", "Enter"]);
    t.goto("amount");
    t.keys(&["+", "every value", "Enter"]);
    assert_eq!(t.sheet().cols.iter().find(|c| c.name == "amount").unwrap().aggs, v(&["sum", "list"]));
    t.goto("city");
    t.keys(&["gF"]);
    let lists: Vec<String> = t.strs("list_amount").iter().map(|l| { let mut x: Vec<&str> = l.trim_matches(['[', ']']).split(", ").collect(); x.sort(); x.join(" ") }).collect();
    assert_eq!(lists, v(&["1 3", "10 7", "7"]));
    assert_eq!(t.strs("list_distinct_name").len(), 3);
    // Esc in the list adds nothing
    t.keys(&["q"]);
    t.goto("amount");
    t.keys(&["+", "Esc"]);
    assert_eq!(t.sheet().cols.iter().find(|c| c.name == "amount").unwrap().aggs, v(&["sum", "list"]));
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
    // as text, a JSON string is its text, not its quoted JSON
    t.goto("value");
    t.keys(&["~"]);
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
fn list_of_structs_expands_and_unfurls() {
    use crate::engine::Kind;
    assert_eq!(Kind::of_sql("STRUCT(a VARCHAR, b STRUCT(c INTEGER)[])[]"), Kind::List);
    assert_eq!(Kind::of_sql("STRUCT(a VARCHAR, tags VARCHAR[])"), Kind::Struct);
    assert_eq!(Kind::of_sql("INTEGER[3]"), Kind::List);
    // projects: a list of structs holding a list of structs, like an employees file
    let mut t = T::new("liststructs");
    let p = t.file(
        "e.jsonl",
        "{\"id\": 1, \"projects\": [{\"project_id\": \"P11\", \"name\": \"One\", \"tasks\": [{\"task_id\": \"T1\", \"status\": \"Done\"}, {\"task_id\": \"T2\", \"status\": \"Open\"}]}, {\"project_id\": \"P12\", \"name\": \"Two\", \"tasks\": []}]}\n\
         {\"id\": 2, \"projects\": [{\"project_id\": \"P21\", \"name\": \"Three\", \"tasks\": [{\"task_id\": \"T3\", \"status\": \"Done\"}]}]}\n",
    );
    t.app.open(&p).unwrap();
    assert!(t.sheet().cols[1].ty.ends_with("[]"), "{}", t.sheet().cols[1].ty);
    // ( : one column per position, each a struct that ( expands again
    t.goto("projects");
    t.keys(&["("]);
    assert!(t.app.status.is_empty() || !t.app.status.contains("Error"), "{}", t.app.status);
    assert_eq!(t.names(), v(&["id", "projects[1]", "projects[2]"]));
    t.goto("projects[1]");
    t.keys(&["("]);
    assert_eq!(t.strs("projects[1].project_id"), v(&["P11", "P21"]));
    assert_eq!(t.strs("projects[1].name"), v(&["One", "Three"]));
    // the nested list of tasks unfurls into rows
    t.goto("projects[1].tasks");
    t.keys(&["zM"]);
    assert_eq!(t.strs("id"), v(&["1", "1", "2"]));
    t.goto("projects[1].tasks_item");
    t.keys(&["("]);
    assert_eq!(t.strs("projects[1].tasks_item.task_id"), v(&["T1", "T2", "T3"]));
    // and zM on the list of projects itself: one row per project
    t.keys(&["q", "U", "U"]);
    t.goto("projects");
    t.keys(&["zM"]);
    assert_eq!(t.sheet().nrows, 3);
}

#[test]
fn collapse_folds_expanded_columns_back() {
    let mut t = T::new("collapse");
    let p = t.file(
        "e.jsonl",
        "{\"id\": 1, \"projects\": [{\"project_id\": \"P11\", \"name\": \"One\"}, {\"project_id\": \"P12\", \"name\": \"Two\"}]}\n\
         {\"id\": 2, \"projects\": [{\"project_id\": \"P21\", \"name\": \"Three\"}]}\n",
    );
    t.app.open(&p).unwrap();
    t.goto("projects");
    t.keys(&["("]);
    t.goto("projects[1]");
    t.keys(&["("]);
    assert_eq!(t.names(), v(&["id", "projects[1].project_id", "projects[1].name", "projects[2]"]));
    // renamed: still found by what it is made of, not by its name
    t.goto("projects[1].name");
    t.keys(&["^", "^u", "pname", "Enter"]);
    // ) folds one level: back to projects[1], next to projects[2]
    t.keys(&[")"]);
    assert_eq!(t.names(), v(&["id", "projects[1]", "projects[2]"]));
    assert_eq!(t.names()[t.sheet().cur_col], "projects[1]");
    // again on the expanded level, with the deeper one expanded: everything goes back to projects
    t.keys(&["("]);
    t.goto("projects[2]");
    t.keys(&[")"]);
    assert_eq!(t.names(), v(&["id", "projects"]));
    assert_eq!(t.strs("id"), v(&["1", "2"]));
    // U brings the expansion back; ) on a column ( did not make is an error
    t.keys(&["U"]);
    assert_eq!(t.names().len(), 4);
    t.goto("id");
    t.keys(&[")"]);
    assert!(t.app.status.contains("nothing to collapse"), "{}", t.app.status);
}
