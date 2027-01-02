//! End-to-end tests: scripted keystrokes against a headless terminal.

mod basics;
mod derived;
mod editing;
mod files_sql;
mod selection;
mod plugins;
mod shots;
mod ui;

use crate::app::{App, Ev, COMMANDS};
use crate::engine::{self, Db};
use crate::loader::Options;
use ratatui::backend::{Backend, ClearType, TestBackend, WindowSize};
use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::{Position, Size};
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;

struct T {
    app: App<Shared>,
    input: Rc<RefCell<VecDeque<Event>>>,
    dir: PathBuf,
    /// The screen when the scripted input ran out: menus and prompts still open.
    last_screen: Rc<RefCell<Option<Buffer>>>,
}

/// A headless terminal the event source can read too (for `last_screen`).
#[derive(Clone)]
struct Shared(Rc<RefCell<TestBackend>>);

impl Backend for Shared {
    type Error = <TestBackend as Backend>::Error;
    fn draw<'a, I: Iterator<Item = (u16, u16, &'a Cell)>>(&mut self, content: I) -> Result<(), Self::Error> {
        self.0.borrow_mut().draw(content)
    }
    fn hide_cursor(&mut self) -> Result<(), Self::Error> {
        self.0.borrow_mut().hide_cursor()
    }
    fn show_cursor(&mut self) -> Result<(), Self::Error> {
        self.0.borrow_mut().show_cursor()
    }
    fn get_cursor_position(&mut self) -> Result<Position, Self::Error> {
        self.0.borrow_mut().get_cursor_position()
    }
    fn set_cursor_position<P: Into<Position>>(&mut self, p: P) -> Result<(), Self::Error> {
        self.0.borrow_mut().set_cursor_position(p)
    }
    fn clear(&mut self) -> Result<(), Self::Error> {
        self.0.borrow_mut().clear()
    }
    fn clear_region(&mut self, t: ClearType) -> Result<(), Self::Error> {
        self.0.borrow_mut().clear_region(t)
    }
    fn size(&self) -> Result<Size, Self::Error> {
        self.0.borrow().size()
    }
    fn window_size(&mut self) -> Result<WindowSize, Self::Error> {
        self.0.borrow_mut().window_size()
    }
    fn flush(&mut self) -> Result<(), Self::Error> {
        self.0.borrow_mut().flush()
    }
}

fn tmpdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rustydata-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

const CSV: &str = "name,city,amount,price\n\
alice,Paris,10,$1,200.50\n\
bob,Lyon,3,$5.00\n\
carol,Paris,7,$12.25\n\
dave,,7,$3.00\n\
eve,Lyon,1,$0.75\n";

impl T {
    fn new(name: &str) -> T {
        T::sized(name, 100, 20)
    }

    fn sized(name: &str, width: u16, height: u16) -> T {
        let input: Rc<RefCell<VecDeque<Event>>> = Rc::default();
        let backend = Shared(Rc::new(RefCell::new(TestBackend::new(width, height))));
        let last_screen: Rc<RefCell<Option<Buffer>>> = Rc::default();
        let (i, b, last) = (input.clone(), backend.clone(), last_screen.clone());
        let events = Box::new(move |_| match i.borrow_mut().pop_front() {
            Some(e) => Ev::Event(e),
            None => {
                // the first time only: a prompt cancelled by the end of input draws again
                last.borrow_mut().get_or_insert_with(|| b.0.borrow().buffer().clone());
                Ev::End
            }
        });
        let term = Terminal::new(backend).unwrap();
        let app = App::new(Db::open(None).unwrap(), term, events, Options::default());
        T { app, input, dir: tmpdir(name), last_screen }
    }

    /// The screen as drawn.
    fn buffer(&self) -> Buffer {
        self.app.term.backend().0.borrow().buffer().clone()
    }

    fn file(&self, name: &str, content: &str) -> String {
        let p = self.dir.join(name);
        std::fs::write(&p, content).unwrap();
        p.to_string_lossy().into_owned()
    }

    fn with_csv(name: &str) -> T {
        let mut t = T::new(name);
        // Quotes so that "$1,200.50" stays one field.
        let csv = CSV.replace("$1,200.50", "\"$1,200.50\"");
        let p = t.file("people.csv", &csv);
        t.app.open(&p).unwrap();
        t
    }

    /// Feeds tokens: `Enter`, `Esc`, `^X`, `Up`... are keys, anything else is typed.
    fn keys(&mut self, tokens: &[&str]) {
        for tok in tokens {
            let named = match *tok {
                "Enter" => Some(KeyCode::Enter),
                "Esc" => Some(KeyCode::Esc),
                "Up" => Some(KeyCode::Up),
                "Down" => Some(KeyCode::Down),
                "Left" => Some(KeyCode::Left),
                "Right" => Some(KeyCode::Right),
                "Bksp" => Some(KeyCode::Backspace),
                "F10" => Some(KeyCode::F(10)),
                "Tab" => Some(KeyCode::Tab),
                "Home" => Some(KeyCode::Home),
                "PgUp" => Some(KeyCode::PageUp),
                "PgDn" => Some(KeyCode::PageDown),
                "End" => Some(KeyCode::End),
                "S-Tab" => Some(KeyCode::BackTab),
                _ => None,
            };
            let shifted = match *tok {
                "S-Left" => Some(KeyCode::Left),
                "S-Right" => Some(KeyCode::Right),
                "S-Space" => Some(KeyCode::Char(' ')),
                _ => None,
            };
            let mut q = self.input.borrow_mut();
            if let Some(code) = named {
                q.push_back(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
            } else if let Some(code) = shifted {
                q.push_back(Event::Key(KeyEvent::new(code, KeyModifiers::SHIFT)));
            } else if let Some(c) = tok.strip_prefix("M-") {
                q.push_back(Event::Key(KeyEvent::new(KeyCode::Char(c.chars().next().unwrap()), KeyModifiers::ALT)));
            } else if tok.len() == 2 && tok.starts_with('^') {
                let c = tok.chars().nth(1).unwrap().to_ascii_lowercase();
                q.push_back(Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)));
            } else {
                for c in tok.chars() {
                    q.push_back(Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)));
                }
            }
        }
        *self.last_screen.borrow_mut() = None;
        self.app.run();
        self.app.draw();
    }

    /// A mouse event at (x, y), then the app runs.
    fn mouse(&mut self, kind: ratatui::crossterm::event::MouseEventKind, x: u16, y: u16) {
        let m = ratatui::crossterm::event::MouseEvent { kind, column: x, row: y, modifiers: KeyModifiers::NONE };
        self.input.borrow_mut().push_back(Event::Mouse(m));
        self.app.run();
        self.app.draw();
    }

    fn sheet(&self) -> &crate::app::Sheet {
        self.app.sheets.last().unwrap()
    }

    /// Display values of a column of the top sheet, in row order.
    fn col(&self, name: &str) -> Vec<Option<String>> {
        let s = self.sheet();
        let c = s.cols.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("no column {name}"));
        let sql = format!("SELECT {} FROM {}{}", c.display(), s.table.q(), s.table.order());
        let mut st = self.app.db.conn.prepare(&sql).unwrap();
        st.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
    }

    fn strs(&self, name: &str) -> Vec<String> {
        self.col(name).into_iter().map(|v| v.unwrap_or_else(|| "NULL".into())).collect()
    }

    fn names(&self) -> Vec<String> {
        let s = self.sheet();
        s.vis().iter().map(|&i| s.cols[i].name.clone()).collect()
    }

    fn screen(&self) -> String {
        let buf = self.buffer();
        (0..buf.area.height).map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect::<String>() + "\n").collect()
    }

    /// Moves the cursor to the column named `name`.
    fn goto(&mut self, name: &str) {
        let s = self.app.sheets.last_mut().unwrap();
        s.cur_col = s.vis().iter().position(|&i| s.cols[i].name == name).unwrap();
    }

}

impl Drop for T {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn v(xs: &[&str]) -> Vec<String> {
    xs.iter().map(|s| s.to_string()).collect()
}

