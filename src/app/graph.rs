//! Graphs (`.` and `g.`): the cursor column, or every numeric column, against the key columns.
//! No key: the column's distribution. A number or date key: points, one series per value of the
//! other keys. Only other keys: bars of each column's aggregator per value. The data is fetched
//! once, by DuckDB (bins, groups, a sample of the points), then drawn with ratatui's widgets.
//! Every graph shares one frame, panel and keys (`view.rs`).
//! A date column, or a text column against a number or date key: the rows per interval
//! (`intervals.rs`), one color per value, as bars or lines.
//! `z.` changes the settings (chart type, bins, bars, series, points, lines, interval) for the session.

use super::*;

mod intervals; // the rows per interval of a date or number, drawn as bars or lines
mod view; // the frame, panel and keys every graph shares

use view::{Body, Draw, Scale, OTHER};
pub use view::Graph;
use ratatui::layout::Direction;
use ratatui::symbols::Marker;
use ratatui::text::Line;
use ratatui::widgets::{Axis, Bar, BarChart, BarGroup, Chart, Dataset, GraphType};

/// Most bins of a distribution when they fit the height (`auto`).
const BINS: usize = 20;
/// Series colors, each unlike the others (the light ANSI ones look like the normal ones in many
/// themes): the six hues, white, then 256-color orange, pink, brown, violet. Series beyond: gray.
const COLORS: [Color; 11] = [
    Color::Cyan,
    Color::Yellow,
    Color::Magenta,
    Color::Green,
    Color::Red,
    Color::Blue,
    Color::White,
    Color::Indexed(208),
    Color::Indexed(205),
    Color::Indexed(130),
    Color::Indexed(99),
];

/// `value column` in z.: the cursor column.
const CURSOR_COL: &str = "(cursor)";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ChartKind {
    /// Chosen from the key columns (see the module doc).
    Auto,
    Distribution,
    /// Bars by the value of every key column, numbers and dates too.
    Bars,
    Points,
    /// The rows (or a column's sum, mean...) per interval of a number or date column (`intervals.rs`).
    Intervals,
}

/// The graph settings (`z.`), used by `.` and `g.` for the rest of the session.
#[derive(Clone, PartialEq, Debug)]
pub struct GraphOpts {
    pub chart: ChartKind,
    /// Bins of a numeric distribution; None: as many as fit the height (at most `BINS`).
    pub bins: Option<usize>,
    /// Bars (or values of a text distribution) shown, the largest first.
    pub bars: usize,
    /// Bars in the order of their labels instead of their values.
    pub by_label: bool,
    /// Series of points (values of the other keys) shown, the most frequent first.
    pub series: usize,
    /// Points drawn per series of a column (a sample beyond).
    pub points: usize,
    /// Points joined by lines (in x order) instead of dots.
    pub lines: bool,
    /// Length of an interval: a DuckDB interval (`1 hour`, `day`) for a date, a number otherwise;
    /// None: a round one that gives as many bars as fit the width.
    pub interval: Option<String>,
    /// What an interval shows: `count` (rows), an aggregator of the cursor column, or `auto`.
    pub value: String,
    /// The column `value` is computed on (the cursor column giving the colors); None: the cursor
    /// column itself.
    pub value_col: Option<String>,
    /// `stacked bars`, `overlaid bars`, `100% bars`, `lines` or `auto` (bars for counts and sums, lines otherwise).
    pub draw: String,
    /// Each interval adds up the ones before it.
    pub cumulative: bool,
}

impl Default for GraphOpts {
    fn default() -> Self {
        GraphOpts { chart: ChartKind::Auto, bins: None, bars: 30, by_label: false, series: 8, points: 4000, lines: false, interval: None, value: "auto".into(), value_col: None, draw: "auto".into(), cumulative: false }
    }
}

impl GraphOpts {
    pub(super) fn fields(&self) -> options::Fields {
        let chart = match self.chart {
            ChartKind::Auto => "auto",
            ChartKind::Distribution => "distribution",
            ChartKind::Bars => "bars",
            ChartKind::Points => "points",
            ChartKind::Intervals => "intervals",
        };
        let f = |n: &str, v: String| (n.to_string(), v);
        vec![
            f("chart", chart.into()),
            f("bins", self.bins.map_or("auto".into(), |b| b.to_string())),
            f("bars shown", self.bars.to_string()),
            f("bars sorted by", if self.by_label { "label" } else { "value" }.into()),
            f("series shown", self.series.to_string()),
            f("points per series", self.points.to_string()),
            f("points drawn as", if self.lines { "lines" } else { "dots" }.into()),
            f("interval", self.interval.clone().unwrap_or("auto".into())),
            f("interval value", self.value.clone()),
            f("value column", self.value_col.clone().unwrap_or(CURSOR_COL.into())),
            f("intervals drawn as", self.draw.clone()),
            f("cumulative", self.cumulative.to_string()),
        ]
    }

    /// The settings from the list; a count that is not a positive number is an error.
    pub(super) fn from_fields(fields: &[(String, String)]) -> Res<GraphOpts> {
        let get = |n: &str| fields.iter().find(|f| f.0 == n).map(|f| f.1.trim()).unwrap_or("");
        let count = |n: &str| -> Res<usize> { get(n).parse().ok().filter(|&v| v > 0).ok_or_else(|| format!("{n}: a number above 0, not {:?}", get(n))) };
        Ok(GraphOpts {
            chart: match get("chart") {
                "distribution" => ChartKind::Distribution,
                "bars" => ChartKind::Bars,
                "points" => ChartKind::Points,
                "intervals" => ChartKind::Intervals,
                _ => ChartKind::Auto,
            },
            bins: if get("bins") == "auto" || get("bins").is_empty() { None } else { Some(count("bins")?) },
            bars: count("bars shown")?,
            by_label: get("bars sorted by") == "label",
            series: count("series shown")?,
            points: count("points per series")?,
            lines: get("points drawn as") == "lines",
            interval: Some(get("interval")).filter(|v| !v.is_empty() && *v != "auto").map(String::from),
            value: Some(get("interval value")).filter(|v| !v.is_empty()).unwrap_or("auto").into(),
            value_col: Some(get("value column")).filter(|v| !v.is_empty() && *v != CURSOR_COL).map(str::to_string),
            draw: Some(get("intervals drawn as")).filter(|v| !v.is_empty()).unwrap_or("auto").into(),
            cumulative: get("cumulative") == "true",
        })
    }
}

fn is_date(c: &Column) -> bool {
    c.kind() == Kind::Date
}

/// A column as a number to plot: dates as seconds since 1970.
fn number(c: &Column) -> String {
    if is_date(c) { format!("epoch({})", c.expr()) } else { format!("CAST({} AS DOUBLE)", c.expr()) }
}

fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 { format!("{v:.0}") } else { format!("{v:.2}") }
}

/// The aggregators bars show for `c`, one series each: those it has that give a number, else sum
/// (count for text).
fn bar_aggs(c: &Column) -> Vec<String> {
    let numeric = ["sum", "mean", "min", "max", "count", "distinct", "median", "stdev"];
    let set: Vec<String> = c.aggs.iter().filter(|a| numeric.contains(&a.as_str())).cloned().collect();
    if !set.is_empty() {
        set
    } else if c.kind().numeric() {
        vec!["sum".into()]
    } else {
        vec!["count".into()]
    }
}

/// The label of a row from the category columns: their values joined by spaces.
fn cat_expr(cats: &[Column]) -> String {
    if cats.is_empty() {
        return "''".to_string();
    }
    format!("concat_ws(' ', {})", cats.iter().map(|c| format!("coalesce(CAST({} AS VARCHAR), 'null')", c.expr())).collect::<Vec<_>>().join(", "))
}

/// `sql` (label first, value second) limited to the `n` largest values, in the order the
/// settings ask for.
fn top(sql: &str, o: &GraphOpts) -> String {
    let top = format!("{sql} ORDER BY 2 DESC NULLS LAST, 1 LIMIT {}", o.bars);
    if o.by_label { format!("SELECT * FROM ({top}) ORDER BY 1") } else { top }
}

impl<B: Backend> App<B> {
    /// `z.`: the graph settings in a list, then the graph of the cursor column.
    /// Enter on a graph: the rows of the cursor's bar or interval (and of the picked series) as a
    /// new sheet; closing it comes back to the graph.
    pub(crate) fn graph_rows(&mut self) -> Res<()> {
        let Some(g) = &self.graph else { return Ok(()) };
        let Some((conds, split)) = &g.drill else { return Err("Enter opens the rows of a bar or an interval: not on points".into()) };
        let (mut cond, mut what) = (conds[g.cur].clone(), g.groups[g.cur].0.clone());
        if let (Some(i), Some(e)) = (g.sel, split) {
            let name = &g.series[i];
            let shown: Vec<String> = g.series.iter().filter(|s| *s != OTHER).map(|s| lit(s)).collect();
            if name != OTHER {
                cond += &format!(" AND {e} = {}", lit(name));
            } else if !shown.is_empty() {
                cond += &format!(" AND {e} NOT IN ({})", shown.join(", "));
            }
            what += &format!(" {name}");
        }
        let s = self.sh();
        let name = format!("{}_{}", s.name, what.replace(' ', "_"));
        let (cols, history, src) = (s.cols.clone(), s.history.clone(), s.table.clone());
        let select = format!("{} WHERE {cond}{}", copy_select(&src.name), src.order());
        let graph = self.graph.take();
        if let Err(e) = self.push_new("filtering", name, select, SheetKind::Data { source: None }, &cols, history) {
            self.graph = graph;
            return Err(e);
        }
        self.graph_under = graph.map(|g| (self.sh().id, g));
        self.msg(format!("{} rows of {what}: q comes back to the graph", self.sh().nrows));
        Ok(())
    }

    /// `s` on a graph: the graph as an SVG image, as drawn at the terminal's size.
    pub(crate) fn save_graph(&mut self) -> Res<()> {
        let path = self.ask("save graph to: ", "graph.svg")?;
        let size = self.term.size().map_err(|e| e.to_string())?;
        let area = Rect::new(0, 0, size.width, size.height.saturating_sub(1));
        let ascii = self.glyphs.hline == crate::app::ASCII.hline;
        let Some(g) = &self.graph else { return Ok(()) };
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(area.width, area.height)).map_err(|e| e.to_string())?;
        term.draw(|f| g.render(f, area, ascii)).map_err(|e| e.to_string())?;
        let svg = crate::svg::svg(term.backend().buffer(), &g.title);
        std::fs::write(&path, svg).map_err(|e| format!("{path}: {e}"))?;
        self.msg(format!("saved {path}"));
        Ok(())
    }

    pub(super) fn plot_form(&mut self) -> Res<()> {
        let mut fields = self.graph_opts.fields();
        let s = self.sh();
        let cols = std::iter::once(CURSOR_COL.to_string()).chain(s.vis().iter().map(|&i| s.cols[i].name.clone())).collect();
        self.form_choices = vec![("value column".into(), cols)];
        let r = self.options_form("graph settings: ", "plot", &mut fields, |_| {}, "");
        self.form_choices.clear();
        r?;
        self.graph_opts = GraphOpts::from_fields(&fields)?;
        self.plot(false)
    }

    /// Whether a column holds codes rather than amounts: at most 20 distinct values (in the first
    /// 100,000 rows: quick on big tables).
    fn few_values(&self, c: &Column, t: &str) -> bool {
        let sql = format!("SELECT count(DISTINCT v) <= 20 FROM (SELECT {} AS v FROM {t} LIMIT 100000)", c.expr());
        self.db.conn.query_row(&sql, [], |r| r.get(0)).unwrap_or(false)
    }

    pub(super) fn plot(&mut self, all: bool) -> Res<()> {
        let s = self.sh();
        let vis: Vec<Column> = s.vis().iter().map(|&i| s.cols[i].clone()).collect();
        let keys: Vec<Column> = vis.iter().filter(|c| c.key).cloned().collect();
        let cur = self.col()?;
        let ys: Vec<Column> = if all {
            vis.iter().filter(|c| !c.key && c.kind().numeric()).cloned().collect()
        } else {
            vec![cur.clone()]
        };
        if ys.is_empty() {
            return Err("no visible numeric column to plot".into());
        }
        let t = s.table.q();
        let x = keys.iter().find(|c| c.kind().numeric() || is_date(c)).cloned();
        let chart = match self.graph_opts.chart {
            // a date: rows over time
            ChartKind::Auto if !all && is_date(&cur) => ChartKind::Intervals,
            ChartKind::Auto if keys.is_empty() || (!all && cur.key) => ChartKind::Distribution,
            // text, codes (a few integers) or a value column: colors over time
            ChartKind::Auto if x.is_some() && !all && (!cur.kind().numeric() || self.graph_opts.value_col.is_some() || (cur.kind() == Kind::Int && self.few_values(&cur, &t))) => ChartKind::Intervals,
            ChartKind::Auto if x.is_some() => ChartKind::Points,
            chart => chart,
        };
        let graph = match chart {
            ChartKind::Distribution => self.distribution(&cur, &t)?,
            ChartKind::Points => {
                let x = x.ok_or("points need a number or date key column (! on it)")?;
                if let Some(c) = ys.iter().find(|c| !c.kind().numeric()) {
                    return Err(format!("{} is not a number: points need a numeric column (or no number key, for bars)", c.name));
                }
                let cats: Vec<Column> = keys.iter().filter(|c| c.name != x.name).cloned().collect();
                self.points(&x, &ys, &cat_expr(&cats), &t)?
            }
            ChartKind::Intervals => {
                // x: the cursor column when it is a date (or a number key), else the first such key
                let x = if is_date(&cur) || (cur.key && cur.kind().numeric()) { cur.clone() } else { x.ok_or("intervals need a date column, or a number or date key column (! on it)")? };
                let others: Vec<Column> = keys.iter().filter(|c| c.name != x.name).cloned().collect();
                // the cursor column is the x, the value (summed, averaged, counted distinct...) or the
                // colors: text, and numbers that are codes (a few integers: HTTP status, event id)
                let as_value = match self.graph_opts.value.as_str() {
                    "count" => false,
                    "auto" => cur.kind().numeric() && !(cur.kind() == Kind::Int && self.few_values(&cur, &t)),
                    _ => true,
                };
                // a value column: the cursor column gives the colors, the value is computed on it
                let vcol = match &self.graph_opts.value_col {
                    Some(n) => Some(vis.iter().find(|c| c.name == *n).cloned().ok_or_else(|| format!("value column {n}: no such column shown (z.)"))?),
                    None => None,
                }
                .filter(|v| v.name != cur.name);
                let (split, value) = if let Some(v) = vcol {
                    (if cur.name == x.name { others } else { vec![cur.clone()] }, Some(v))
                } else if cur.name == x.name {
                    (others, None)
                } else if as_value {
                    (others, Some(cur.clone()))
                } else {
                    (vec![cur.clone()], None)
                };
                self.intervals(&x, &split, value.as_ref(), &t)?
            }
            // every key is a category (with Auto there is no number key)
            ChartKind::Bars | ChartKind::Auto => {
                if keys.is_empty() {
                    return Err("bars need a key column (! on it)".into());
                }
                self.bars(&ys, &keys, &cat_expr(&keys), &t)?
            }
        };
        self.graph = Some(graph);
        if self.status.is_empty() {
            self.msg("q or Esc closes the graph");
        }
        Ok(())
    }

    fn distribution(&mut self, c: &Column, t: &str) -> Res<Graph> {
        let title = format!("{}: distribution", c.name);
        let o = self.graph_opts.clone();
        let (v, e) = (number(c), c.expr());
        // each row: label, count, and the condition of its rows (Enter)
        let rows: Vec<(String, f64, String)> = if c.kind().numeric() || is_date(c) {
            // as many bins as lines to show them; integers on a short range: one bin per value
            let fit = o.bins.unwrap_or_else(|| (self.height as usize).saturating_sub(4).clamp(5, BINS));
            let int = c.kind() == Kind::Int;
            let label = if is_date(c) { "strftime(to_timestamp(lo + i * w), '%Y-%m-%d %H:%M')" } else { "CASE WHEN w = 1 THEN CAST(CAST(lo + i AS BIGINT) AS VARCHAR) ELSE CAST(round(lo + i * w, 2) AS VARCHAR) END" };
            let sql = format!(
                "WITH d AS (SELECT {v} AS v FROM {t} WHERE {e} IS NOT NULL), \
                 r0 AS (SELECT min(v) AS lo, max(v) - min(v) AS span FROM d), \
                 b AS (SELECT lo, CASE WHEN {int} AND span + 1 <= {fit} THEN 1 ELSE span / {fit} END AS w, \
                         CASE WHEN {int} AND span + 1 <= {fit} THEN CAST(span + 1 AS INTEGER) ELSE {fit} END AS nb FROM r0), \
                 h AS (SELECT coalesce(least(CAST(floor((v - lo) / nullif(w, 0)) AS INTEGER), nb - 1), 0) AS bin, count(*) AS n FROM d, b GROUP BY 1) \
                 SELECT {label}, CAST(coalesce(h.n, 0) AS DOUBLE), CAST(b.lo AS DOUBLE), CAST(b.w AS DOUBLE), b.nb, i FROM b CROSS JOIN range({fit}) r(i) LEFT JOIN h ON h.bin = r.i \
                 WHERE b.lo IS NOT NULL AND i < nb ORDER BY i",
            );
            type Bin = (String, f64, f64, f64, i64, i64);
            let bins: Vec<Bin> = self.bg("plotting", move |c| c.prepare(&sql)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.collect())?;
            // the bin of a row, as the query puts it (lo and w written in full)
            let bin = |lo: f64, w: f64, nb: i64| format!("coalesce(least(CAST(floor(({v} - {lo:?}) / nullif({w:?}, 0)) AS INTEGER), {nb} - 1), 0)");
            bins.into_iter().map(|(l, n, lo, w, nb, i)| (l, n, format!("{e} IS NOT NULL AND {} = {i}", bin(lo, w, nb)))).collect()
        } else {
            let sql = top(&format!("SELECT coalesce(CAST({} AS VARCHAR), 'null'), CAST(count(*) AS DOUBLE) FROM {t} GROUP BY 1", c.expr()), &o);
            let vals: Vec<(String, f64)> = self.bg("plotting", move |c| c.prepare(&sql)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())?;
            vals.into_iter()
                .map(|(l, n)| {
                    let cond = format!("coalesce(CAST({e} AS VARCHAR), 'null') = {}", lit(&l));
                    (l, n, cond)
                })
                .collect()
        };
        if rows.is_empty() {
            return Err(format!("{} has no values", c.name));
        }
        let conds = rows.iter().map(|r| r.2.clone()).collect();
        let groups = rows.into_iter().map(|(l, n, _)| (l, vec![n])).collect();
        Ok(Graph { ranges: c.kind().numeric() || is_date(c), drill: Some((conds, None)), ..Graph::new(title, vec!["rows".into()], groups, Body::Rows) })
    }

    fn points(&mut self, x: &Column, ys: &[Column], cat: &str, t: &str) -> Res<Graph> {
        let o = self.graph_opts.clone();
        let mut series: Vec<(String, Vec<(f64, f64)>)> = vec![];
        let mut shown = (0u64, 0u64);
        for y in ys {
            let base = format!("SELECT {} AS x, CAST({} AS DOUBLE) AS y, {cat} AS s FROM {t} WHERE {} IS NOT NULL AND {} IS NOT NULL", number(x), y.expr(), x.expr(), y.expr());
            let sql = format!(
                "WITH d AS ({base}), top AS (SELECT s FROM d GROUP BY s ORDER BY count(*) DESC, s LIMIT {}) \
                 SELECT x, y, s, (SELECT count(*) FROM d) FROM (SELECT * FROM d WHERE s IN (SELECT s FROM top)) \
                 USING SAMPLE reservoir({} ROWS) REPEATABLE (1)",
                o.series, o.points
            );
            let rows: Vec<(f64, f64, String, i64)> = self.bg("plotting", move |c| c.prepare(&sql)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect())?;
            shown = (shown.0 + rows.len() as u64, shown.1.max(rows.first().map_or(0, |r| r.3 as u64)));
            let mut by: Vec<(String, Vec<(f64, f64)>)> = vec![];
            for (px, py, s, _) in rows {
                let name = match (ys.len() > 1, s.is_empty()) {
                    (true, true) => y.name.clone(),
                    (true, false) => format!("{} {s}", y.name),
                    (false, _) => s,
                };
                match by.iter_mut().find(|b| b.0 == name) {
                    Some(b) => b.1.push((px, py)),
                    None => by.push((name, vec![(px, py)])),
                }
            }
            series.extend(by);
        }
        series.truncate(o.series);
        if o.lines {
            // a line goes through its points in x order
            series.iter_mut().for_each(|s| s.1.sort_by(|a, b| a.0.total_cmp(&b.0)));
        }
        let all: Vec<(f64, f64)> = series.iter().flat_map(|s| s.1.iter().copied()).collect();
        if all.is_empty() {
            return Err("nothing to plot: no row has both values".into());
        }
        let bounds = |f: fn(&(f64, f64)) -> f64| {
            let (lo, hi) = all.iter().map(f).fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)));
            if lo == hi { (lo - 1.0, hi + 1.0) } else { (lo, hi) }
        };
        let ((xlo, xhi), (ylo, yhi)) = (bounds(|p| p.0), bounds(|p| p.1));
        let ticks = |lo: f64, hi: f64| [lo, (lo + hi) / 2.0, hi];
        let xlabels: Vec<String> = if is_date(x) {
            let [a, b, c] = ticks(xlo, xhi);
            let sql = format!("SELECT strftime(to_timestamp({a}), '%Y-%m-%d'), strftime(to_timestamp({b}), '%Y-%m-%d'), strftime(to_timestamp({c}), '%Y-%m-%d')");
            let (a, b, c): (String, String, String) = self.db.conn.query_row(&sql, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?;
            vec![a, b, c]
        } else {
            ticks(xlo, xhi).iter().map(|v| fmt_num(*v)).collect()
        };
        let names: Vec<&str> = ys.iter().map(|c| c.name.as_str()).collect();
        let mut title = format!("{} by {}", names.join(", "), x.name);
        if shown.0 < shown.1 {
            title.push_str(&format!("  (a sample of {} points of {})", shown.0, shown.1));
        }
        let (labels, points): (Vec<String>, Vec<Vec<(f64, f64)>>) = series.into_iter().unzip();
        let body = Body::Points {
            x: Scale { name: x.name.clone(), lo: xlo, hi: xhi, labels: xlabels },
            y: Scale { name: names.join(", "), lo: ylo, hi: yhi, labels: ticks(ylo, yhi).iter().map(|v| fmt_num(*v)).collect() },
            points,
            lines: o.lines,
        };
        Ok(Graph { what: "points".into(), additive: false, ..Graph::new(title, labels, vec![], body) })
    }

    fn bars(&mut self, ys: &[Column], cats: &[Column], cat: &str, t: &str) -> Res<Graph> {
        let aggs: Vec<(String, String)> = ys
            .iter()
            .flat_map(|y| {
                bar_aggs(y).into_iter().map(|a| {
                    let e = agg_sql(&a, &y.expr()).unwrap_or_else(|| format!("count({})", y.expr()));
                    (format!("{a} {}", y.name), format!("CAST({e} AS DOUBLE)"))
                })
            })
            .collect();
        let sel: Vec<&str> = aggs.iter().map(|a| a.1.as_str()).collect();
        let sql = top(&format!("SELECT {cat}, {} FROM {t} GROUP BY 1", sel.join(", ")), &self.graph_opts);
        let n = aggs.len();
        let rows: Vec<(String, Vec<f64>)> = self.bg("plotting", move |c| {
            c.prepare(&sql)?.query_map([], |r| Ok((r.get(0)?, (1..=n).map(|i| r.get::<_, Option<f64>>(i).map(|v| v.unwrap_or(0.0))).collect::<Result<_, _>>()?)))?.collect()
        })?;
        let names: Vec<&str> = cats.iter().map(|c| c.name.as_str()).collect();
        let series: Vec<String> = aggs.into_iter().map(|a| a.0).collect();
        let title = format!("{} by {}", series.join(", "), names.join(", "));
        let conds = rows.iter().map(|r| format!("{cat} = {}", lit(&r.0))).collect();
        let additive = series.iter().all(|s| s.starts_with("sum ") || s.starts_with("count "));
        Ok(Graph { what: series.join(", "), additive, drill: Some((conds, None)), ..Graph::new(title, series, rows, Body::Rows) })
    }
}
