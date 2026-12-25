//! The mouse: the wheel scrolls, a click moves the cursor (a header: that column), opens a menu
//! category, an entry of an open menu (a submenu, or runs the command). Positions come from what
//! the last draw put where (`Geo`).

use super::*;
use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

/// An open menu's box: top-left corner, width, first entry shown, entries shown, level.
pub struct MenuBoxGeo {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub first: usize,
    pub rows: usize,
    pub depth: usize,
}

/// Where the last draw put things.
#[derive(Default)]
pub struct Geo {
    /// Columns of the table: (x, width, index in the visible columns).
    pub cols: Vec<(u16, u16, usize)>,
    /// Rows of the table: (screen line, lines it takes, row number).
    pub rows: Vec<(u16, u16, u64)>,
    /// Menu bar categories: (start, end) columns.
    pub bar: Vec<(u16, u16)>,
    pub boxes: Vec<MenuBoxGeo>,
}

/// Rows the wheel moves.
const WHEEL: u64 = 3;

impl<B: Backend> App<B> {
    pub(super) fn mouse(&mut self, m: MouseEvent) {
        if self.graph.is_some() {
            return;
        }
        let (x, y) = (m.column, m.row);
        match m.kind {
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let down = matches!(m.kind, MouseEventKind::ScrollDown);
                if self.menu.is_some() {
                    self.menu_key(if down { "Down" } else { "Up" });
                } else if let Some(s) = self.sheets.last_mut() {
                    s.cur_row = if down { s.cur_row + WHEEL } else { s.cur_row.saturating_sub(WHEEL) };
                }
            }
            MouseEventKind::Down(MouseButton::Left) => self.click(x, y),
            _ => {}
        }
    }

    fn click(&mut self, x: u16, y: u16) {
        // the menu bar: open the category, or close it when it is the one open
        if y == 0 {
            if let Some(c) = self.geo.bar.iter().position(|&(a, b)| (a..b).contains(&x)) {
                let open = self.menu.as_ref().map(|m| m[0]);
                if open == Some(c) {
                    self.menu = None;
                } else {
                    self.refresh_ext_list();
                    self.menu = Some(vec![c, 0]);
                }
            }
            return;
        }
        if let Some(path) = self.menu.clone() {
            // an entry of an open menu, the deepest box first (it is drawn on top)
            let hit = self.geo.boxes.iter().rev().find_map(|b| {
                let inside = x > b.x && x < b.x + b.w - 1 && y > b.y && y <= b.y + b.rows as u16;
                inside.then(|| (b.depth, b.first + (y - b.y - 1) as usize))
            });
            match hit {
                Some((depth, item)) => {
                    // select it at its level (closing deeper ones), then open or run it
                    let mut p = path[..=depth].to_vec();
                    p.push(item);
                    self.menu = Some(p);
                    self.menu_key("Enter");
                }
                None => self.menu = None,
            }
            return;
        }
        // the table: a header picks a column, a cell the row and the column
        let Some(&(_, _, col)) = self.geo.cols.iter().find(|&&(cx, w, _)| x >= cx && x < cx + w + 1) else { return };
        let row = self.geo.rows.iter().find(|&&(ry, h, _)| y >= ry && y < ry + h).map(|r| r.2);
        let s = self.shm();
        s.cur_col = col;
        if let Some(r) = row {
            s.cur_row = r;
        }
    }
}
