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
        KeyCode::Char(c) => c.to_string(),
        KeyCode::Enter => "Enter".into(),
        KeyCode::Esc => "Esc".into(),
        KeyCode::Backspace => "Bksp".into(),
        KeyCode::Tab => "Tab".into(),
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
impl<B: Backend> App<B> {
    pub fn draw(&mut self) {
        let size = self.term.size().unwrap_or_default();
        let (w, h) = (size.width, size.height);
        self.height = h;
        let body = self.body();
        let mut ops: Vec<(u16, u16, String, Style)> = vec![];
        let g = self.glyphs;
        let mut fetch_err = None;
        // Table: header on row 1, rows from row 2.
        // Column 0 is a gutter marking the cursor and selected rows.
        if let Some(s) = self.sheets.last_mut() {
            // A view follows its source: recount it when it comes back on top.
            if s.id != self.last_top {
                self.last_top = s.id;
                if s.table.view {
                    let sql = format!("SELECT count(*) FROM {}", s.table.q());
                    if let Ok(n) = self.db.conn.query_row(&sql, [], |r| r.get::<_, i64>(0)) {
                        s.nrows = n as u64;
                        s.cache = None;
                    }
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
            let vis = s.vis();
            let nkeys = s.nkeys();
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
                let on_cursor = r == s.cur_row;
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

        // Menu bar on row 0.
        ops.push((0, 0, " ".repeat(w as usize), theme::bar()));
        let mut x = 1u16;
        let mut cat_x = vec![];
        for (i, (label, hot)) in categories().into_iter().enumerate() {
            cat_x.push(x);
            let open = self.menu.as_ref().map(|m| m[0]) == Some(i);
            let base = if open { theme::accent() } else { theme::bar() };
            ops.push((x, 0, format!(" {label} "), base));
            if let Some(p) = label.to_lowercase().find(hot) {
                ops.push((x + 1 + p as u16, 0, label[p..p + 1].to_string(), if open { base } else { theme::bar().patch(theme::hotkey()) }));
            }
            x += label.width() as u16 + 2;
        }
        let hint = "F10 menu  ^H help ";
        if x + hint.len() as u16 + 1 < w {
            ops.push((w - hint.len() as u16, 0, hint.into(), theme::bar()));
        }

        // Status line.
        let status_y = h.saturating_sub(1);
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
                let need = b.rows.len().clamp(1, h.saturating_sub(4) as usize) as u16;
                if by + need + 2 > status_y {
                    by = status_y.saturating_sub(need + 2).max(1);
                }
                let first = b.sel.saturating_sub(need as usize - 1);
                if d >= skip {
                    bx = bx.min(w.saturating_sub(b.bw + 2));
                    let (hw, kw) = (b.hw, b.kw);
                    ops.push((bx, by, format!("{tl}{}{tr}", g.hline.repeat(b.bw as usize)), border));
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

        let _ = self.term.draw(|f| {
            let area = f.area();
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

    /// Line editor on the status line. None when cancelled.
    pub(super) fn prompt(&mut self, label: &str, init: &str) -> Option<String> {
        let mut text: Vec<char> = init.chars().collect();
        let mut pos = text.len();
        // Up/Down walk this prompt's history; `at == past.len()` is the line being typed.
        let past = self.past(label);
        let mut at = past.len();
        let mut draft: Vec<char> = vec![];
        loop {
            let s: String = text.iter().collect();
            let before = text[..pos].iter().map(|c| c.len_utf8()).sum();
            self.prompt_line = Some((label.to_string(), s, before));
            self.draw();
            let ev = self.next_event();
            let k = match ev {
                Ev::Event(Event::Key(k)) if k.kind == KeyEventKind::Press => k,
                Ev::Event(Event::Paste(p)) => {
                    for c in p.chars().filter(|c| !c.is_control()) {
                        text.insert(pos, c);
                        pos += 1;
                    }
                    continue;
                }
                Ev::End => {
                    self.prompt_line = None;
                    return None;
                }
                _ => continue,
            };
            let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
            match k.code {
                KeyCode::Enter => break,
                KeyCode::Esc => {
                    self.prompt_line = None;
                    return None;
                }
                KeyCode::Char('c') if ctrl => {
                    self.prompt_line = None;
                    return None;
                }
                KeyCode::Char('u') if ctrl => {
                    text.drain(..pos);
                    pos = 0;
                }
                KeyCode::Char('a') if ctrl => pos = 0,
                KeyCode::Char('e') if ctrl => pos = text.len(),
                KeyCode::Char(c) if !ctrl => {
                    text.insert(pos, c);
                    pos += 1;
                }
                KeyCode::Backspace if pos > 0 => {
                    pos -= 1;
                    text.remove(pos);
                }
                KeyCode::Delete if pos < text.len() => drop(text.remove(pos)),
                KeyCode::Left => pos = pos.saturating_sub(1),
                KeyCode::Right => pos = (pos + 1).min(text.len()),
                KeyCode::Home => pos = 0,
                KeyCode::End => pos = text.len(),
                KeyCode::Up | KeyCode::Char('p') if (k.code == KeyCode::Up || ctrl) && at > 0 => {
                    if at == past.len() {
                        draft = text.clone();
                    }
                    at -= 1;
                    text = past[at].chars().collect();
                    pos = text.len();
                }
                KeyCode::Down | KeyCode::Char('n') if (k.code == KeyCode::Down || ctrl) && at < past.len() => {
                    at += 1;
                    text = if at == past.len() { draft.clone() } else { past[at].chars().collect() };
                    pos = text.len();
                }
                _ => {}
            }
        }
        self.prompt_line = None;
        let entry: String = text.into_iter().collect();
        self.remember(label, &entry);
        Some(entry)
    }
}
