//! Editing cells, rows and columns; types and formats; clipboard; freezing; undo.

use super::*;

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
    t.keys(&["Y", "Enter"]);
    assert_eq!(read(&out), "name\tcity\tamount\tprice\nalice\tParis\t10\t$1,200.50\n");
    // other formats: Up to the format, Enter lists them, typing picks one, Down back to "copy"
    t.keys(&["Y", "Up", "Enter", "csv", "Enter", "Down", "Enter"]);
    assert_eq!(read(&out), "name,city,amount,price\nalice,Paris,10,\"$1,200.50\"\n");
    t.keys(&["Y", "Up", "Enter", "json", "Enter", "Down", "Enter"]);
    assert!(read(&out).contains(r#"{"name":"alice","city":"Paris","amount":10,"price":"$1,200.50"}"#), "{}", read(&out));
    t.keys(&["Y", "Up", "Enter", "md", "Enter", "Down", "Enter"]);
    assert_eq!(read(&out), "| name | city | amount | price |\n| --- | --- | --- | --- |\n| alice | Paris | 10 | $1,200.50 |\n");
    assert_eq!(t.app.status, "copied 1 rows to the system clipboard (md)");
    // the delimiter (and header...) in the same list
    t.keys(&["Y", "Up", "Up", "Enter", "^u", "|", "Enter", "Down", "Down", "Enter"]);
    assert_eq!(read(&out), "name|city|amount|price\nalice|Paris|10|$1,200.50\n");
    // gY: selected rows; gzY: one column of them
    t.keys(&["gY", "Enter"]);
    assert_eq!(read(&out).lines().count(), 3, "{}", read(&out));
    t.keys(&["gzY"]);
    assert_eq!(read(&out), "3\n7\n");
    assert_eq!(t.app.status, "copied 2 values to the system clipboard");
    // values as they are: SQL with quotes is not turned into CSV
    t.goto("name");
    t.keys(&["gzY"]);
    assert_eq!(read(&out), "bob\ndave\n");
    t.keys(&["ge", "say \"hi\"", "Enter", "gzY"]);
    assert_eq!(read(&out), "say \"hi\"\nsay \"hi\"\n");
    t.keys(&["U"]);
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
fn regex_extract_capture_and_replace() {
    let mut t = T::with_csv("regex");
    // ; : the matching part, in a new column after the cursor
    t.goto("price");
    t.keys(&[";", r"\d+\.\d+", "Enter"]);
    assert_eq!(t.strs("price_match"), v(&["200.50", "5.00", "12.25", "3.00", "0.75"]));
    // : one column per capture group, named after a named group
    t.goto("price");
    t.keys(&["z;", r"(\d+)\.(?P<cents>\d+)", "Enter"]);
    assert_eq!(t.strs("price_1"), v(&["200", "5", "12", "3", "0"]));
    assert_eq!(t.strs("cents"), v(&["50", "00", "25", "00", "75"]));
    t.goto("price");
    t.keys(&["z;", "abc", "Enter"]);
    assert!(t.app.status.contains("no capture group"), "{}", t.app.status);
    // : split on a regex, into a list
    t.goto("price");
    t.keys(&[":", "[,.]", "Enter"]);
    assert_eq!(t.strs("price_split")[..2], v(&["[$1, 200, 50]", "[$5, 00]"]));
    assert_eq!(t.sheet().cols.iter().find(|c| c.name == "price_split").unwrap().ty, "VARCHAR[]");
    // g* : replace in the selected rows only, \1 for a group
    t.goto("city");
    t.keys(&["|", "paris", "Enter"]);
    t.keys(&["g*", "(P)aris", "Tab", r"\1-town", "Enter"]);
    assert_eq!(t.strs("city"), v(&["P-town", "Lyon", "P-town", "NULL", "Lyon"]));
    // an integer column stays an integer
    t.goto("amount");
    t.keys(&["g*", "0", "Enter"]);
    assert_eq!(t.strs("amount"), v(&["1", "3", "7", "7", "1"]));
    assert_eq!(t.sheet().cols.iter().find(|c| c.name == "amount").unwrap().ty, "BIGINT");
    // gz* : every visible column that can be edited (computed ones are left alone)
    // Shift-Tab goes back to the regex field: "x" is replaced by "e"
    t.keys(&["gz*", "x", "Tab", "E", "S-Tab", "Bksp", "e", "Enter"]);
    assert_eq!(t.strs("name"), v(&["alicE", "bob", "carol", "dave", "eve"]));
    assert_eq!(t.strs("price_match"), v(&["200.50", "5.00", "12.25", "3.00", "0.75"]));
    t.keys(&["U"]);
    assert_eq!(t.strs("name"), v(&["alice", "bob", "carol", "dave", "eve"]));
}

#[test]
fn function_palette() {
    let mut t = T::with_csv("functions");
    t.goto("city");
    // Shift+Space (or g Space): pick a DuckDB function, its call on the column is prefilled
    t.keys(&["S-Space", "upper", "Enter", "Enter"]);
    assert_eq!(t.strs("upper(\"city\")"), v(&["PARIS", "LYON", "PARIS", "NULL", "LYON"]));
    t.goto("name");
    t.keys(&["g", " ", "length", "Enter", "Enter"]);
    assert_eq!(t.strs("length(\"name\")"), v(&["5", "3", "5", "4", "3"]));
}

#[test]
fn regex_settings_apply_to_every_regex_command() {
    let mut t = T::with_csv("resettings");
    t.goto("city");
    // z/: case "match": select no longer ignores case; the prompt shows it
    t.keys(&["z/", "Up", "Enter", "match", "Enter", "use", "Enter"]);
    assert_eq!(t.app.status, "regexes: (c)");
    t.keys(&["|", "paris", "Enter"]);
    assert_eq!(t.sheet().nsel, 0);
    t.keys(&["|", "Paris", "Enter"]);
    assert_eq!(t.sheet().nsel, 2);
    // case "ignore": extract (which matches case by default) finds PARIS too
    t.keys(&["z/", "Up", "Enter", "ignore", "Enter", "use", "Enter", ";", "PARIS", "Enter"]);
    assert_eq!(t.strs("city_match"), v(&["Paris", "", "Paris", "NULL", ""]));
    // literal text: "$5" is that text, not end of text then 5
    t.goto("price");
    t.keys(&["gu", "|", "$5", "Enter"]);
    assert_eq!(t.sheet().nsel, 0);
    t.keys(&["z/", "literal", "Enter", "true", "Enter", "use", "Enter", "|", "$5", "Enter"]);
    assert_eq!(t.sheet().nsel, 1);
    // column names too (Rust regex): a literal "." is in no name, the cursor stays
    t.goto("name");
    t.keys(&["c", ".", "Enter"]);
    assert_eq!(t.sheet().cur_col, 0, "{}", t.app.status);
    t.keys(&["z/", "literal", "Enter", "false", "Enter", "use", "Enter", "c", ".", "Enter"]);
    assert_eq!(t.sheet().cur_col, 1, "a regex \".\": the next column");
}
