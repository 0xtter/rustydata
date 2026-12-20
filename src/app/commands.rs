//! The command table (keys, names, help), the menu bar and its keys.

use super::*;

/// (keystrokes separated by spaces, command, help)
pub const COMMANDS: &[(&str, &str, &str)] = &[
    ("j Down", "go-down", "move down"),
    ("k Up", "go-up", "move up"),
    ("h Left", "go-left", "move left"),
    ("l Right", "go-right", "move right"),
    ("^F PgDn", "page-down", "scroll one page down"),
    ("^B PgUp", "page-up", "scroll one page up"),
    ("gk gUp Home", "go-top", "go to the first row"),
    ("gj gDown End", "go-bottom", "go to the last row"),
    ("gh gLeft", "go-leftmost", "go to the first column"),
    ("gl gRight", "go-rightmost", "go to the last column"),
    ("zr", "go-row", "go to a row number (0-based)"),
    ("zc", "go-col-number", "go to a column number (0-based)"),
    ("c", "go-col-regex", "go to the next column whose name matches a regex"),
    ("<", "go-prev-value", "go up to the previous different value in this column"),
    (">", "go-next-value", "go down to the next different value in this column"),
    ("{", "go-prev-selected", "go to the previous selected row"),
    ("}", "go-next-selected", "go to the next selected row"),
    ("/", "search-col", "search this column forward (regex, case-insensitive)"),
    ("?", "search-col-back", "search this column backward"),
    ("g/", "search-all", "search all visible columns forward"),
    ("g?", "search-all-back", "search all visible columns backward"),
    ("n", "search-next", "repeat the last search"),
    ("N", "search-prev", "repeat the last search in the other direction"),
    ("!", "key-col", "toggle key column"),
    ("-", "hide-col", "hide this column"),
    ("gv", "unhide-cols", "show all hidden columns"),
    ("_", "width-full", "toggle this column's width between automatic and full"),
    ("g_", "width-full-all", "set every column to full width"),
    ("z_", "width-set", "set this column's width"),
    ("^", "rename-col", "rename this column"),
    ("=", "add-col-expr", "add a column computed by a SQL expression"),
    ("H", "move-col-left", "move this column left"),
    ("L", "move-col-right", "move this column right"),
    ("#", "type-int", "set type integer"),
    ("%", "type-float", "set type float"),
    ("$", "type-currency", "set type currency (strips symbols and separators)"),
    ("@", "type-date", "set type date"),
    ("~", "type-string", "set type string"),
    ("z~", "type-reset", "restore the type DuckDB detected"),
    ("(", "expand-col", "expand a JSON, struct or list column into columns"),
    ("+", "add-aggregator", "add or remove an aggregator on this column (used by F and W)"),
    ("z+", "show-aggregate", "show an aggregate of this column"),
    ("[", "sort-asc", "sort ascending by this column"),
    ("]", "sort-desc", "sort descending by this column"),
    ("z[", "sort-add-asc", "add this column, ascending, to the current sort"),
    ("z]", "sort-add-desc", "add this column, descending, to the current sort"),
    ("g[", "sort-keys-asc", "sort ascending by all key columns"),
    ("g]", "sort-keys-desc", "sort descending by all key columns"),
    ("s", "select-row", "select this row and move down"),
    ("t", "toggle-row", "toggle this row's selection and move down"),
    ("u", "unselect-row", "unselect this row and move down"),
    ("gs", "select-all", "select all rows"),
    ("gt", "toggle-all", "toggle the selection of all rows"),
    ("gu", "unselect-all", "unselect all rows"),
    ("|", "select-regex", "select rows where this column matches a regex"),
    ("\\", "unselect-regex", "unselect rows where this column matches a regex"),
    ("g|", "select-regex-all", "select rows where any visible column matches a regex"),
    ("g\\", "unselect-regex-all", "unselect rows where any visible column matches a regex"),
    (",", "select-equal", "select rows with this cell's value in this column"),
    ("g,", "select-equal-row", "select rows equal to this row in every visible column"),
    ("z|", "select-expr", "select rows matching a SQL condition"),
    ("z\\", "unselect-expr", "unselect rows matching a SQL condition"),
    ("\"", "open-selected", "open the selected rows as a new sheet (a view: no copy, follows their selection)"),
    ("z\"", "open-selected-copy", "open a copy of the selected rows as a new sheet (a table)"),
    ("g\"", "open-copy", "open a copy of this sheet"),
    ("e", "edit-cell", "edit this cell"),
    ("ge", "edit-selected", "set this column of every selected row"),
    ("d", "delete-row", "delete this row (it goes to the clipboard)"),
    ("gd", "delete-selected", "delete the selected rows (they go to the clipboard)"),
    ("y", "yank-row", "copy this row to the clipboard"),
    ("gy", "yank-selected", "copy the selected rows to the clipboard"),
    ("zy", "yank-cell", "copy this cell to the clipboard"),
    ("zp", "paste-cell", "set this cell to the copied cell"),
    ("gzp", "paste-cell-selected", "set this column of the selected rows to the copied cell"),
    ("Y", "syscopy-row", "copy this row to the system clipboard (tab-separated, with header)"),
    ("gY", "syscopy-selected", "copy the selected rows to the system clipboard (tab-separated, with header)"),
    ("zY", "syscopy-cell", "copy this cell to the system clipboard"),
    ("gzY", "syscopy-column", "copy this column of the selected rows to the system clipboard"),
    ("zP", "syspaste-cell", "set this cell to the system clipboard"),
    ("gzP", "syspaste-selected", "set this column of the selected rows to the system clipboard"),
    ("p", "paste-after", "paste the clipboard after this row"),
    ("P", "paste-before", "paste the clipboard before this row"),
    ("a", "add-row", "add a blank row after this one"),
    ("ga", "add-rows", "add N blank rows after this one"),
    ("Enter", "dive", "open this row, frequency bin (as a view), database table (as a view) or sheet"),
    ("zEnter", "dive-copy", "open this cell (JSON, struct, list) as a sheet; on a frequency bin or database table: a copy, not a view"),
    ("gEnter", "dive-selected", "on a frequency sheet: open the rows of all selected bins"),
    ("F", "freq-col", "frequency table of this column"),
    ("gF", "freq-keys", "frequency table of the key columns"),
    ("I", "describe", "statistics of every column"),
    ("C", "columns-sheet", "list the columns"),
    ("S", "sheets-sheet", "list the sheets"),
    ("W", "pivot", "pivot: key columns as rows, this column's values as columns"),
    ("M", "melt", "melt non-key columns into Variable/Value rows"),
    ("&", "join", "on the sheets sheet: join the selected sheets on their key columns"),
    ("o", "open-file", "open a file"),
    ("^S", "save", "save this sheet (csv tsv json jsonl parquet xlsx duckdb)"),
    ("^R", "reload", "reload this sheet from its file"),
    ("U", "undo", "undo the last change to rows or columns"),
    ("^G", "info", "show sheet info"),
    ("v", "toggle-multiline", "show whole cell contents on several lines (toggle)"),
    ("X", "sql", "run SQL: a query opens as a sheet, other statements just run (LOAD, SET, ATTACH...)"),
    ("zX", "load-extension", "list DuckDB extensions, core and community; Enter installs and loads one"),
    ("Q", "show-sql", "show the DuckDB SQL that built this sheet (save as .sql to keep it)"),
    ("^H F1 z?", "help", "list the commands"),
    ("q", "quit-sheet", "close this sheet"),
    ("gq ^Q", "quit-all", "quit"),
];

pub fn command_for(keys: &str) -> Option<&'static str> {
    COMMANDS.iter().find(|(k, _, _)| k.split(' ').any(|k| k == keys)).map(|c| c.1)
}

/// Menu bar: (label, Alt+ hotkey, commands).
pub const MENU: &[(&str, char, &[&str])] = &[
    ("File", 'f', &["open-file", "save", "reload", "quit-sheet", "quit-all"]),
    (
        "Move",
        'm',
        &[
            "go-down", "go-up", "go-left", "go-right", "page-down", "page-up", "go-top", "go-bottom", "go-leftmost", "go-rightmost", "go-row",
            "go-col-number", "go-col-regex", "go-prev-value", "go-next-value", "go-prev-selected", "go-next-selected",
        ],
    ),
    ("Search", 's', &["search-col", "search-col-back", "search-all", "search-all-back", "search-next", "search-prev"]),
    (
        "Column",
        'c',
        &[
            "key-col", "hide-col", "unhide-cols", "rename-col", "add-col-expr", "move-col-left", "move-col-right", "type-int", "type-float",
            "type-currency", "type-date", "type-string", "type-reset", "expand-col", "width-full", "width-full-all", "width-set", "add-aggregator",
            "show-aggregate",
        ],
    ),
    (
        "Row",
        'r',
        &["edit-cell", "edit-selected", "add-row", "add-rows", "delete-row", "delete-selected", "yank-row", "yank-selected", "paste-after", "paste-before", "yank-cell", "paste-cell", "paste-cell-selected",
            "syscopy-row", "syscopy-selected", "syscopy-cell", "syscopy-column", "syspaste-cell", "syspaste-selected"],
    ),
    (
        "Select",
        'l',
        &[
            "select-row", "toggle-row", "unselect-row", "select-all", "toggle-all", "unselect-all", "select-regex", "unselect-regex", "select-regex-all",
            "unselect-regex-all", "select-equal", "select-equal-row", "select-expr", "unselect-expr", "open-selected", "open-selected-copy", "open-copy",
        ],
    ),
    ("Sort", 'o', &["sort-asc", "sort-desc", "sort-add-asc", "sort-add-desc", "sort-keys-asc", "sort-keys-desc"]),
    ("Data", 'd', &["freq-col", "freq-keys", "describe", "pivot", "melt", "join", "dive", "dive-copy", "dive-selected", "sql", "load-extension"]),
    ("Sheet", 't', &["toggle-multiline", "columns-sheet", "sheets-sheet", "show-sql", "undo", "info"]),
    ("Help", 'h', &["help"]),
];

/// Commands that work on a view sheet as is; any other one first turns the view into a table.
pub(super) const VIEW_OK: &[&str] = &[
    "go-down", "go-up", "go-left", "go-right", "page-down", "page-up", "go-top", "go-bottom", "go-leftmost", "go-rightmost", "go-row",
    "go-col-number", "go-col-regex", "key-col", "hide-col", "unhide-cols", "width-full", "width-full-all", "width-set", "rename-col",
    "add-col-expr", "move-col-left", "move-col-right", "type-int", "type-float", "type-currency", "type-date", "type-string", "type-reset",
    "expand-col", "add-aggregator", "show-aggregate", "open-selected", "open-selected-copy", "open-copy", "dive", "dive-copy", "dive-selected", "freq-col",
    "freq-keys", "describe", "columns-sheet", "sheets-sheet", "pivot", "open-file", "save", "undo", "info", "toggle-multiline", "sql",
    "load-extension", "show-sql", "help", "quit-sheet", "quit-all", "yank-cell", "syscopy-row", "syscopy-cell", "syscopy-selected", "syscopy-column",
];

pub enum MenuAct {
    Cmd(&'static str),
    /// Open the functions sheet, of one extension or all.
    Functions(Option<String>),
}

pub struct MenuItem {
    pub label: String,
    pub keys: String,
    pub act: MenuAct,
}

/// Menu bar categories: MENU, with the dynamic "Ext" category before Help.
pub fn categories() -> Vec<(&'static str, char)> {
    let mut c: Vec<(&'static str, char)> = MENU.iter().map(|m| (m.0, m.1)).collect();
    c.insert(MENU.len() - 1, ("Ext", 'x'));
    c
}

pub(super) fn command_info(cmd: &str) -> (&'static str, &'static str) {
    COMMANDS.iter().find(|c| c.1 == cmd).map(|c| (c.0, c.2)).unwrap_or(("", ""))
}

impl<B: Backend> App<B> {
    /// Category opened by an Alt+letter key.
    pub(super) fn menu_hotkey(&self, key: &str) -> Option<usize> {
        let c = key.strip_prefix("M-")?.chars().next()?.to_ascii_lowercase();
        categories().iter().position(|m| m.1 == c)
    }

    /// Items of menu category `c`; the Ext category lists the loaded extensions.
    pub fn menu_items(&self, c: usize) -> Vec<MenuItem> {
        let ext = MENU.len() - 1;
        if c == ext {
            let mut items = vec![MenuItem { label: "all functions".into(), keys: String::new(), act: MenuAct::Functions(None) }];
            items.extend(self.ext_list.iter().map(|(e, n)| MenuItem {
                label: format!("{e} functions ({n})"),
                keys: String::new(),
                act: MenuAct::Functions(Some(e.clone())),
            }));
            let (keys, _) = command_info("load-extension");
            items.push(MenuItem { label: "list and load extensions".into(), keys: keys.into(), act: MenuAct::Cmd("load-extension") });
            return items;
        }
        let m = if c < ext { c } else { c - 1 };
        MENU[m].2.iter().map(|cmd| command_info(cmd)).zip(MENU[m].2).map(|((k, h), cmd)| MenuItem { label: h.into(), keys: k.into(), act: MenuAct::Cmd(cmd) }).collect()
    }

    /// Extensions that brought functions, with how many.
    pub(super) fn refresh_ext_list(&mut self) {
        let sql = "SELECT extension_name, count(DISTINCT function_name) FROM duckdb_functions() \
                   WHERE coalesce(extension_name, '') <> '' GROUP BY 1 ORDER BY 1";
        self.ext_list = self
            .db
            .conn
            .prepare(sql)
            .and_then(|mut s| s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
            .unwrap_or_default();
    }

    pub(super) fn menu_key(&mut self, key: &str) {
        let Some((c, i)) = self.menu else { return };
        let n = self.menu_items(c).len();
        let cats = categories().len();
        self.menu = match key {
            "Left" | "h" => Some(((c + cats - 1) % cats, 0)),
            "Right" | "l" | "Tab" => Some(((c + 1) % cats, 0)),
            "Up" | "k" => Some((c, (i + n - 1) % n)),
            "Down" | "j" => Some((c, (i + 1) % n)),
            "Home" => Some((c, 0)),
            "End" => Some((c, n - 1)),
            "Enter" => {
                self.menu = None;
                match self.menu_items(c).swap_remove(i).act {
                    MenuAct::Cmd(cmd) => self.run_cmd(cmd),
                    MenuAct::Functions(ext) => {
                        self.status.clear();
                        if let Err(e) = self.open_functions(ext.as_deref()) {
                            self.error(e);
                        }
                    }
                }
                return;
            }
            "Esc" | "q" | "F10" | "Bksp" | "^C" => None,
            k => match self.menu_hotkey(k) {
                Some(c) => Some((c, 0)),
                None => self.menu,
            },
        };
    }
}
