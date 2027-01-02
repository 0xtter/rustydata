//! What every graph shares: a frame (title, the keys at the bottom), a body (the chart) and, on
//! the right, a panel that lists the series in their colors with the values under the cursor.
//! The cursor moves between bars, bins or intervals (arrows, h/j/k/l, Home/End); PgUp/PgDn scroll
//! the panel when the series do not fit; Tab/S-Tab pick one series, the others in gray.

use super::*;
use ratatui::buffer::Buffer;
use ratatui::style::Modifier;
use ratatui::text::Span;

/// The series that gathers the values beyond the ones shown.
pub(super) const OTHER: &str = "(other)";

pub struct Graph {
    pub title: String,
    pub series: Vec<String>,
    /// Each bar, bin or interval: its label and one value per series (NaN: none). Empty for points.
    pub groups: Vec<(String, Vec<f64>)>,
    pub body: Body,
    /// What a value is ("rows", "sum amount"), for the panel.
    pub what: String,
    /// Counts or sums: values add up, so totals and shares mean something.
    pub additive: bool,
    /// The groups follow each other (bins, intervals): the panel says where one ends.
    pub ranges: bool,
    /// The group under the cursor.
    pub cur: usize,
    /// The first series listed in the panel.
    pub scroll: usize,
    /// The series picked with Tab: in its color, every other in gray.
    pub sel: Option<usize>,
    /// An interval chart's interval, which + and - change.
    pub interval: Option<String>,
    /// For Enter: the SQL condition of each group's rows, and the expression whose values are the
    /// series (None: the series are not values of the rows, like sum and mean).
    pub drill: Option<(Vec<String>, Option<String>)>,
}

pub enum Body {
    /// One vertical bar (or point of each line) per group, the series stacked: intervals.
    Columns(Draw),
    /// One row of bars per group, each series on its own scale: distributions, bars by label.
    Rows,
    /// Points of each series (x, y), joined by lines or not.
    Points { x: Scale, y: Scale, points: Vec<Vec<(f64, f64)>>, lines: bool },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Draw {
    Stacked,
    /// Each bar is 100%: the share of each series.
    Percent,
    /// Every series from 0, the smaller ones in front.
    Overlaid,
    Lines,
}

/// An axis: its name, bounds and labels (evenly spread).
pub struct Scale {
    pub name: String,
    pub lo: f64,
    pub hi: f64,
    pub labels: Vec<String>,
}

/// Rounded steps for an axis from 0 to `hi`: (top, step), about 4 steps.
pub(super) fn ticks(hi: f64) -> (f64, f64) {
    let raw = (hi / 4.0).max(f64::MIN_POSITIVE);
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * mag).find(|s| *s >= raw).unwrap_or(10.0 * mag);
    ((hi / step).ceil().max(1.0) * step, step)
}

fn fmt_val(v: f64) -> String {
    if v.is_nan() { "-".into() } else { fmt_num(v) }
}

pub(super) const DIM: Style = Style::new().fg(Color::DarkGray);
/// The cursor's label and marker.
pub(super) const CURSOR: Style = Style::new().fg(Color::Black).bg(Color::Yellow);

impl Graph {
    pub(super) fn new(title: String, series: Vec<String>, groups: Vec<(String, Vec<f64>)>, body: Body) -> Graph {
        Graph { title, series, groups, body, what: "rows".into(), additive: true, ranges: false, cur: 0, scroll: 0, sel: None, interval: None, drill: None }
    }

    /// What the cursor moves over, for the panel and the keys line.
    fn unit(&self) -> &'static str {
        match self.body {
            Body::Columns(_) => "interval",
            _ if self.ranges => "bin",
            _ => "bar",
        }
    }

    /// A key on the graph; false when it is not one of the graph's (q, Esc close it).
    pub fn key(&mut self, key: &str) -> bool {
        let last = self.groups.len().saturating_sub(1);
        let n = self.series.len();
        match key {
            // Tab / S-Tab through the series, then back to all of them
            "Tab" if n > 1 => self.sel = self.sel.map_or(Some(0), |s| Some(s + 1).filter(|&s| s < n)),
            "S-Tab" if n > 1 => self.sel = self.sel.map_or(Some(n - 1), |s| s.checked_sub(1)),
            "Esc" if self.sel.is_some() => self.sel = None,
            "Left" | "Up" | "h" | "k" => self.cur = self.cur.saturating_sub(1),
            "Right" | "Down" | "l" | "j" => self.cur = (self.cur + 1).min(last),
            "Home" | "0" => self.cur = 0,
            "End" | "$" => self.cur = last,
            "PgUp" => self.scroll = self.scroll.saturating_sub(5),
            "PgDn" => self.scroll = (self.scroll + 5).min(self.series.len().saturating_sub(1)),
            _ => return false,
        }
        true
    }

    pub(crate) fn color(&self, i: usize) -> Color {
        let own = if self.series[i] == OTHER { Color::DarkGray } else { COLORS.get(i).copied().unwrap_or(Color::DarkGray) };
        match self.sel {
            Some(s) if s != i => Color::DarkGray,
            // a gray series picked: white to stand out
            Some(_) if own == Color::DarkGray => Color::White,
            _ => own,
        }
    }

    /// The series in drawing order: the picked one last, over the others.
    pub(super) fn order(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.series.len()).filter(|&i| Some(i) != self.sel).chain(self.sel)
    }

    pub fn render(&self, f: &mut ratatui::Frame, area: Rect, ascii: bool) {
        let inner = ratatui::widgets::Block::bordered().inner(area);
        let names = self.series.iter().map(|s| s.chars().count()).max().unwrap_or(4) as u16;
        // the panel when there is room; without it, the series go in the title
        // the room left wins over the wish (a narrow terminal)
        let pw = if inner.width >= 50 { (names + 16).max(26).min(inner.width * 2 / 5) } else { 0 };
        let chart = Rect { width: inner.width - pw, ..inner };
        let panel = Rect { x: chart.right(), width: pw, ..inner };
        let mut head = vec![Span::raw(format!(" {} ", self.title))];
        if pw == 0 && self.series.len() > 1 {
            head.extend(self.series.iter().enumerate().map(|(i, s)| Span::styled(format!(" {} {s} ", if ascii { "#" } else { "■" }), Style::new().fg(self.color(i)))));
        }
        let arrows = match (&self.body, ascii) {
            (Body::Points { .. }, _) => "",
            (Body::Columns(_), false) => "←/→ ",
            (Body::Columns(_), true) => "<-/-> ",
            (Body::Rows, false) => "↑/↓ ",
            (Body::Rows, true) => "up/down ",
        };
        let mut keys = String::new();
        if !arrows.is_empty() {
            keys += &format!(" {arrows}{}", self.unit());
        }
        if self.interval.is_some() {
            keys += "  +/- zoom";
        }
        if pw > 0 && self.series.len() > self.panel_rows(panel) {
            keys += "  PgUp/PgDn legend";
        }
        if self.series.len() > 1 {
            keys += if self.sel.is_some() { "  Tab series  Esc all" } else { "  Tab series" };
        }
        if self.drill.is_some() {
            keys += "  Enter rows";
        }
        keys += "  s save  q close ";
        let block = ratatui::widgets::Block::bordered().title(Line::from(head)).title_bottom(keys);
        f.render_widget(block, area);
        if chart.width < 10 || chart.height < 4 {
            return;
        }
        match &self.body {
            Body::Columns(Draw::Lines) => self.column_lines(f, chart, ascii),
            Body::Columns(draw) => self.columns(*draw, f.buffer_mut(), chart, ascii),
            Body::Rows => self.rows(f, chart, ascii),
            Body::Points { x, y, points, lines } => {
                let marker = if ascii { Marker::Dot } else { Marker::Braille };
                let kind = if *lines { GraphType::Line } else { GraphType::Scatter };
                let sets: Vec<Dataset> = self.order().map(|i| Dataset::default().marker(marker).graph_type(kind).style(Style::new().fg(self.color(i))).data(&points[i])).collect();
                let axis = |s: &Scale| Axis::default().title(Span::styled(s.name.clone(), DIM)).bounds([s.lo, s.hi]).labels(s.labels.clone());
                f.render_widget(Chart::new(sets).x_axis(axis(x)).y_axis(axis(y)).legend_position(None), chart);
            }
        }
        if pw > 0 {
            self.panel(f.buffer_mut(), panel, ascii);
        }
    }

    /// Rows of the panel for the series.
    fn panel_rows(&self, area: Rect) -> usize {
        let head = if matches!(self.body, Body::Points { .. }) { 2 } else { 5 };
        area.height.saturating_sub(head) as usize
    }

    /// One row of bars per group (horizontal), the cursor's label highlighted; the groups around the
    /// cursor when they do not all fit.
    fn rows(&self, f: &mut ratatui::Frame, area: Rect, ascii: bool) {
        let n = self.series.len();
        // bars take integers: each series scaled to its own largest value (they can be in different
        // units), the true value written on the bar
        let max: Vec<f64> = (0..n).map(|i| self.groups.iter().filter_map(|g| g.1.get(i).copied()).filter(|v| !v.is_nan()).fold(0.0, f64::max).max(f64::MIN_POSITIVE)).collect();
        let scaled = |i: usize, v: f64| (v.max(0.0) / max[i] * 1_000_000.0) as u64;
        let gap = if n == 1 { 0 } else { 1 };
        let fit = ((area.height as usize + gap) / (n + gap)).max(1);
        let off = self.cur.saturating_sub(fit / 2).min(self.groups.len().saturating_sub(fit));
        let mut chart = BarChart::default().direction(Direction::Horizontal).bar_width(1).bar_gap(0).group_gap(gap as u16).max(1_000_000);
        for (g, (label, vals)) in self.groups.iter().enumerate().skip(off).take(fit) {
            let style = if g == self.cur { CURSOR } else { Style::new() };
            let bars: Vec<Bar> = vals
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    // the group's label on its first bar
                    let b = Bar::default().value(scaled(i, *v)).text_value(fmt_val(*v)).style(Style::new().fg(self.color(i)));
                    b.label(if i == 0 { Line::styled(label.clone(), style) } else { Line::default() })
                })
                .collect();
            chart = chart.data(BarGroup::default().bars(&bars));
        }
        if ascii {
            chart = chart.bar_set(ratatui::symbols::bar::Set { full: "#", seven_eighths: "#", three_quarters: "#", five_eighths: "#", half: "#", three_eighths: "#", one_quarter: "#", one_eighth: "#", empty: " " });
        }
        f.render_widget(chart, area);
    }

    /// The cursor's group (its label, where it ends, the total) and each series' value, or for
    /// points each series' number of points.
    fn panel(&self, buf: &mut Buffer, area: Rect, ascii: bool) {
        for y in area.y..area.bottom() {
            buf[(area.x, y)].set_symbol(if ascii { "|" } else { "│" }).set_style(DIM);
        }
        let (x, w) = (area.x + 2, area.width.saturating_sub(3) as usize);
        let bold = Style::new().add_modifier(Modifier::BOLD);
        // per series: its value and, for counts and sums, its share
        // the heading lines, then a blank line, then the series
        let mut head: Vec<(String, Style)> = vec![];
        let nums: Vec<String> = if let Body::Points { points, .. } = &self.body {
            head.push(("points per series".into(), bold));
            points.iter().map(|p| p.len().to_string()).collect()
        } else {
            let vals = &self.groups[self.cur].1;
            head.push((self.groups[self.cur].0.clone(), bold.fg(Color::Yellow)));
            if let Some(next) = self.groups.get(self.cur + 1).filter(|_| self.ranges) {
                head.push((format!("until {}", next.0), DIM));
            }
            head.push((format!("{} {} of {}", self.unit(), self.cur + 1, self.groups.len()), DIM));
            // stacked series share their group's total; side by side ones, each its own total
            let stacked = matches!(self.body, Body::Columns(_));
            let sum = |vs: Vec<f64>| vs.into_iter().filter(|v| !v.is_nan()).sum::<f64>();
            let total = sum(vals.clone());
            if stacked && self.additive {
                head.push((format!("{}: {}", self.what, fmt_num(total)), bold));
            } else if self.additive && self.groups.len() > 1 {
                head.push(("value, share of all".into(), DIM));
            }
            (0..self.series.len())
                .map(|i| {
                    let v = vals[i];
                    let whole = if stacked { total } else { sum(self.groups.iter().map(|g| g.1[i]).collect()) };
                    let share = if self.additive && whole > 0.0 && !v.is_nan() && (stacked || self.groups.len() > 1) { format!(" {:>3.0}%", v / whole * 100.0) } else { String::new() };
                    format!("{}{share}", fmt_val(v))
                })
                .collect()
        };
        for (i, (text, style)) in head.iter().enumerate() {
            buf.set_stringn(x, area.y + i as u16, text, w, *style);
        }
        let first = area.y + head.len() as u16 + 1;
        let rows = area.bottom().saturating_sub(first) as usize;
        if rows == 0 {
            return;
        }
        let mut scroll = self.scroll.min(self.series.len().saturating_sub(rows));
        if let Some(s) = self.sel {
            // the picked series in view (above the "more" row)
            scroll = scroll.min(s).max((s + 2).saturating_sub(rows)).min(self.series.len().saturating_sub(rows));
        }
        if scroll > 0 {
            buf.set_stringn(x, first - 1, format!("{} {scroll} more", if ascii { "^" } else { "↑" }), w, DIM);
        }
        let more = self.series.len().saturating_sub(scroll + rows);
        // the last row says how many are below
        let fit = if more > 0 { rows - 1 } else { rows };
        // the numbers get their width, the names the rest
        let vw = nums.iter().map(|n| n.chars().count()).max().unwrap_or(1).min(w.saturating_sub(6));
        let values = if let Body::Points { .. } = self.body { None } else { Some(&self.groups[self.cur].1) };
        for (r, i) in (scroll..self.series.len()).take(fit).enumerate() {
            let y = first + r as u16;
            let empty = values.is_some_and(|v| v[i] == 0.0 || v[i].is_nan());
            buf.set_stringn(x, y, if ascii { "#" } else { "■" }, 1, Style::new().fg(self.color(i)));
            let name = if Some(i) == self.sel {
                Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD)
            } else if empty || self.sel.is_some() {
                DIM
            } else {
                Style::new()
            };
            buf.set_stringn(x + 2, y, &self.series[i], w.saturating_sub(vw + 3), name);
            let nx = x + w as u16 - nums[i].chars().count().min(vw) as u16;
            buf.set_stringn(nx, y, &nums[i], vw, Style::new());
        }
        if more > 0 {
            let more = self.series.len() - scroll - fit;
            buf.set_stringn(x, first + fit as u16, format!("{} {more} more", if ascii { "v" } else { "↓" }), w, DIM);
        }
    }
}
