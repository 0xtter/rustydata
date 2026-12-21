//! The command dispatcher: views turned into tables when needed, then the family files
//! (cmd_move, cmd_columns, cmd_rows, cmd_sheets) run the command.

use super::*;

impl<B: Backend> App<B> {
    pub fn exec(&mut self, cmd: &str) -> Res<()> {
        if self.sheets.is_empty() {
            return Err("no sheet open".into());
        }
        if !self.sh().table.view || on_view(cmd) {
            return self.exec_on(cmd);
        }
        // Selections, edits, sorts... need a real table: turn the view into one first.
        self.replace_table("materializing the view", format!("SELECT * FROM {}", self.t()))?;
        let (id, mark, table) = (self.sh().id, self.sh().undo.len(), self.sh().table.clone());
        let res = self.exec_on(cmd);
        // One undo step back to the view, not two (the command's own snapshot is of the copy).
        if let Some(s) = self.sheets.iter_mut().find(|s| s.id == id) {
            if matches!(s.undo.get(mark), Some(Undo::Snap { table: t, .. }) if Rc::ptr_eq(t, &table)) {
                s.undo.remove(mark);
            }
        }
        res
    }

    pub(super) fn exec_on(&mut self, cmd: &str) -> Res<()> {
        let handled = self.exec_move(cmd)? || self.exec_columns(cmd)? || self.exec_rows(cmd)? || self.exec_sheets(cmd)?;
        if !handled {
            return Err(format!("unknown command {cmd}"));
        }
        if let Some(s) = self.sheets.last_mut() {
            s.clamp();
        }
        Ok(())
    }
}
