//! The checklist of `onyx clean --pick` (specs/006-clean.md CN-14 to CN-18): which rules to
//! clean. It only picks; the usual preview and question follow (P-14).

use std::collections::HashMap;
use std::error::Error;
use std::io;

use crate::analyze::{Key, keys};
use crate::rules::{Rule, RuleId};
use crate::scan::{RuleReport, columns, human_size, name_width};
use crate::style::{self, Colour, Tone};
use crate::terminal::Screen;

pub mod memory;
#[cfg(test)]
mod tests;

/// What the user chose.
#[derive(Debug)]
pub struct Picked {
    pub ticked: Vec<RuleId>,
    /// CN-18: left unticked by choice, so without the opt-in rules and those in use.
    pub unticked: Vec<RuleId>,
}

/// CN-15
#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Ticked,
    Unticked,
    /// This program is running, so the rule can't be ticked (P-08).
    InUse(String),
}

/// One rule in the list.
#[derive(Debug, Clone)]
pub struct Row {
    id: RuleId,
    name: String,
    bytes: u64,
    opt_in: bool,
    state: State,
}

impl Row {
    /// `ticked` is how the rule starts, if no program is using it.
    pub fn new(rule: &Rule, report: &RuleReport, in_use_by: Option<&str>, ticked: bool) -> Self {
        Self {
            id: rule.id.clone(),
            name: rule.name.clone(),
            bytes: report.bytes,
            opt_in: rule.opt_in,
            state: match in_use_by {
                Some(program) => State::InUse(program.to_owned()),
                None if ticked => State::Ticked,
                None => State::Unticked,
            },
        }
    }

    fn line(&self, chosen: bool, width: usize, largest: u64, colour: Colour) -> String {
        const BAR: usize = 12;
        let marker = if chosen {
            colour.paint(Tone::Chosen, "❯")
        } else {
            " ".to_owned()
        };
        let tick = match self.state {
            State::Ticked => colour.paint(Tone::Good, "[x]"),
            State::Unticked => "[ ]".to_owned(),
            State::InUse(_) => colour.paint(Tone::Dim, " – "),
        };
        let bar = match style::filled(self.bytes, largest, BAR) {
            0 => " ".repeat(BAR),
            _ => colour.bar(Tone::Good, self.bytes, largest, BAR),
        };
        let note = match &self.state {
            State::InUse(program) => colour.paint(Tone::Warn, &format!("close {program} first")),
            _ if self.opt_in => colour.paint(Tone::Warn, "may hold things you can't get back"),
            _ => String::new(),
        };
        let columns = columns(colour, &self.name, width, self.bytes);
        format!("  {marker} {tick} {columns}  {bar}  {note}")
    }
}

/// What the terminal side must do after a key.
#[derive(Debug, PartialEq, Eq)]
enum Effect {
    Redraw,
    /// Look again at sizes and running programs.
    Reload,
    Done,
    Cancel,
}

#[derive(Debug)]
struct Picker {
    rows: Vec<Row>,
    selected: usize,
    /// The first row on screen.
    top: usize,
    /// How many rows fit, for the page keys.
    page: usize,
}

impl Picker {
    fn new(rows: Vec<Row>) -> Self {
        let mut picker = Self {
            rows,
            selected: 0,
            top: 0,
            page: 1,
        };
        picker.sort();
        picker
    }

    fn sort(&mut self) {
        self.rows.sort_by_key(|row| std::cmp::Reverse(row.bytes));
    }

    /// CN-16: fresh rows, keeping what the user ticked and unticked.
    fn reload(&mut self, rows: Vec<Row>) {
        let before: HashMap<RuleId, State> =
            self.rows.drain(..).map(|row| (row.id, row.state)).collect();
        self.rows = rows;
        for row in &mut self.rows {
            if let (
                State::Ticked | State::Unticked,
                Some(old @ (State::Ticked | State::Unticked)),
            ) = (&row.state, before.get(&row.id))
            {
                row.state = old.clone();
            }
        }
        self.sort();
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
    }

    fn ticked(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(|row| row.state == State::Ticked)
    }

    fn picked(&self) -> Picked {
        Picked {
            ticked: self.ticked().map(|row| row.id.clone()).collect(),
            unticked: self
                .rows
                .iter()
                .filter(|row| row.state == State::Unticked && !row.opt_in)
                .map(|row| row.id.clone())
                .collect(),
        }
    }

    fn press(&mut self, key: Key) -> Effect {
        let last = self.rows.len().saturating_sub(1);
        match key {
            Key::Up => self.selected = self.selected.saturating_sub(1),
            Key::Down => self.selected = (self.selected + 1).min(last),
            Key::First => self.selected = 0,
            Key::Last => self.selected = last,
            Key::PageUp => self.selected = self.selected.saturating_sub(self.page),
            Key::PageDown => self.selected = (self.selected + self.page).min(last),
            Key::Mark => {
                if let Some(row) = self.rows.get_mut(self.selected) {
                    row.state = match row.state {
                        State::Ticked => State::Unticked,
                        State::Unticked => State::Ticked,
                        State::InUse(_) => return Effect::Redraw,
                    };
                }
            }
            Key::All => self.toggle_all(),
            Key::Refresh => return Effect::Reload,
            // With nothing ticked there is nothing to preview.
            Key::Open if self.ticked().next().is_some() => return Effect::Done,
            Key::Quit => return Effect::Cancel,
            Key::Open | Key::Back | Key::Sort | Key::Help | Key::Trash => {}
        }
        Effect::Redraw
    }

    /// CN-15: ticks every rule but the opt-in ones, or unticks everything if they all are.
    fn toggle_all(&mut self) {
        let all = self
            .rows
            .iter()
            .all(|row| row.opt_in || row.state != State::Unticked);
        for row in &mut self.rows {
            match row.state {
                State::Ticked if all => row.state = State::Unticked,
                State::Unticked if !all && !row.opt_in => row.state = State::Ticked,
                _ => {}
            }
        }
    }

    fn lines(&mut self, width: usize, height: usize, colour: Colour) -> Vec<String> {
        // The title, the two lines at the bottom, and a gap by each.
        self.page = height.saturating_sub(5).max(1);
        self.top = self
            .top
            .min(self.selected)
            .max((self.selected + 1).saturating_sub(self.page));
        let name = name_width(self.rows.iter().map(|row| row.name.as_str()));
        let largest = self.rows.iter().map(|row| row.bytes).max().unwrap_or(0);
        let mut lines = vec![
            colour.paint(Tone::Heading, "  Choose what to clean"),
            String::new(),
        ];
        lines.extend(
            self.rows
                .iter()
                .enumerate()
                .skip(self.top)
                .take(self.page)
                .map(|(index, row)| row.line(index == self.selected, name, largest, colour)),
        );
        let bytes = self.ticked().map(|row| row.bytes).sum();
        let count = self.ticked().count();
        lines.push(String::new());
        lines.push(format!(
            "  {count} selected  ·  {}",
            colour.paint(Tone::Strong, &human_size(bytes))
        ));
        lines.push(colour.paint(
            Tone::Dim,
            "  Space tick  ·  a all  ·  r check again  ·  Enter preview  ·  q back",
        ));
        lines.iter().map(|line| style::cut(line, width)).collect()
    }
}

/// CN-14 to CN-17: shows the list until it's confirmed. `load` measures the rules. `None`
/// when the user leaves; nothing ticked when there's nothing to pick from.
pub fn pick(
    mut load: impl FnMut() -> Result<Vec<Row>, Box<dyn Error>>,
) -> Result<Option<Picked>, Box<dyn Error>> {
    let colour = Colour::on(&io::stdout());
    let screen = Screen::enter()?;
    let measuring = [colour.paint(Tone::Dim, "  Measuring…")];
    screen.draw(&measuring)?;
    let mut picker = Picker::new(load()?);
    loop {
        if picker.rows.is_empty() {
            return Ok(Some(picker.picked()));
        }
        let (width, height) = screen.size();
        screen.draw(&picker.lines(width, height, colour))?;
        let bytes = screen.read_bytes()?;
        let typed = match bytes.as_slice() {
            // A lone Esc.
            [0x1b] => vec![Key::Quit],
            bytes => keys(bytes),
        };
        for key in typed {
            match picker.press(key) {
                Effect::Redraw => {}
                Effect::Reload => {
                    screen.draw(&measuring)?;
                    picker.reload(load()?);
                }
                Effect::Cancel => return Ok(None),
                Effect::Done => {
                    return Ok(Some(picker.picked()));
                }
            }
        }
    }
}
