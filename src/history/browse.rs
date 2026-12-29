//! History on a full screen (specs/017-history.md HI-08 to HI-10): by day, with short names,
//! and one entry's details on Enter. Read-only.

use std::io;
use std::path::{Path, PathBuf};

use jiff::civil::Date;
use jiff::tz::TimeZone;

use super::{Action, Entry, Outcome, Shown};
use crate::analyze::{Key, keys};
use crate::scan::human_size;
use crate::style::{self, Colour, Tone};
use crate::terminal::{COPIED, NOT_COPIED, Screen, copyable, shell_word};

#[cfg(test)]
mod tests;

/// The title, a gap, a gap and the keys.
const CHROME: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Line {
    Gap,
    Day(Date, u64),
    /// An index in `entries`, and whether its time is the one above it.
    Entry(usize, bool),
}

#[derive(Debug, PartialEq, Eq)]
enum Effect {
    Redraw,
    /// HI-11: the clipboard gets this.
    Copy(String),
    Quit,
}

struct Browser {
    shown: Shown,
    home: PathBuf,
    tz: TimeZone,
    layout: Vec<Line>,
    /// An index in `shown.entries`.
    selected: usize,
    /// The first line of `layout` on screen.
    top: usize,
    rows: usize,
    details: bool,
    /// HI-11: said instead of the keys until the next key.
    message: Option<&'static str>,
}

impl Browser {
    fn new(shown: Shown, home: PathBuf, tz: TimeZone) -> Self {
        let layout = layout(&shown.entries, &tz);
        Self {
            shown,
            home,
            tz,
            layout,
            selected: 0,
            top: 0,
            rows: 1,
            details: false,
            message: None,
        }
    }

    fn press(&mut self, key: Key) -> Effect {
        self.message = None;
        if key == Key::Copy {
            return self.copy();
        }
        if self.details {
            // Any of these goes back to the list.
            if matches!(key, Key::Open | Key::Back | Key::Quit) {
                self.details = false;
            }
            return Effect::Redraw;
        }
        let last = self.shown.entries.len().saturating_sub(1);
        match key {
            Key::Up => self.selected = self.selected.saturating_sub(1),
            Key::Down => self.selected = (self.selected + 1).min(last),
            Key::First => self.selected = 0,
            Key::Last => self.selected = last,
            Key::PageUp => self.selected = self.selected.saturating_sub(self.rows),
            Key::PageDown => self.selected = (self.selected + self.rows).min(last),
            Key::Open => self.details = !self.shown.entries.is_empty(),
            Key::Quit => return Effect::Quit,
            _ => {}
        }
        Effect::Redraw
    }

    /// HI-11: the chosen entry's path, or its command line.
    fn copy(&mut self) -> Effect {
        let Some(entry) = self.shown.entries.get(self.selected) else {
            return Effect::Redraw;
        };
        let text = match &entry.action {
            Action::Item { path, .. } => path.clone(),
            Action::Command { command, .. } => {
                let words: Vec<String> = command.iter().map(|word| shell_word(word)).collect();
                words.join(" ")
            }
        };
        if let Some(text) = copyable(text) {
            self.message = Some(COPIED);
            return Effect::Copy(text);
        }
        self.message = Some(NOT_COPIED);
        Effect::Redraw
    }

    fn lines(&mut self, width: usize, height: usize, colour: Colour) -> Vec<String> {
        let mut lines = vec![self.title(colour), String::new()];
        self.rows = height.saturating_sub(CHROME).max(1);
        let keys = if self.details {
            let entry = &self.shown.entries[self.selected];
            let details = entry.details(&self.tz, width.saturating_sub(4), colour);
            lines.extend(details.into_iter().take(self.rows));
            "  Enter back  ·  c copy"
        } else {
            self.scroll();
            let list = self.layout.iter().skip(self.top).take(self.rows);
            lines.extend(list.map(|line| self.line(*line, width, colour)));
            if self.shown.entries.is_empty() {
                lines.push("  Nothing yet.".to_owned());
            }
            "  ↑↓ move  ·  Enter details  ·  c copy  ·  q back"
        };
        lines.resize(height.saturating_sub(1).max(2), String::new());
        let last = self
            .message
            .map_or(keys.to_owned(), |message| format!("  {message}"));
        lines.push(colour.paint(Tone::Dim, &last));
        lines.iter().map(|line| style::cut(line, width)).collect()
    }

    /// HI-05, HI-06
    fn title(&self, colour: Colour) -> String {
        let shown = &self.shown;
        let count = shown.entries.len();
        let mut notes = vec![format!("{} freed", human_size(shown.freed()))];
        notes.push(if count == 1 {
            "1 entry".to_owned()
        } else {
            format!("{count} entries")
        });
        if shown.left_out > 0 {
            notes.push(format!("{} older not shown", shown.left_out));
        }
        let mut title = format!(
            "  {}  {}",
            colour.paint(Tone::Heading, "History"),
            colour.paint(Tone::Dim, &notes.join("  ·  "))
        );
        if shown.skipped_lines > 0 {
            let text = format!("  {} unreadable", shown.skipped_lines);
            title += &colour.paint(Tone::Warn, &text);
        }
        title
    }

    /// Keeps the selection on screen, with its day above it when it's the day's first.
    fn scroll(&mut self) {
        let at = self
            .layout
            .iter()
            .position(|line| matches!(line, Line::Entry(index, _) if *index == self.selected))
            .unwrap_or(0);
        let first = match at.checked_sub(1).map(|above| self.layout[above]) {
            Some(Line::Day(..)) if self.rows > 1 => at - 1,
            _ => at,
        };
        self.top = self.top.min(first).max((at + 1).saturating_sub(self.rows));
    }

    fn line(&self, line: Line, width: usize, colour: Colour) -> String {
        match line {
            Line::Gap => String::new(),
            Line::Day(day, freed) => {
                let name = day.strftime("%A, %-d %B %Y").to_string();
                let mut text = format!("  {}", colour.paint(Tone::Strong, &name));
                if freed > 0 {
                    let freed = format!("  {} freed", human_size(freed));
                    text += &colour.paint(Tone::Dim, &freed);
                }
                text
            }
            Line::Entry(index, same_time) => self.shown.entries[index].row(
                self,
                index == self.selected,
                same_time,
                width,
                colour,
            ),
        }
    }
}

/// HI-08: a heading for each day, then its entries.
fn layout(entries: &[Entry], tz: &TimeZone) -> Vec<Line> {
    let day = |entry: &Entry| entry.time.to_zoned(tz.clone()).date();
    let mut lines = Vec::new();
    let mut index = 0;
    for group in entries.chunk_by(|a, b| day(a) == day(b)) {
        if index > 0 {
            lines.push(Line::Gap);
        }
        lines.push(Line::Day(day(&group[0]), super::freed(group)));
        for (at, entry) in group.iter().enumerate() {
            let same = at > 0 && group[at - 1].minute(tz) == entry.minute(tz);
            lines.push(Line::Entry(index, same));
            index += 1;
        }
    }
    lines
}

impl Entry {
    fn minute(&self, tz: &TimeZone) -> String {
        let time = self.time.to_zoned(tz.clone());
        time.strftime("%H:%M").to_string()
    }

    fn row(
        &self,
        browser: &Browser,
        chosen: bool,
        same_time: bool,
        width: usize,
        colour: Colour,
    ) -> String {
        let marker = if chosen {
            colour.paint(Tone::Chosen, "❯")
        } else {
            " ".to_owned()
        };
        let time = if same_time {
            " ".repeat(5)
        } else {
            self.minute(&browser.tz)
        };
        let size = match self.bytes {
            0 => " ".repeat(10),
            bytes => format!("{:>10}", human_size(bytes)),
        };
        let (name, note, tone) = match &self.action {
            Action::Item { path, outcome } => {
                let (note, tone) = match outcome {
                    Outcome::Removed => ("deleted", Tone::Dim),
                    Outcome::Trashed => ("to trash", Tone::Dim),
                    Outcome::Restored => ("restored", Tone::Good),
                    Outcome::Failed => ("partly deleted", Tone::Bad),
                };
                (tilde(path, &browser.home), note.to_owned(), tone)
            }
            Action::Command { command, exit } => match exit {
                Some(0) => (title(command), String::new(), Tone::Dim),
                Some(code) => (title(command), format!("failed, exit {code}"), Tone::Bad),
                None => (title(command), "didn't run".to_owned(), Tone::Bad),
            },
        };
        // The marker, the time and the size, with their gaps.
        const BEFORE: usize = 4 + 5 + 2 + 10 + 2;
        let after = if note.is_empty() {
            0
        } else {
            note.chars().count() + 2
        };
        let name = style::shorten(&name, width.saturating_sub(BEFORE + after));
        let name = if chosen {
            colour.paint(Tone::Strong, &name)
        } else {
            name
        };
        format!(
            "  {marker} {}  {}  {name}  {}",
            colour.paint(Tone::Dim, &time),
            colour.paint(Tone::of_size(self.bytes), &size),
            colour.paint(tone, &note)
        )
    }

    /// HI-09: everything the log says, in full.
    fn details(&self, tz: &TimeZone, width: usize, colour: Colour) -> Vec<String> {
        let when = self.time.to_zoned(tz.clone());
        let mut facts = vec![("When", when.strftime("%A, %-d %B %Y, %H:%M:%S").to_string())];
        match &self.action {
            Action::Item { path, outcome } => {
                let what = match outcome {
                    Outcome::Removed => "Deleted permanently",
                    Outcome::Trashed => "Moved to the trash (`onyx restore` puts it back)",
                    Outcome::Restored => "Put back from the trash",
                    Outcome::Failed => "Deleted in part; the rest couldn't be removed",
                };
                facts.push(("What", what.to_owned()));
                facts.push(("Path", path.clone()));
            }
            Action::Command { command, exit } => {
                facts.push(("What", title(command)));
                facts.push(("Command", command.join(" ")));
                facts.push((
                    "Result",
                    match exit {
                        Some(0) => "Done".to_owned(),
                        Some(code) => format!("Failed, exit {code}"),
                        None => "Didn't run".to_owned(),
                    },
                ));
            }
        }
        if self.bytes > 0 {
            facts.push(("Size", human_size(self.bytes)));
        }
        facts
            .into_iter()
            .flat_map(|(label, value)| {
                let mut lines = vec![format!("  {}", colour.paint(Tone::Dim, label))];
                let value = style::wrap(&value, width);
                lines.extend(value.into_iter().map(|line| format!("    {line}")));
                lines.push(String::new());
                lines
            })
            .collect()
    }
}

/// HI-08: what a command does, for those onyx runs itself; any other as it was typed,
/// without `sudo` and the program's folder.
fn title(command: &[String]) -> String {
    let words = match command {
        [sudo, dashes, rest @ ..] if sudo.ends_with("/sudo") && dashes == "--" => rest,
        words => words,
    };
    let Some((program, args)) = words.split_first() else {
        return String::new();
    };
    let name = Path::new(program)
        .file_name()
        .map_or(program.clone(), |name| name.to_string_lossy().into_owned());
    let known = match name.as_str() {
        "paccache" if args.iter().any(|arg| arg == "-ruk0") => "Pacman cache, removed packages",
        "paccache" => "Pacman cache, old versions",
        "journalctl" => "systemd journal",
        "systemd-tmpfiles" => "Coredumps",
        "fstrim" => "TRIM",
        "fc-cache" => "Font cache",
        "resolvectl" => "DNS cache",
        _ => {
            let mut words = vec![name];
            words.extend(args.iter().cloned());
            return words.join(" ");
        }
    };
    known.to_owned()
}

fn tilde(path: &str, home: &Path) -> String {
    Path::new(path)
        .strip_prefix(home)
        .map_or_else(|_| path.to_owned(), |rest| format!("~/{}", rest.display()))
}

/// HI-08: shows `shown` until the user leaves.
pub fn browse(shown: Shown, home: &Path) -> io::Result<()> {
    let colour = Colour::on(&io::stdout());
    let mut browser = Browser::new(shown, home.to_owned(), TimeZone::system());
    let screen = Screen::enter()?;
    loop {
        let (width, height) = screen.size();
        screen.draw(&browser.lines(width, height, colour))?;
        let bytes = screen.read_bytes()?;
        let typed = match bytes.as_slice() {
            // A lone Esc.
            [0x1b] => vec![Key::Quit],
            bytes => keys(bytes),
        };
        for key in typed {
            match browser.press(key) {
                Effect::Redraw => {}
                Effect::Copy(text) => screen.copy(&text)?,
                Effect::Quit => return Ok(()),
            }
        }
    }
}
