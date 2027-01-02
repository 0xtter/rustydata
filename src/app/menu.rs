//! The menu bar: categories with nested submenus. The Ext category is built at
//! runtime from the loaded extensions: extension > function category > function.

use super::*;
use super::commands::command_info;

/// A static menu entry: a command, or a submenu.
pub enum Entry {
    Cmd(&'static str),
    Sub(&'static str, &'static [Entry]),
}
use Entry::{Cmd, Sub};

/// Menu bar: (label, Alt+ hotkey, entries). Every command of COMMANDS appears exactly once.
pub const MENU: &[(&str, char, &[Entry])] = &[
    ("File", 'f', &[Cmd("open-file"), Cmd("open-file-opts"), Cmd("open-as"), Cmd("save"), Cmd("save-opts"), Cmd("reload"), Cmd("restore-session"), Cmd("quit-sheet"), Cmd("quit-all")]),
    (
        "Move",
        'm',
        &[
            Sub("Rows", &[Cmd("go-down"), Cmd("go-up"), Cmd("page-down"), Cmd("page-up"), Cmd("go-top"), Cmd("go-bottom"), Cmd("go-row")]),
            Sub("Columns", &[Cmd("go-left"), Cmd("go-right"), Cmd("go-leftmost"), Cmd("go-rightmost"), Cmd("go-col-number"), Cmd("go-col-regex")]),
            Sub("Jump to", &[Cmd("go-prev-value"), Cmd("go-next-value"), Cmd("go-prev-selected"), Cmd("go-next-selected")]),
        ],
    ),
    ("Search", 's', &[Cmd("search-col"), Cmd("search-col-back"), Cmd("search-all"), Cmd("search-all-back"), Cmd("search-next"), Cmd("search-prev"), Cmd("regex-options")]),
    (
        "Column",
        'c',
        &[
            Sub("Show and hide", &[Cmd("key-col"), Cmd("hide-col"), Cmd("unhide-cols")]),
            Sub(
                "Edit",
                &[Cmd("rename-col"), Cmd("add-col-expr"), Cmd("extract-regex"), Cmd("capture-regex"), Cmd("split-regex"), Cmd("freeze-col"), Cmd("freeze-col-replace"), Cmd("move-col-left"), Cmd("move-col-right"), Cmd("expand-col"), Cmd("collapse-col")],
            ),
            Sub(
                "Type and format",
                &[Cmd("type-int"), Cmd("type-float"), Cmd("type-currency"), Cmd("type-date"), Cmd("type-date-utc"), Cmd("type-string"), Cmd("type-reset"), Cmd("set-format")],
            ),
            Sub("Width", &[Cmd("width-full"), Cmd("width-full-all"), Cmd("width-set")]),
            Sub("Aggregate", &[Cmd("add-aggregator"), Cmd("show-aggregate")]),
        ],
    ),
    (
        "Row",
        'r',
        &[
            Sub("Category", &[Cmd("set-category"), Cmd("set-category-selected")]),
            Sub("Edit", &[Cmd("edit-cell"), Cmd("edit-selected"), Cmd("subst-regex"), Cmd("subst-regex-all"), Cmd("add-row"), Cmd("add-rows"), Cmd("delete-row"), Cmd("delete-selected")]),
            Sub(
                "Clipboard",
                &[Cmd("yank-row"), Cmd("yank-selected"), Cmd("yank-cell"), Cmd("paste-after"), Cmd("paste-before"), Cmd("paste-cell"), Cmd("paste-cell-selected")],
            ),
            Sub(
                "System clipboard",
                &[
                    Cmd("syscopy-row"),
                    Cmd("syscopy-selected"),
                    Cmd("syscopy-cell"),
                    Cmd("syscopy-column"),
                    Cmd("syspaste-cell"),
                    Cmd("syspaste-selected"),
                ],
            ),
        ],
    ),
    (
        "Select",
        'l',
        &[
            Sub("Rows", &[Cmd("select-row"), Cmd("toggle-row"), Cmd("unselect-row"), Cmd("select-all"), Cmd("toggle-all"), Cmd("unselect-all")]),
            Sub(
                "By value",
                &[
                    Cmd("select-regex"),
                    Cmd("unselect-regex"),
                    Cmd("select-regex-all"),
                    Cmd("unselect-regex-all"),
                    Cmd("select-equal"),
                    Cmd("select-equal-row"),
                    Cmd("select-expr"),
                    Cmd("unselect-expr"),
                ],
            ),
            Sub("Open as a sheet", &[Cmd("open-selected"), Cmd("open-selected-view"), Cmd("open-copy")]),
        ],
    ),
    ("Sort", 'o', &[Cmd("sort-asc"), Cmd("sort-desc"), Cmd("sort-add-asc"), Cmd("sort-add-desc"), Cmd("sort-keys-asc"), Cmd("sort-keys-desc")]),
    (
        "Data",
        'd',
        &[
            Sub("Summaries", &[Cmd("freq-col"), Cmd("freq-keys"), Cmd("describe"), Cmd("plot"), Cmd("plot-all"), Cmd("plot-opts")]),
            Sub("Reshape", &[Cmd("pivot"), Cmd("melt"), Cmd("unfurl-col"), Cmd("join")]),
            Sub("Open", &[Cmd("dive"), Cmd("dive-copy"), Cmd("dive-selected")]),
            Sub("SQL", &[Cmd("sql"), Cmd("load-extension"), Cmd("load-plugin")]),
        ],
    ),
    ("Sheet", 't', &[Cmd("toggle-multiline"), Cmd("set-timezone"), Cmd("columns-sheet"), Cmd("sheets-sheet"), Cmd("show-sql"), Cmd("undo"), Cmd("info")]),
    ("Help", 'h', &[Cmd("command-palette"), Cmd("function-palette"), Cmd("help")]),
];

#[derive(Clone)]
pub enum MenuAct {
    Cmd(&'static str),
    /// Open the functions sheet, of one extension or all.
    Functions(Option<String>),
    /// Use a function on the current sheet (`args`: it takes parameters).
    UseFunction { name: String, ty: String, args: bool },
    /// Command `1` of loaded plugin `0`.
    Plugin(usize, usize),
    /// Open a file with a plugin format (its table macro).
    OpenAs(String),
}

#[derive(Clone)]
pub struct MenuItem {
    pub label: String,
    pub keys: String,
    pub act: MenuAct,
}

#[derive(Clone)]
pub enum MenuNode {
    Item(MenuItem),
    Sub(String, Vec<MenuNode>),
}

impl MenuNode {
    #[cfg(test)]
    pub fn label(&self) -> &str {
        match self {
            MenuNode::Item(i) => &i.label,
            MenuNode::Sub(l, _) => l,
        }
    }
}

/// A function of a loaded extension, for the Ext menu.
pub struct ExtFunction {
    pub ext: String,
    pub category: String,
    pub name: String,
    pub ty: String,
    pub args: bool,
}

/// Menu bar categories: MENU, with the dynamic "Ext" category before Help.
pub fn categories() -> Vec<(&'static str, char)> {
    let mut c: Vec<(&'static str, char)> = MENU.iter().map(|m| (m.0, m.1)).collect();
    c.insert(MENU.len() - 1, ("Ext", 'x'));
    c
}

/// Every command of the static menu, in order.
#[cfg(test)]
pub fn menu_commands() -> Vec<&'static str> {
    fn walk(entries: &[Entry], out: &mut Vec<&'static str>) {
        for e in entries {
            match e {
                Cmd(c) => out.push(c),
                Sub(_, sub) => walk(sub, out),
            }
        }
    }
    let mut out = vec![];
    for m in MENU {
        walk(m.2, &mut out);
    }
    out
}

fn command_node(cmd: &'static str) -> MenuNode {
    let (keys, help) = command_info(cmd);
    MenuNode::Item(MenuItem { label: help.into(), keys: keys.into(), act: MenuAct::Cmd(cmd) })
}

fn static_nodes(entries: &[Entry]) -> Vec<MenuNode> {
    entries
        .iter()
        .map(|e| match e {
            Cmd(c) => command_node(c),
            Sub(label, sub) => MenuNode::Sub(label.to_string(), static_nodes(sub)),
        })
        .collect()
}

impl<B: Backend> App<B> {
    /// Category opened by an Alt+letter key.
    pub(super) fn menu_hotkey(&self, key: &str) -> Option<usize> {
        let c = key.strip_prefix("M-")?.chars().next()?.to_ascii_lowercase();
        categories().iter().position(|m| m.1 == c)
    }

    /// Entries of category `c`.
    pub fn menu_items(&self, c: usize) -> Vec<MenuNode> {
        let ext = MENU.len() - 1;
        if c == ext {
            return self.ext_menu();
        }
        static_nodes(MENU[if c < ext { c } else { c - 1 }].2)
    }

    /// Ext: all functions, then extension > category > function, then the extensions list.
    fn ext_menu(&self) -> Vec<MenuNode> {
        let item = |label: String, keys: String, act| MenuNode::Item(MenuItem { label, keys, act });
        let mut nodes = vec![item("all functions (as a sheet)".into(), String::new(), MenuAct::Functions(None))];
        let mut exts: Vec<&str> = self.ext_funcs.iter().map(|f| f.ext.as_str()).collect();
        exts.dedup();
        for ext in exts {
            let funcs: Vec<&ExtFunction> = self.ext_funcs.iter().filter(|f| f.ext == ext).collect();
            let mut children = vec![item(format!("all {ext} functions (as a sheet)"), String::new(), MenuAct::Functions(Some(ext.into())))];
            let mut cats: Vec<&str> = funcs.iter().map(|f| f.category.as_str()).collect();
            cats.dedup();
            for cat in cats {
                let fs: Vec<MenuNode> = funcs
                    .iter()
                    .filter(|f| f.category == cat)
                    .map(|f| {
                        let keys = if f.ty == "scalar" { String::new() } else { f.ty.clone() };
                        item(f.name.clone(), keys, MenuAct::UseFunction { name: f.name.clone(), ty: f.ty.clone(), args: f.args })
                    })
                    .collect();
                children.push(MenuNode::Sub(format!("{cat} ({})", fs.len()), fs));
            }
            let n = funcs.iter().map(|f| &f.name).collect::<std::collections::HashSet<_>>().len();
            nodes.push(MenuNode::Sub(format!("{ext} ({n})"), children));
        }
        // plugins: their commands and file formats, then loading one
        let mut plugins: Vec<MenuNode> = self
            .plugins
            .iter()
            .enumerate()
            .map(|(p, pl)| {
                let cmds = pl.commands.iter().enumerate().map(|(c, cmd)| item(cmd.name.clone(), cmd.key.clone().unwrap_or_default(), MenuAct::Plugin(p, c)));
                let opens = pl.formats.iter().map(|f| item(format!("open as {}", f.name), String::new(), MenuAct::OpenAs(f.macro_name.clone())));
                let children: Vec<MenuNode> = cmds.chain(opens).collect();
                MenuNode::Sub(format!("{} ({})", pl.name, children.len()), children)
            })
            .collect();
        let (keys, _) = command_info("load-plugin");
        plugins.push(item("load a plugin".into(), keys.into(), MenuAct::Cmd("load-plugin")));
        nodes.push(MenuNode::Sub(format!("Plugins ({})", self.plugins.len()), plugins));
        let (keys, _) = command_info("load-extension");
        nodes.push(item("list and load extensions".into(), keys.into(), MenuAct::Cmd("load-extension")));
        nodes
    }

    /// The open lists for `path` = [category, index in level 0, index in level 1, ...]:
    /// the category's entries, then the children of each selected submenu.
    pub fn menu_lists(&self, path: &[usize]) -> Vec<Vec<MenuNode>> {
        let mut lists = vec![self.menu_items(path[0])];
        for &i in &path[1..path.len() - 1] {
            match lists.last().and_then(|l| l.get(i)) {
                Some(MenuNode::Sub(_, children)) => {
                    let c = children.clone();
                    lists.push(c);
                }
                _ => break,
            }
        }
        lists
    }

    /// Functions of the loaded extensions, grouped by DuckDB's function categories.
    pub(super) fn refresh_ext_list(&mut self) {
        let sql = "SELECT extension_name, cat, function_name, function_type, bool_or(args) FROM (\
                     SELECT extension_name, function_name, function_type, coalesce(len(parameters), 0) > 0 AS args, \
                       coalesce(unnest(CASE WHEN coalesce(len(categories), 0) > 0 THEN categories ELSE [NULL::VARCHAR] END), 'other') AS cat \
                     FROM duckdb_functions() \
                     WHERE database_name = 'system' AND schema_name = 'main' AND coalesce(extension_name, '') <> '' \
                       AND function_type IN ('scalar', 'aggregate', 'macro', 'table', 'table_macro') \
                       AND NOT starts_with(function_name, '__')) \
                   GROUP BY 1, 2, 3, 4 ORDER BY 1, cat = 'other', 2, 3, 4";
        self.ext_funcs = self
            .db
            .conn
            .prepare(sql)
            .and_then(|mut s| {
                s.query_map([], |r| Ok(ExtFunction { ext: r.get(0)?, category: r.get(1)?, name: r.get(2)?, ty: r.get(3)?, args: r.get(4)? }))?.collect()
            })
            .unwrap_or_default();
    }

    pub(super) fn menu_key(&mut self, key: &str) {
        let Some(mut path) = self.menu.clone() else { return };
        let lists = self.menu_lists(&path);
        path.truncate(lists.len() + 1);
        let depth = lists.len() - 1;
        let cur = &lists[depth];
        let n = cur.len().max(1);
        let i = path[depth + 1].min(n - 1);
        let cats = categories().len();
        let category = |c: usize| Some(vec![c % cats, 0]);
        self.menu = match key {
            "Up" | "k" => Some([&path[..=depth], &[(i + n - 1) % n]].concat()),
            "Down" | "j" => Some([&path[..=depth], &[(i + 1) % n]].concat()),
            "Home" => Some([&path[..=depth], &[0]].concat()),
            "End" => Some([&path[..=depth], &[n - 1]].concat()),
            "PgDn" => Some([&path[..=depth], &[(i + 10).min(n - 1)]].concat()),
            "PgUp" => Some([&path[..=depth], &[i.saturating_sub(10)]].concat()),
            "Right" | "l" | "Enter" if matches!(cur.get(i), Some(MenuNode::Sub(..))) => Some([&path[..=depth + 1], &[0]].concat()),
            "Enter" => {
                self.menu = None;
                if let Some(MenuNode::Item(it)) = cur.get(i) {
                    let it = it.clone();
                    self.run_menu_item(it);
                }
                return;
            }
            // on an entry without a submenu, at any depth: the next category of the menu bar
            "Right" | "l" => category(path[0] + 1),
            "Left" | "h" if depth > 0 => Some(path[..=depth].to_vec()),
            "Left" | "h" => category(path[0] + cats - 1),
            "Tab" => category(path[0] + 1),
            "Esc" | "q" | "F10" | "Bksp" | "^C" => None,
            k => match self.menu_hotkey(k) {
                Some(c) => Some(vec![c, 0]),
                None => self.menu.clone(),
            },
        };
    }

    fn run_menu_item(&mut self, item: MenuItem) {
        match item.act {
            MenuAct::Cmd(cmd) => self.run_cmd(cmd),
            act => {
                self.status.clear();
                let res = match act {
                    MenuAct::Functions(ext) => self.open_functions(ext.as_deref()),
                    MenuAct::UseFunction { name, ty, args } => self.use_function(&name, &ty, args),
                    MenuAct::Plugin(p, c) => {
                        self.run_plugin(p, c);
                        return;
                    }
                    MenuAct::OpenAs(m) => self.open_as(&m),
                    MenuAct::Cmd(_) => unreachable!(),
                };
                match res {
                    Ok(()) => {}
                    Err(e) if e == CANCELLED => self.msg(CANCELLED),
                    Err(e) => self.error(e),
                }
            }
        }
    }
}
