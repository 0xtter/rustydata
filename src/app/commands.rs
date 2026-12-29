//! The command table: keys, command names and help texts.

/// A command: its keys (separated by spaces), name, help, and whether it works on a view as it
/// is (`any`) or needs a real table (`table`: a view is turned into one first).
pub struct Command {
    pub keys: &'static str,
    pub name: &'static str,
    pub help: &'static str,
    pub on_view: bool,
}

const fn any(keys: &'static str, name: &'static str, help: &'static str) -> Command {
    Command { keys, name, help, on_view: true }
}

const fn table(keys: &'static str, name: &'static str, help: &'static str) -> Command {
    Command { keys, name, help, on_view: false }
}

/// Every command. Each one is also placed in MENU (menu.rs) and run by `exec_on` (exec.rs).
pub const COMMANDS: &[Command] = &[
    any("j Down", "go-down", "move down"),
    any("k Up", "go-up", "move up"),
    any("h Left", "go-left", "move left"),
    any("l Right", "go-right", "move right"),
    any("^F PgDn", "page-down", "scroll one page down"),
    any("^B PgUp", "page-up", "scroll one page up"),
    any("gk gUp Home", "go-top", "go to the first row"),
    any("gj gDown End", "go-bottom", "go to the last row"),
    any("gh gLeft", "go-leftmost", "go to the first column"),
    any("gl gRight", "go-rightmost", "go to the last column"),
    any("zr", "go-row", "go to a row number (0-based)"),
    any("zc", "go-col-number", "go to a column number (0-based)"),
    any("c", "go-col-regex", "go to the next column whose name matches a regex"),
    table("<", "go-prev-value", "go up to the previous different value in this column"),
    table(">", "go-next-value", "go down to the next different value in this column"),
    table("{", "go-prev-selected", "go to the previous selected row"),
    table("}", "go-next-selected", "go to the next selected row"),
    table("/", "search-col", "search this column forward (regex, case-insensitive)"),
    table("?", "search-col-back", "search this column backward"),
    table("g/", "search-all", "search all visible columns forward"),
    table("g?", "search-all-back", "search all visible columns backward"),
    table("n", "search-next", "repeat the last search"),
    table("N", "search-prev", "repeat the last search in the other direction"),
    any("!", "key-col", "toggle key column"),
    any("-", "hide-col", "hide this column"),
    any("gv", "unhide-cols", "show all hidden columns"),
    any("_", "width-full", "toggle this column's width between automatic and full"),
    any("g_", "width-full-all", "set every column to full width"),
    any("z_", "width-set", "set this column's width"),
    any("^", "rename-col", "rename this column"),
    any("=", "add-col-expr", "add a column computed by a SQL expression"),
    any(";", "extract-regex", "add a column with the part of this column matching a regex (regexp_extract)"),
    any("z;", "capture-regex", "add one column per capture group of a regex on this column"),
    any(":", "split-regex", "add a column with this column split on a regex (a list: zM unfurls it, ( expands it)"),
    any("H S-Left", "move-col-left", "move this column left (also Shift+Left)"),
    any("L S-Right", "move-col-right", "move this column right (also Shift+Right)"),
    any("#", "type-int", "set type integer"),
    any("%", "type-float", "set type float"),
    any("$", "type-currency", "set type currency (strips symbols and separators)"),
    any("@", "type-date", "set type date"),
    any("~", "type-string", "set type string"),
    any("z~", "type-reset", "restore the type DuckDB detected"),
    any("zf", "set-format", "set how this column is shown: strftime for dates (%Y-%m-%d %H:%M:%S), printf for numbers (%.2f)"),
    any("(", "expand-col", "expand a JSON, struct or list column into columns"),
    any(")", "collapse-col", "fold the columns made by ( back into the column they came from"),
    table("'", "freeze-col", "add a frozen copy of this column: its values computed once and stored (editable)"),
    table("z'", "freeze-col-replace", "replace this column by its frozen values (computed once, then editable)"),
    any("+", "add-aggregator", "add or remove an aggregator on this column (used by F and W)"),
    any("z+", "show-aggregate", "show an aggregate of this column"),
    table("[", "sort-asc", "sort ascending by this column"),
    table("]", "sort-desc", "sort descending by this column"),
    table("z[", "sort-add-asc", "add this column, ascending, to the current sort"),
    table("z]", "sort-add-desc", "add this column, descending, to the current sort"),
    table("g[", "sort-keys-asc", "sort ascending by all key columns"),
    table("g]", "sort-keys-desc", "sort descending by all key columns"),
    table("s", "select-row", "select this row and move down"),
    table("t", "toggle-row", "toggle this row's selection and move down"),
    table("u", "unselect-row", "unselect this row and move down"),
    table("gs", "select-all", "select all rows"),
    table("gt", "toggle-all", "toggle the selection of all rows"),
    table("gu", "unselect-all", "unselect all rows"),
    table("|", "select-regex", "select rows where this column matches a regex"),
    table("\\", "unselect-regex", "unselect rows where this column matches a regex"),
    table("g|", "select-regex-all", "select rows where any visible column matches a regex"),
    table("g\\", "unselect-regex-all", "unselect rows where any visible column matches a regex"),
    table(",", "select-equal", "select rows with this cell's value in this column"),
    table("g,", "select-equal-row", "select rows equal to this row in every visible column"),
    table("z|", "select-expr", "select rows matching a SQL condition"),
    table("z\\", "unselect-expr", "unselect rows matching a SQL condition"),
    any("\"", "open-selected", "open the selected rows as a new sheet (a table: an independent copy)"),
    any("z\"", "open-selected-view", "open the selected rows as a view (no copy, follows their selection)"),
    any("g\"", "open-copy", "open a copy of this sheet"),
    table("e", "edit-cell", "edit this cell"),
    table("ge", "edit-selected", "set this column of every selected row"),
    table("g*", "subst-regex", "replace a regex in this column of every selected row (\\1 for a group)"),
    table("gz*", "subst-regex-all", "replace a regex in every visible column of every selected row"),
    table("d", "delete-row", "delete this row (it goes to the clipboard)"),
    table("gd", "delete-selected", "delete the selected rows (they go to the clipboard)"),
    table("y", "yank-row", "copy this row to the clipboard"),
    table("gy", "yank-selected", "copy the selected rows to the clipboard"),
    any("zy", "yank-cell", "copy this cell to the clipboard"),
    table("zp", "paste-cell", "set this cell to the copied cell"),
    table("gzp", "paste-cell-selected", "set this column of the selected rows to the copied cell"),
    any("Y", "syscopy-row", "copy this row to the system clipboard (settings in a list: tsv, csv, json, Markdown, delimiter...)"),
    any("gY", "syscopy-selected", "copy the selected rows to the system clipboard (settings in a list: tsv, csv, json, Markdown, delimiter...)"),
    any("zY", "syscopy-cell", "copy this cell to the system clipboard"),
    any("gzY", "syscopy-column", "copy this column of the selected rows to the system clipboard"),
    table("zP", "syspaste-cell", "set this cell to the system clipboard"),
    table("gzP", "syspaste-selected", "set this column of the selected rows to the system clipboard"),
    table("p", "paste-after", "paste the clipboard after this row"),
    table("P", "paste-before", "paste the clipboard before this row"),
    table("a", "add-row", "add a blank row after this one"),
    table("ga", "add-rows", "add N blank rows after this one"),
    any("Enter", "dive", "open this row, frequency bin (as a view), database table (as a view) or sheet"),
    any("zEnter", "dive-copy", "open this cell (JSON, struct, list) as a sheet; on a frequency bin or database table: a copy, not a view"),
    any("gEnter", "dive-selected", "on a frequency sheet: open the rows of all selected bins"),
    any("F", "freq-col", "frequency table of this column"),
    any(".", "plot", "graph this column against the key columns (!): no key: its distribution; a number or date key: points (other keys: one series per value); only text keys: bars"),
    any("g.", "plot-all", "graph every visible numeric column against the key columns"),
    any("gF", "freq-keys", "frequency table of the key columns"),
    any("I", "describe", "statistics of every column"),
    any("C", "columns-sheet", "list the columns"),
    any("S", "sheets-sheet", "list the sheets"),
    any("W", "pivot", "pivot: key columns as rows, this column's values as columns"),
    table("M", "melt", "melt non-key columns into Variable/Value rows"),
    any("zM", "unfurl-col", "unfurl this column into rows: one row per list item, or per key of an object"),
    table("&", "join", "on the sheets sheet: join the selected sheets on their key columns"),
    any("o", "open-file", "open a file or a directory"),
    any("zo", "open-file-opts", "open a file, its reader settings in a list (delimiter, header row, sample size...)"),
    any("^S", "save", "save this sheet (csv tsv json jsonl parquet xlsx duckdb)"),
    any("g^S", "save-opts", "save this sheet, its settings (delimiter, header, quote, COPY options) in a list"),
    table("^R", "reload", "reload this sheet from its file"),
    any("U", "undo", "undo the last change to rows or columns"),
    any("^G", "info", "show sheet info"),
    any("v", "toggle-multiline", "show whole cell contents on several lines (toggle)"),
    any("X", "sql", "run SQL: a query opens as a sheet, other statements just run (LOAD, SET, ATTACH...)"),
    any("zX", "load-extension", "list DuckDB extensions, core and community; Enter installs and loads one"),
    any("Q", "show-sql", "show the DuckDB SQL that built this sheet (save as .sql to keep it)"),
    any("^H F1 z?", "help", "list the commands"),
    any("Space", "command-palette", "find a command by name or description, and run it"),
    any("S-Space gSpace", "function-palette", "find a DuckDB function by name or description, and use it on this column"),
    any("q", "quit-sheet", "close this sheet"),
    any("gq ^Q", "quit-all", "quit"),
];

pub fn command_for(keys: &str) -> Option<&'static str> {
    COMMANDS.iter().find(|c| c.keys.split(' ').any(|k| k == keys)).map(|c| c.name)
}

pub(super) fn command_info(cmd: &str) -> (&'static str, &'static str) {
    COMMANDS.iter().find(|c| c.name == cmd).map(|c| (c.keys, c.help)).unwrap_or(("", ""))
}

/// Whether command `name` works on a view as it is.
pub(super) fn on_view(name: &str) -> bool {
    COMMANDS.iter().any(|c| c.name == name && c.on_view)
}
