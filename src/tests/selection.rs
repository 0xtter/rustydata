//! Sorting, selecting, searching.

use super::*;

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
fn cancelling_is_not_an_error() {
    let mut t = T::with_csv("cancel");
    t.keys(&["X", "SELECT 1", "Esc"]);
    assert_eq!((t.app.status.as_str(), t.app.status_err), ("cancelled", false));
    t.keys(&["X", "NOT SQL", "Enter"]);
    assert!(t.app.status_err, "a real error is one");
}
