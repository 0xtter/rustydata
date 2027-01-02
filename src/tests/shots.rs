//! The README screenshots: scripted sessions on a sample dataset, each screen written as an SVG
//! image of the terminal (its cells, colors and styles). Regenerate them with
//! `cargo test --release readme_screenshots -- --ignored` (written to `docs/screenshots/`).

use super::*;
use crate::svg::svg;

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
        ("categories", "rows put in categories, each in its color (b, gb)", &[], &["b", "suspicious", "Enter", "j", "j", "b", "benign", "Enter", "j", "b", "suspicious", "Enter", "j", "j", "j", "b", "escalated", "Enter", "j", "b", "benign", "Enter", "j", "j"], false),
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
