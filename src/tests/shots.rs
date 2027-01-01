//! The README screenshots: scripted sessions on a sample dataset, each screen written as an SVG
//! image of the terminal (its cells, colors and styles). Regenerate them with
//! `cargo test --release readme_screenshots -- --ignored` (written to `docs/screenshots/`).

use super::*;
use ratatui::style::{Color, Modifier};

/// Cell size and margins of the image, in pixels.
const CW: f64 = 8.4;
const LH: f64 = 18.0;
const PAD: f64 = 14.0;
const BAR: f64 = 26.0;
const BG: &str = "#1e2127";
const FG: &str = "#c8ccd4";

fn hex(c: Color, default: &str) -> String {
    match c {
        Color::Reset => default,
        Color::Black => "#181a1f",
        Color::Red => "#e06c75",
        Color::Green => "#98c379",
        Color::Yellow => "#e5c07b",
        Color::Blue => "#61afef",
        Color::Magenta => "#c678dd",
        Color::Cyan => "#56b6c2",
        Color::Gray => "#abb2bf",
        Color::DarkGray => "#5c6370",
        Color::LightRed => "#ff8b94",
        Color::LightGreen => "#b5e890",
        Color::LightYellow => "#f0d58a",
        Color::LightBlue => "#8cc8ff",
        Color::LightMagenta => "#de9bf0",
        Color::LightCyan => "#7fd8e0",
        Color::White => "#ffffff",
        Color::Rgb(r, g, b) => return format!("#{r:02x}{g:02x}{b:02x}"),
        Color::Indexed(208) => "#ff8700",
        Color::Indexed(205) => "#ff5faf",
        Color::Indexed(130) => "#af5f00",
        Color::Indexed(99) => "#875fff",
        Color::Indexed(_) => default,
    }
    .to_string()
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// A block character as the part of the cell it fills (x, y, width, height in cells), drawn as a
/// rectangle so that bars have no gaps between lines.
fn block(sym: &str) -> Option<(f64, f64, f64, f64)> {
    let left = "▏▎▍▌▋▊▉█";
    let low = "▁▂▃▄▅▆▇█";
    if let Some(i) = left.chars().position(|c| c.to_string() == sym) {
        return Some((0.0, 0.0, (i + 1) as f64 / 8.0, 1.0));
    }
    low.chars().position(|c| c.to_string() == sym).map(|i| {
        let h = (i + 1) as f64 / 8.0;
        (0.0, 1.0 - h, 1.0, h)
    })
}

/// The screen as an SVG image: a window, then per row the backgrounds, blocks and runs of text.
fn svg(buf: &Buffer, title: &str) -> String {
    let (w, h) = (buf.area.width, buf.area.height);
    let (iw, ih) = (w as f64 * CW + 2.0 * PAD, h as f64 * LH + 2.0 * PAD + BAR);
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{iw:.0}\" height=\"{ih:.0}\" viewBox=\"0 0 {iw:.0} {ih:.0}\" \
         font-family=\"'DejaVu Sans Mono', Menlo, Consolas, monospace\" font-size=\"14\">\n\
         <rect width=\"100%\" height=\"100%\" rx=\"8\" fill=\"{BG}\"/>\n\
         <circle cx=\"18\" cy=\"14\" r=\"5\" fill=\"#e06c75\"/><circle cx=\"34\" cy=\"14\" r=\"5\" fill=\"#e5c07b\"/><circle cx=\"50\" cy=\"14\" r=\"5\" fill=\"#98c379\"/>\n\
         <text x=\"{:.0}\" y=\"18\" fill=\"#5c6370\" text-anchor=\"middle\" font-size=\"12\">{}</text>\n",
        iw / 2.0,
        escape(title)
    );
    let (x0, y0) = (PAD, PAD + BAR);
    for y in 0..h {
        let top = y0 + y as f64 * LH;
        let cells: Vec<(String, String, String, bool, bool)> = (0..w)
            .map(|x| {
                let c = &buf[(x, y)];
                let (mut fg, mut bg) = (hex(c.fg, FG), hex(c.bg, BG));
                if c.modifier.contains(Modifier::REVERSED) {
                    std::mem::swap(&mut fg, &mut bg);
                }
                (c.symbol().to_string(), fg, bg, c.modifier.contains(Modifier::BOLD), c.modifier.contains(Modifier::UNDERLINED))
            })
            .collect();
        // backgrounds, in runs of one color
        let mut x = 0;
        while x < cells.len() {
            let end = (x..cells.len()).find(|&e| cells[e].2 != cells[x].2).unwrap_or(cells.len());
            if cells[x].2 != BG {
                out += &format!("<rect x=\"{:.1}\" y=\"{top:.1}\" width=\"{:.1}\" height=\"{:.1}\" fill=\"{}\"/>\n", x0 + x as f64 * CW, (end - x) as f64 * CW + 0.6, LH + 0.6, cells[x].2);
            }
            x = end;
        }
        // text in runs of one style; block characters as rectangles
        let mut x = 0;
        while x < cells.len() {
            if let Some((bx, by, bw, bh)) = block(&cells[x].0) {
                out += &format!("<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" fill=\"{}\"/>\n", x0 + (x as f64 + bx) * CW, top + by * LH, bw * CW + 0.6, bh * LH + 0.6, cells[x].1);
                x += 1;
                continue;
            }
            let style = |c: &(String, String, String, bool, bool)| (c.1.clone(), c.3, c.4);
            let end = (x..cells.len()).find(|&e| style(&cells[e]) != style(&cells[x]) || block(&cells[e].0).is_some()).unwrap_or(cells.len());
            let text: String = cells[x..end].iter().map(|c| c.0.as_str()).collect();
            if !text.trim().is_empty() {
                let (fg, bold, under) = style(&cells[x]);
                out += &format!(
                    "<text x=\"{:.1}\" y=\"{:.1}\" fill=\"{fg}\" textLength=\"{:.1}\" lengthAdjust=\"spacingAndGlyphs\" xml:space=\"preserve\"{}{}>{}</text>\n",
                    x0 + x as f64 * CW,
                    top + LH * 0.75,
                    (end - x) as f64 * CW,
                    if bold { " font-weight=\"bold\"" } else { "" },
                    if under { " text-decoration=\"underline\"" } else { "" },
                    escape(&text)
                );
            }
            x = end;
        }
    }
    out + "</svg>\n"
}

/// Orders over six months: date, region, product, status, quantity, amount (the same every run).
fn orders() -> String {
    let mut seed: u64 = 7;
    let mut next = |n: u64| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) % n
    };
    let regions = ["North", "South", "East", "West"];
    let products = [("laptop", 1200), ("phone", 700), ("tablet", 450), ("monitor", 300), ("keyboard", 80)];
    let statuses = ["shipped", "shipped", "shipped", "shipped", "pending", "pending", "returned", "cancelled"];
    let customers = ["Ada", "Grace", "Linus", "Ken", "Barbara", "Dennis", "Margaret", "Guido", "Bjarne", "Frances"];
    let mut csv = String::from("id,date,customer,region,product,status,quantity,amount\n");
    for id in 1..=900 {
        // more orders as the months go
        let day = ((next(1000) as f64 / 1000.0).sqrt() * 181.0) as i64;
        let (product, price) = products[next(5) as usize];
        let quantity = 1 + next(4);
        let amount = (price as u64 * quantity) as f64 * (0.9 + next(20) as f64 / 100.0);
        csv += &format!(
            "{id},{} {:02}:{:02}:00,{},{},{product},{},{quantity},{amount:.2}\n",
            chrono_day(day),
            8 + next(12),
            next(60),
            customers[next(10) as usize],
            regions[next(4) as usize],
            statuses[next(8) as usize]
        );
    }
    csv
}

/// 2026-01-01 plus `d` days, as YYYY-MM-DD.
fn chrono_day(d: i64) -> String {
    let months = [31, 28, 31, 30, 31, 30, 31];
    let (mut m, mut d) = (0, d);
    while d >= months[m] {
        d -= months[m];
        m += 1;
    }
    format!("2026-{:02}-{:02}", m + 1, d + 1)
}

/// A session on the orders, 110 x 30.
fn session() -> T {
    let mut t = T::sized("shots", 110, 30);
    let p = t.file("orders.csv", &orders());
    t.app.open(&p).unwrap();
    t
}

#[test]
#[ignore]
fn readme_screenshots() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/screenshots");
    std::fs::create_dir_all(&dir).unwrap();
    // the sample data, to try the app on (ignored by git)
    std::fs::write(dir.join("../../orders.csv"), orders()).unwrap();
    let save = |name: &str, title: &str, buf: &Buffer| std::fs::write(dir.join(format!("{name}.svg")), svg(buf, title)).unwrap();
    // each scene: a fresh session, keys, and whether the screen is the one left open (a menu, a
    // prompt) when the keys ran out
    type Scene = (&'static str, &'static str, &'static [&'static str], &'static [&'static str], bool);
    let scenes: &[Scene] = &[
        ("sheet", "rustydata orders.csv", &["amount"], &["]", "j", "j"], false),
        ("menu", "the menu (F10)", &[], &["F10", "Right", "Right", "Down", "Down"], true),
        ("palette", "the command palette (Space)", &[], &[" ", "freq"], true),
        ("frequency", "frequency of a column (F)", &["status"], &["F"], false),
        ("over-time", "rows over time, one color per status (! on date, . on status)", &["date", "!", "status"], &[".", "l", "l", "l", "l", "l", "l", "l", "l"], false),
        ("lines", "amount per week, one line per region (z.)", &["region", "!", "date", "!", "amount"], &["z.", "chart", "Enter", "intervals", "Enter", "intervals drawn", "Enter", "lines", "Enter", "interval", "Enter", "^u", "7 days", "Enter", "plot", "Enter", "End", "h", "h", "h"], false),
        ("picked", "overlaid bars, one series picked (Tab), zoomed to weeks (+)", &["date", "!", "product"], &["z.", "intervals drawn", "Enter", "overlaid", "Enter", "plot", "Enter", "+", "Tab", "Tab", "End", "h", "h", "h", "h"], false),
        ("settings","graph settings (z.)", &["date", "!", "status"], &["z."], true),
        ("bars", "sum and mean of amount per product (! on product, + mean, .)", &["product", "!", "amount"], &["+", "sum", "Enter", "+", "mean", "Enter", ".", "j", "j"], false),
        ("distribution", "distribution of a column (.)", &["amount"], &[".", "j", "j", "j"], false),
        ("columns", "the columns and their statistics (C)", &[], &["C"], false),
        ("sql", "any SQL on the sheets (X)", &[], &["X", "SELECT region, product, count(*) AS orders, round(sum(amount), 2) AS total FROM orders GROUP BY ALL ORDER BY total DESC", "Enter"], false),
    ];
    for (name, title, setup, keys, open) in scenes {
        let mut t = session();
        // setup: a column name moves the cursor to it, a key runs
        for s in setup.iter() {
            if t.names().iter().any(|n| n == s) {
                t.goto(s);
            } else {
                t.keys(&[s]);
            }
        }
        t.keys(keys);
        let buf = if *open { t.last_screen.borrow().clone().unwrap() } else { t.buffer() };
        save(name, title, &buf);
    }
}
