//! Drawing the screen, the prompt line editor, and key names.

use super::*;

/// Display form of a cell: control characters made visible.
pub(super) fn clean(s: &str, g: &Glyphs) -> String {
    s.chars()
        .map(|c| match c {
            '\n' => g.newline,
            '\t' => ' ',
            c if c.is_control() => g.ctrl,
            c => c,
        })
        .collect()
}

/// Splits a value into lines of at most `w` display columns, keeping its own line breaks.
pub(super) fn wrap(s: &str, w: usize, g: &Glyphs) -> Vec<String> {
    let w = w.max(1);
    let mut out = vec![];
    for line in s.split('\n') {
        let (mut cur, mut used) = (String::new(), 0);
        for c in clean(line, g).chars() {
            let cw = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
            if used + cw > w && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
                used = 0;
            }
            cur.push(c);
            used += cw;
        }
        out.push(cur);
    }
    out
}

/// Truncates to `w` display columns, with an ellipsis when cut.
pub(super) fn fit(s: &str, w: usize, g: &Glyphs) -> String {
    if s.width() <= w {
        return s.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let cw = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if used + cw + 1 > w {
            break;
        }
        out.push(c);
        used += cw;
    }
    if w > 0 {
        out.push(g.more);
    }
    out
}

/// The part of `text` to show in `room` columns so the cursor (byte offset `pos`) is visible,
/// and the cursor's column in it. Cut parts are marked with the ellipsis glyph.
pub fn scroll_to_cursor(text: &str, pos: usize, room: usize, g: &Glyphs) -> (String, usize) {
    let room = room.max(2);
    let chars: Vec<char> = text.chars().collect();
    let cur = text[..pos].chars().count();
    let width = |cs: &[char]| cs.iter().map(|&c| unicode_width::UnicodeWidthChar::width(c).unwrap_or(0)).sum::<usize>();
    if width(&chars) < room {
        return (text.to_string(), width(&chars[..cur]));
    }
    let cw = |i: usize| chars.get(i).map_or(1, |&c| unicode_width::UnicodeWidthChar::width(c).unwrap_or(0));
    // Columns needed from `start` to show the cursor cell, with a leading "…" if cut
    // and a trailing one if text follows the cursor character.
    let need = |start: usize| usize::from(start > 0) + width(&chars[start..cur]) + cw(cur) + usize::from(cur + 1 < chars.len());
    let mut start = 0;
    while start < cur && need(start) > room {
        start += 1;
    }
    let lead = usize::from(start > 0);
    let mut out: String = if lead == 1 { g.more.to_string() } else { String::new() };
    let mut used = lead;
    for i in start..chars.len() {
        let more_after = usize::from(i + 1 < chars.len());
        if used + cw(i) + more_after > room {
            out.push(g.more);
            break;
        }
        out.push(chars[i]);
        used += cw(i);
    }
    (out, lead + width(&chars[start..cur]))
}

pub fn keyname(k: &KeyEvent) -> Option<String> {
    let alt = k.modifiers.contains(KeyModifiers::ALT);
    let shift = k.modifiers.contains(KeyModifiers::SHIFT);
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    Some(match k.code {
        KeyCode::Left if shift => "S-Left".into(),
        KeyCode::Right if shift => "S-Right".into(),
        KeyCode::Up if shift => "S-Up".into(),
        KeyCode::Down if shift => "S-Down".into(),
        KeyCode::Char(c) if alt => format!("M-{c}"),
        KeyCode::Char(c) if ctrl => format!("^{}", c.to_ascii_uppercase()),
        // a name: keys in the command table are separated by spaces
        KeyCode::Char(' ') if shift => "S-Space".into(),
        KeyCode::Char(' ') => "Space".into(),
        KeyCode::Char(c) => c.to_string(),
        KeyCode::Enter => "Enter".into(),
        KeyCode::Esc => "Esc".into(),
        KeyCode::Backspace => "Bksp".into(),
        KeyCode::Tab => "Tab".into(),
        KeyCode::BackTab => "S-Tab".into(),
        KeyCode::Up => "Up".into(),
        KeyCode::Down => "Down".into(),
        KeyCode::Left => "Left".into(),
        KeyCode::Right => "Right".into(),
        KeyCode::PageUp => "PgUp".into(),
        KeyCode::PageDown => "PgDn".into(),
        KeyCode::Home => "Home".into(),
        KeyCode::End => "End".into(),
        KeyCode::Delete => "Del".into(),
        KeyCode::F(n) => format!("F{n}"),
        _ => return None,
    })
}
/// Things to draw: (x, y, text, style), applied in order (later ones cover earlier ones).
type Ops = Vec<(u16, u16, String, Style)>;

impl<B: Backend> App<B> {
    pub fn draw(&mut self) {
        let size = self.term.size().unwrap_or_default();
        let (w, h) = (size.width, size.height);
        self.height = h;
        let status_y = h.saturating_sub(1);
        let mut ops: Ops = vec![];
        let cursor = if self.graph.is_some() {
            self.draw_status(&mut ops, w, status_y)
        } else {
            self.draw_table(&mut ops, w);
            let cat_x = self.draw_menu_bar(&mut ops, w);
            let cursor = self.draw_status(&mut ops, w, status_y);
            self.draw_history(&mut ops, w, status_y);
            self.draw_menus(&mut ops, &cat_x, w, h, status_y);
            cursor
        };
        let ascii = self.glyphs.hline == crate::app::ASCII.hline;
        let (term, graph) = (&mut self.term, &self.graph);
        let _ = term.draw(|f| {
            let area = f.area();
            if let Some(g) = graph {
                g.render(f, Rect::new(0, 0, area.width, status_y.min(area.height)), ascii);
            }
            let buf = f.buffer_mut();
            for (x, y, s, st) in &ops {
                if *y < area.height && *x < area.width {
                    // Styles are complete: reset first so nothing from a layer below (the cursor band) leaks through.
                    let cw = (s.width() as u16).min(area.width - x);
                    buf.set_style(Rect::new(*x, *y, cw, 1), Style::reset());
                    buf.set_stringn(*x, *y, s, (area.width - x) as usize, *st);
                }
            }
            if let Some(p) = cursor {
                f.set_cursor_position(p);
            }
        });
    }

    /// The sheet: column headers on row 1, rows from row 2; column 0 marks the cursor and
    /// selected rows. A fetch error goes to the status line.
    fn draw_table(&mut self, ops: &mut Ops, w: u16) {
        let body = self.body();
        let g = self.glyphs;
        let mut fetch_err = None;
        // categories found in the data take the next colors
        let mut cats = self.categories.clone();
        // Table: header on row 1, rows from row 2.
        // Column 0 is a gutter marking the cursor and selected rows.
        if let Some(s) = self.sheets.last_mut() {
            // A view follows its source: recount it when some data changed since it was read.
            if s.table.view && s.seen_gen != self.data_gen {
                s.seen_gen = self.data_gen;
                let sql = format!("SELECT count(*) FROM {}", s.table.q());
                if let Ok(n) = self.db.conn.query_row(&sql, [], |r| r.get::<_, i64>(0)) {
                    s.nrows = n as u64;
                    s.cache = None;
                }
            }
            s.clamp();
            if s.cur_row < s.top {
                s.top = s.cur_row;
            }
            if s.cur_row >= s.top + body {
                s.top = s.cur_row + 1 - body;
            }
            if let Err(e) = s.ensure_cache(&self.db.conn, body) {
                fetch_err = Some(e.to_string());
                s.cache = None;
            }
            s.auto_widths();
            let placed: Vec<(usize, u16, u16)> = s.layout(w.saturating_sub(1)).into_iter().map(|(j, x, cw)| (j, x + 1, cw)).collect();
            // where things are, for the mouse
            self.geo.cols = placed.iter().map(|&(j, x, cw)| (x, cw, j)).collect();
            self.geo.rows.clear();
            let vis = s.vis();
            let nkeys = s.nkeys();
            // the categories (b): a colored mark in the gutter, the category cell in its color
            let cat_j = vis.iter().position(|&i| s.cols[i].name == plugins::CATEGORY && matches!(s.cols[i].src, Src::Base(_)));
            // Lines of every placed cell of row r (one line unless multiline).
            let lines_of = |s: &Sheet, r: u64| -> Option<Vec<Vec<String>>> {
                let cache = s.cache.as_ref()?;
                let row = cache.rows.get(r.checked_sub(cache.start)? as usize)?;
                Some(
                    placed
                        .iter()
                        .map(|&(j, _, cw)| match &row.cells[j] {
                            None => vec![g.null.to_string()],
                            Some(v) if s.multiline => wrap(v, cw as usize, g),
                            Some(v) => vec![fit(&clean(v, g), cw as usize, g)],
                        })
                        .collect(),
                )
            };
            let height = |cells: &Vec<Vec<String>>| cells.iter().map(Vec::len).max().unwrap_or(1).clamp(1, body as usize) as u64;
            if s.multiline {
                // Scroll until the cursor row fits on screen with all its lines.
                loop {
                    let used: u64 = (s.top..=s.cur_row).map(|r| lines_of(s, r).map_or(1, |c| height(&c))).sum();
                    if used <= body || s.top >= s.cur_row {
                        break;
                    }
                    s.top += 1;
                }
                if let Err(e) = s.ensure_cache(&self.db.conn, body) {
                    fetch_err = Some(e.to_string());
                    s.cache = None;
                }
            }
            for &(j, x, cw) in &placed {
                let c = &s.cols[vis[j]];
                let st = if j == s.cur_col { theme::accent() } else { theme::header(c.key) };
                let sorted = s.sort.iter().find(|(e, _)| *e == c.expr()).map(|(_, d)| if *d { g.desc } else { g.asc });
                let suffix = format!("{}{}", sorted.unwrap_or(""), c.kind().marker());
                let name = fit(&c.name, (cw as usize).saturating_sub(suffix.width()), g);
                let pad = (cw as usize).saturating_sub(name.width() + suffix.width());
                ops.push((x, 1, fit(&format!("{name}{}{suffix}", " ".repeat(pad)), cw as usize, g), st));
                ops.push((x + cw, 1, if j + 1 == nkeys { g.key } else { " " }.into(), theme::dim()));
            }
            // hidden columns are not drawn: a hint at the end of the header says how to get them back
            let hidden = s.cols.iter().filter(|c| c.hidden).count();
            let end = placed.last().map_or(1, |&(_, x, cw)| x + cw + 1);
            if hidden > 0 && end + 2 < w {
                ops.push((end + 1, 1, format!("+{hidden} hidden (gv, C)"), theme::dim()));
            }
            let mut y = 0u64;
            let mut r = s.top;
            while y < body && r < s.nrows {
                let Some(cells) = lines_of(s, r) else { break };
                let sel = s.cache.as_ref().and_then(|c| c.rows.get((r - c.start) as usize)).is_some_and(|row| row.sel);
                let hgt = height(&cells).min(body - y);
                self.geo.rows.push((y as u16 + 2, hgt as u16, r));
                let on_cursor = r == s.cur_row;
                let cat = cat_j.and_then(|j| s.cache.as_ref()?.rows.get((r - s.cache.as_ref()?.start) as usize)?.cells[j].clone());
                if let Some(c) = cat.as_ref().filter(|c| !cats.contains(c)) {
                    cats.push(c.clone());
                }
                let cat_color = cat.as_deref().map(|c| plugins::category_color(&cats, c));
                let line = if on_cursor { theme::cursor_row() } else { Style::new() };
                for k in 0..hgt {
                    let sy = (y + k) as u16 + 2;
                    if on_cursor {
                        ops.push((0, sy, " ".repeat(w as usize), line));
                    }
                    if k == 0 && sel {
                        ops.push((0, sy, g.sel.into(), line.patch(theme::selected())));
                    } else if k == 0 && on_cursor {
                        ops.push((0, sy, g.cur.into(), line.patch(theme::keys())));
                    } else if let Some(color) = cat_color.filter(|_| k == 0) {
                        ops.push((0, sy, if g.hline == "-" { "|" } else { "▌" }.into(), line.patch(Style::new().fg(color))));
                    }
                    for (&(j, x, cw), lines) in placed.iter().zip(&cells) {
                        let c = &s.cols[vis[j]];
                        let text = lines.get(k as usize).map(String::as_str).unwrap_or("");
                        let row = s.cache.as_ref().and_then(|cc| cc.rows.get((r - cc.start) as usize));
                        let null = row.is_some_and(|row| row.cells[j].is_none());
                        let failed = row.is_some_and(|row| row.errs.contains(&j));
                        let mut st = if failed {
                            theme::error()
                        } else if null {
                            theme::null()
                        } else {
                            theme::cell(c.kind(), c.key)
                        };
                        if sel {
                            st = st.patch(theme::selected());
                        }
                        if let Some(color) = cat_color.filter(|_| Some(j) == cat_j) {
                            st = st.patch(Style::new().fg(Color::Black).bg(color));
                        }
                        st = line.patch(st);
                        if on_cursor && j == s.cur_col {
                            st = st.patch(theme::accent());
                        }
                        let pad = " ".repeat((cw as usize).saturating_sub(text.width()));
                        let cell = if c.kind().numeric() { format!("{pad}{text}") } else { format!("{text}{pad}") };
                        ops.push((x, sy, cell, st));
                        let sep = if j + 1 == nkeys { g.key } else { g.col };
                        ops.push((x + cw, sy, sep.into(), line.patch(theme::dim())));
                    }
                }
                y += hgt;
                r += 1;
            }
            if s.nrows == 0 {
                ops.push((1, 2, "(no rows)".into(), theme::dim()));
            }
        }
        if let Some(e) = fetch_err {
            self.error(e);
        }
        self.categories = cats;
    }

    /// The menu bar on row 0; returns where each category starts.
    fn draw_menu_bar(&mut self, ops: &mut Ops, w: u16) -> Vec<u16> {
        // Menu bar on row 0.
        ops.push((0, 0, " ".repeat(w as usize), theme::bar()));
        let mut x = 1u16;
        self.geo.bar.clear();
        let mut cat_x = vec![];
        for (i, (label, hot)) in categories().into_iter().enumerate() {
            cat_x.push(x);
            let open = self.menu.as_ref().map(|m| m[0]) == Some(i);
            let base = if open { theme::accent() } else { theme::bar() };
            ops.push((x, 0, format!(" {label} "), base));
            if let Some(p) = label.to_lowercase().find(hot) {
                ops.push((x + 1 + p as u16, 0, label[p..p + 1].to_string(), if open { base } else { theme::bar().patch(theme::hotkey()) }));
            }
            self.geo.bar.push((x, x + label.width() as u16 + 2));
            x += label.width() as u16 + 2;
        }
        let hint = "F10 menu  ^H help ";
        if x + hint.len() as u16 + 1 < w {
            ops.push((w - hint.len() as u16, 0, hint.into(), theme::bar()));
        }
        cat_x
    }

    /// The status line, or the prompt being typed; returns where the terminal cursor goes.
    fn draw_status(&mut self, ops: &mut Ops, w: u16, status_y: u16) -> Option<Position> {
        let g = self.glyphs;
        // Status line.
        let mut cursor = None;
        if let Some((label, text, pos)) = &self.prompt_line {
            ops.push((0, status_y, " ".repeat(w as usize), Style::new()));
            // A long label gives way to the text, but keeps at least a third of the line.
            let label = fit(label, (w as usize / 3).max(label.width().min(w as usize / 2)), g);
            let lw = label.width() as u16;
            ops.push((0, status_y, label, theme::label()));
            let (shown, cx) = scroll_to_cursor(text, *pos, w.saturating_sub(lw + 1) as usize, g);
            ops.push((lw, status_y, shown, Style::new()));
            cursor = Some(Position::new((lw + cx as u16).min(w.saturating_sub(1)), status_y));
        } else if let Some(path) = self.menu.clone() {
            let lists = self.menu_lists(&path);
            let what = match lists.last().and_then(|l| l.get(*path.last().unwrap_or(&0))) {
                Some(MenuNode::Sub(..)) => "Enter or Right: open this submenu, Left: back".to_string(),
                Some(MenuNode::Item(it)) => match &it.act {
                    MenuAct::Cmd(cmd) => format!("{cmd}  [{}]", it.keys),
                    MenuAct::Functions(_) => "open the functions sheet: Enter on a function adds it as a column".into(),
                    MenuAct::UseFunction { name, ty, .. } => format!("{ty} function {name}: Enter uses it on the cursor column"),
                    MenuAct::Plugin(p, c) => self.plugins.get(*p).and_then(|pl| pl.commands.get(*c)).map_or(String::new(), |c| c.help.clone()),
                    MenuAct::OpenAs(m) => format!("asks a file and opens it with {m}"),
                },
                None => String::new(),
            };
            let msg = format!("{}  Enter run  Esc close    {what}", g.nav);
            ops.push((0, status_y, fit(&msg, w as usize, g), theme::dim()));
        } else if let Some(s) = self.sheets.last() {
            let mut x = 0u16;
            let chip = format!(" {} ", s.name);
            let depth = self.sheets.len();
            if depth > 1 {
                let back = format!(" {}{} ", depth - 1, g.crumb);
                ops.push((x, status_y, back.clone(), theme::bar()));
                x += back.width() as u16;
            }
            ops.push((x, status_y, chip.clone(), theme::accent()));
            x += chip.width() as u16 + 1;
            let mut right: Vec<(String, Style)> = vec![];
            if !self.prefix.is_empty() {
                right.push((format!(" {} ", self.prefix), theme::prefix()));
                right.push((" ".into(), Style::new()));
            }
            if s.nsel > 0 {
                right.push((format!("{} selected  ", s.nsel), theme::selected()));
            }
            right.push((format!("{}/{} rows ", (s.cur_row + 1).min(s.nrows), s.nrows), theme::bar()));
            let rw: u16 = right.iter().map(|(t, _)| t.width() as u16).sum();
            let (msg, st) = match &self.busy {
                Some(b) => (b.clone(), theme::busy()),
                None => (self.status.clone(), if self.status_err { theme::error() } else { Style::new() }),
            };
            ops.push((x, status_y, fit(&msg, w.saturating_sub(x + rw + 1) as usize, g), st));
            let mut rx = w.saturating_sub(rw);
            for (t, st) in right {
                let tw = t.width() as u16;
                ops.push((rx, status_y, t, st));
                rx += tw;
            }
        }
        cursor
    }

    /// The prompt history (or Ctrl-R matches) just above the prompt.
    fn draw_history(&mut self, ops: &mut Ops, w: u16, status_y: u16) {
        let g = self.glyphs;
        // History window just above the prompt: the first item at the bottom, next to the prompt.
        if let Some(p) = &self.prompt_popup {
            let border = Style::new().fg(Color::Blue);
            let [tl, tr, bl, br] = g.corners;
            // at most 20 rows, below the menu bar
            let n = p.items.len().min(20).min(status_y.saturating_sub(3) as usize);
            // room for the title and a "↑ N more" after it
            let widest = p.items.iter().map(|i| clean(i, g).width()).max().unwrap_or(0).max(p.title.width() + 14);
            let inner = (widest + 2).max(30).min(w.saturating_sub(2) as usize);
            let top = status_y.saturating_sub(n.max(1) as u16 + 2);
            ops.push((0, top, format!("{tl}{}{tr}", g.hline.repeat(inner)), border));
            ops.push((2, top, fit(&format!(" {} ", p.title), inner.saturating_sub(2), g), theme::label()));
            // the rows shown keep the selected one in view
            let first = p.sel.saturating_sub(n.saturating_sub(1));
            for k in 0..n {
                let idx = first + k;
                let y = top + (n - k) as u16;
                let text = fit(&clean(&p.items[idx], g), inner - 2, g);
                let pad = " ".repeat((inner - 2).saturating_sub(text.width()));
                let st = if idx == p.sel { theme::accent() } else { Style::new() };
                ops.push((0, y, g.vline.into(), border));
                ops.push((1, y, format!(" {text}{pad} "), st));
                ops.push((inner as u16 + 1, y, g.vline.into(), border));
            }
            if n == 0 {
                ops.push((0, top + 1, format!("{}{}", g.vline, fit(" no match", inner, g)), theme::dim()));
            }
            ops.push((0, top + n.max(1) as u16 + 1, format!("{bl}{}{br}", g.hline.repeat(inner)), border));
            // the rows out of view, on the borders: the list goes up from the prompt
            let (above, below) = (p.items.len().saturating_sub(first + n), first);
            let (up, down) = if g.hline == "-" { ("^", "v") } else { ("↑", "↓") };
            for (count, arrow, y) in [(above, up, top), (below, down, top + n as u16 + 1)] {
                if count > 0 && n > 0 {
                    let s = format!(" {arrow} {count} more ");
                    ops.push(((inner + 1).saturating_sub(s.width() + 1) as u16, y, s, theme::label()));
                }
            }
        }
    }

    /// The open menus, drawn last so they cover the rest.
    fn draw_menus(&mut self, ops: &mut Ops, cat_x: &[u16], w: u16, h: u16, status_y: u16) {
        let g = self.glyphs;
        self.geo.boxes.clear();
        // Open menu: one box per open level, each next to the entry it was opened from,
        // drawn last so they cover the table.
        if let Some(path) = self.menu.clone() {
            let lists = self.menu_lists(&path);
            let border = Style::new().fg(Color::Blue);
            let [tl, tr, bl, br] = g.corners;
            struct MenuBox<'a> {
                rows: Vec<(&'a str, String)>,
                sel: usize,
                hw: usize,
                kw: usize,
                bw: u16,
            }
            let boxes: Vec<MenuBox> = lists
                .iter()
                .enumerate()
                .map(|(d, list)| {
                    let rows: Vec<(&str, String)> = list
                        .iter()
                        .map(|n| match n {
                            MenuNode::Item(it) => (it.label.as_str(), it.keys.clone()),
                            MenuNode::Sub(l, _) => (l.as_str(), g.crumb.to_string()),
                        })
                        .collect();
                    let hw = rows.iter().map(|(l, _)| l.width()).max().unwrap_or(0).min(w as usize / 2);
                    let kw = rows.iter().map(|(_, k)| k.width()).max().unwrap_or(0);
                    let sel = path.get(d + 1).copied().unwrap_or(0).min(list.len().saturating_sub(1));
                    MenuBox { rows, sel, hw, kw, bw: (hw + kw + 5) as u16 }
                })
                .collect();
            // When the levels don't fit side by side, leave out the outer ones: the deepest
            // level, where the cursor is, stays visible.
            let width_from = |s: usize| boxes[s..].iter().map(|b| b.bw + 2).sum::<u16>();
            let mut skip = 0;
            while skip + 1 < boxes.len() && width_from(skip) > w {
                skip += 1;
            }
            // start under the category, shifted left as needed for the levels shown to fit
            let mut bx = cat_x[path[0]].min(w.saturating_sub(width_from(skip)));
            let mut by = 1u16;
            for (d, b) in boxes.iter().enumerate() {
                // as many rows as fit between the menu bar and the status line, moving up if needed
                let need = b.rows.len().min(h.saturating_sub(4) as usize).max(1) as u16;
                if by + need + 2 > status_y {
                    by = status_y.saturating_sub(need + 2).max(1);
                }
                let first = b.sel.saturating_sub(need as usize - 1);
                if d >= skip {
                    bx = bx.min(w.saturating_sub(b.bw + 2));
                    let (hw, kw) = (b.hw, b.kw);
                    ops.push((bx, by, format!("{tl}{}{tr}", g.hline.repeat(b.bw as usize)), border));
                    self.geo.boxes.push(MenuBoxGeo { x: bx, y: by, w: b.bw + 2, first, rows: need as usize, depth: d });
                    for (k, (label, keys)) in b.rows.iter().skip(first).take(need as usize).enumerate() {
                        let y = by + 1 + k as u16;
                        let on = first + k == b.sel;
                        // the deepest level has the cursor; the levels above show the path to it
                        let st = if on && d + 1 == boxes.len() { theme::accent() } else if on { theme::bar() } else { Style::new() };
                        ops.push((bx, y, g.vline.into(), border));
                        ops.push((bx + 1, y, format!(" {:<hw$}  ", fit(label, hw, g)), st));
                        ops.push((bx + 1 + hw as u16 + 3, y, format!("{keys:>kw$}  "), if on { st } else { theme::keys() }));
                        ops.push((bx + b.bw + 1, y, g.vline.into(), border));
                    }
                    ops.push((bx, by + 1 + need, format!("{bl}{}{br}", g.hline.repeat(b.bw as usize)), border));
                    bx += b.bw + 2;
                }
                // the next level opens level with the selected entry
                by += (b.sel - first) as u16;
            }
        }
    }


    /// Fuzzy picker: typing filters `items` (in the window above the prompt), Up/Down choose,
    /// Enter returns the chosen item's index, Esc None.
    pub(super) fn pick(&mut self, label: &str, items: &[String]) -> Option<usize> {
        self.pick_from(label, items, 0)
    }

    /// `pick` with item `sel` chosen at first.
    pub(super) fn pick_from(&mut self, label: &str, items: &[String], sel: usize) -> Option<usize> {
        self.pick_list(label, items, sel, false).map(|r| r.unwrap_or(0))
    }

    /// `pick`, or typed text that is not one of `items` (offered first, as "new: ...").
    pub(super) fn pick_or_type(&mut self, label: &str, items: &[String]) -> Option<String> {
        self.pick_list(label, items, 0, true).map(|r| r.map(|i| items[i].clone()).unwrap_or_else(|t| t))
    }

    /// Ok(index) of the chosen item; with `free`, Err(the typed text) for a new one.
    fn pick_list(&mut self, label: &str, items: &[String], mut sel: usize, free: bool) -> Option<Result<usize, String>> {
        let mut q = Line::new("");
        let result = loop {
            let typed = q.string();
            let new = free && !typed.trim().is_empty() && !items.iter().any(|i| *i == typed.trim());
            let hits: Vec<Option<usize>> = new.then_some(None).into_iter().chain(line::ranked(items, &typed, false).into_iter().map(Some)).collect();
            sel = sel.min(hits.len().saturating_sub(1));
            self.prompt_line = Some((label.to_string(), q.string(), q.byte_pos()));
            let title = format!("{}/{} · ↑↓ choose · Enter run · Esc close", hits.len(), items.len());
            let shown = hits.iter().map(|h| h.map_or_else(|| format!("new: {}", typed.trim()), |i| items[i].clone())).collect();
            self.prompt_popup = Some(Popup { title, items: shown, sel });
            self.draw();
            let k = match self.next_event() {
                Ev::Event(Event::Key(k)) if k.kind == KeyEventKind::Press => k,
                Ev::Event(Event::Paste(p)) => {
                    q.insert(&p);
                    sel = 0;
                    continue;
                }
                Ev::End => break None,
                _ => continue,
            };
            let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
            match k.code {
                KeyCode::Enter => break hits.get(sel).map(|h| h.ok_or_else(|| typed.trim().to_string())),
                KeyCode::Esc => break None,
                KeyCode::Char('c' | 'g') if ctrl => break None,
                // Up goes up the list, away from the best match next to the prompt
                KeyCode::Up => sel += 1,
                KeyCode::Char('p') if ctrl => sel += 1,
                KeyCode::Down => sel = sel.saturating_sub(1),
                KeyCode::Char('n') if ctrl => sel = sel.saturating_sub(1),
                _ => {
                    if q.key(&k) == line::Edit::Changed {
                        sel = 0;
                    }
                }
            }
        };
        self.prompt_line = None;
        self.prompt_popup = None;
        result
    }

    /// Line editor on the status line, with shell keys (see `line.rs`). Up/Down walk this prompt's
    /// history, shown in a small window above; Ctrl-R searches it (fzf-like). None when cancelled.
    /// `key`: the history used and added to (None: no history, e.g. yes/no questions).
    pub(super) fn prompt(&mut self, label: &str, init: &str, key: Option<&str>) -> Option<String> {
        let mut line = Line::new(init);
        let past = key.map(|k| self.past(k)).unwrap_or_default(); // oldest first
        // Up/Down: `at == past.len()` is the line being typed, kept in `draft`
        let mut at = past.len();
        let mut draft = String::new();
        // Ctrl-R: the query, its matches (best first), the selected one, the line before
        let mut search: Option<(Line, Vec<String>, usize, String)> = None;
        let result = loop {
            match &search {
                Some((q, hits, sel, _)) => {
                    self.prompt_line = Some((format!("{label}history search: "), q.string(), q.byte_pos()));
                    let title = format!("{}/{} · ↑↓ choose · Enter take · Esc back", hits.len(), past.len());
                    self.prompt_popup = Some(Popup { title, items: hits.clone(), sel: *sel });
                }
                None => {
                    self.prompt_line = Some((label.to_string(), line.string(), line.byte_pos()));
                    self.prompt_popup = (at < past.len()).then(|| Popup {
                        title: "history · ↑↓ · Ctrl-R search".into(),
                        items: past.iter().rev().cloned().collect(),
                        sel: past.len() - 1 - at,
                    });
                }
            }
            self.draw();
            let k = match self.next_event() {
                Ev::Event(Event::Key(k)) if k.kind == KeyEventKind::Press => k,
                Ev::Event(Event::Paste(p)) => {
                    match &mut search {
                        Some((q, hits, sel, _)) => {
                            q.insert(&p);
                            (*hits, *sel) = (line::search(&past, &q.string()), 0);
                        }
                        None => line.insert(&p),
                    }
                    continue;
                }
                Ev::End => break None,
                _ => continue,
            };
            let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
            if let Some((mut q, mut hits, mut sel, before)) = search.take() {
                let up = (sel + 1).min(hits.len().saturating_sub(1));
                // false: the search is over (an entry taken, or cancelled)
                let searching = match k.code {
                    KeyCode::Enter | KeyCode::Tab => {
                        if let Some(h) = hits.get(sel) {
                            line.set(h);
                        }
                        false
                    }
                    KeyCode::Esc => {
                        line.set(&before);
                        false
                    }
                    KeyCode::Char('g' | 'c') if ctrl => {
                        line.set(&before);
                        false
                    }
                    // Up goes up the list: away from the best match, which is next to the prompt
                    KeyCode::Up => {
                        sel = up;
                        true
                    }
                    KeyCode::Char('p' | 'r') if ctrl => {
                        sel = up;
                        true
                    }
                    KeyCode::Down => {
                        sel = sel.saturating_sub(1);
                        true
                    }
                    KeyCode::Char('n') if ctrl => {
                        sel = sel.saturating_sub(1);
                        true
                    }
                    _ => {
                        if q.key(&k) == line::Edit::Changed {
                            (hits, sel) = (line::search(&past, &q.string()), 0);
                        }
                        true
                    }
                };
                if searching {
                    search = Some((q, hits, sel, before));
                }
                continue;
            }
            match k.code {
                KeyCode::Enter => break Some(line.string()),
                KeyCode::Esc => break None,
                KeyCode::Char('c') if ctrl => break None,
                KeyCode::Char('r') if ctrl => {
                    // like fzf: what is typed so far is the first query
                    let q = Line::new(&line.string());
                    let hits = line::search(&past, &q.string());
                    search = Some((q, hits, 0, line.string()));
                }
                KeyCode::Up | KeyCode::Char('p') if (k.code == KeyCode::Up || ctrl) && at > 0 => {
                    if at == past.len() {
                        draft = line.string();
                    }
                    at -= 1;
                    line.set(&past[at]);
                }
                KeyCode::Down | KeyCode::Char('n') if (k.code == KeyCode::Down || ctrl) && at < past.len() => {
                    at += 1;
                    line.set(if at == past.len() { &draft } else { &past[at] });
                }
                _ => {
                    line.key(&k);
                }
            }
        };
        self.prompt_line = None;
        self.prompt_popup = None;
        if let (Some(entry), Some(k)) = (&result, key) {
            self.remember(k, entry);
        }
        result
    }

    /// Several fields on one prompt line: Tab / Shift-Tab go to the next / previous field,
    /// Up/Down walk the history of the field's kind, Enter gives them all. None when cancelled.
    pub(super) fn prompt_fields(&mut self, fields: &[(&str, &str)]) -> Option<Vec<String>> {
        const SEP: &str = "  ";
        let mut lines: Vec<Line> = fields.iter().map(|(_, init)| Line::new(init)).collect();
        let pasts: Vec<Vec<String>> = fields.iter().map(|(l, _)| history_key(l).map(|k| self.past(k)).unwrap_or_default()).collect();
        // per field: where in its history (len = the line being typed, kept in drafts)
        let mut at: Vec<usize> = pasts.iter().map(|p| p.len()).collect();
        let mut drafts = vec![String::new(); fields.len()];
        let mut cur = 0;
        let result = loop {
            // the first label is the prompt's; the others are part of the line, the cursor in the current field
            let mut text = String::new();
            let mut pos = 0;
            for (i, l) in lines.iter().enumerate() {
                if i > 0 {
                    text += SEP;
                    text += fields[i].0;
                }
                if i == cur {
                    pos = text.len() + l.byte_pos();
                }
                text += &l.string();
            }
            self.prompt_line = Some((fields[0].0.to_string(), text, pos));
            self.prompt_popup = None;
            self.draw();
            let k = match self.next_event() {
                Ev::Event(Event::Key(k)) if k.kind == KeyEventKind::Press => k,
                Ev::Event(Event::Paste(p)) => {
                    lines[cur].insert(&p);
                    continue;
                }
                Ev::End => break None,
                _ => continue,
            };
            let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
            let n = fields.len();
            match k.code {
                KeyCode::Enter => break Some(lines.iter().map(|l| l.string()).collect::<Vec<_>>()),
                KeyCode::Esc => break None,
                KeyCode::Char('c') if ctrl => break None,
                KeyCode::Tab => cur = (cur + 1) % n,
                KeyCode::BackTab => cur = (cur + n - 1) % n,
                KeyCode::Up if at[cur] > 0 => {
                    if at[cur] == pasts[cur].len() {
                        drafts[cur] = lines[cur].string();
                    }
                    at[cur] -= 1;
                    lines[cur].set(&pasts[cur][at[cur]]);
                }
                KeyCode::Down if at[cur] < pasts[cur].len() => {
                    at[cur] += 1;
                    lines[cur].set(if at[cur] == pasts[cur].len() { &drafts[cur] } else { &pasts[cur][at[cur]] });
                }
                _ => {
                    lines[cur].key(&k);
                }
            }
        };
        self.prompt_line = None;
        if let Some(values) = &result {
            for ((l, _), v) in fields.iter().zip(values) {
                if let Some(k) = history_key(l) {
                    self.remember(k, v);
                }
            }
        }
        result
    }
}
