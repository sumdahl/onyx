//! `onyx overview` (specs/024-overview.md): what each command could free, side by side.

use std::cmp::Reverse;
use std::error::Error;
use std::fmt;
use std::io;
use std::time::SystemTime;

use serde::Serialize;

use crate::analyze::{Key, keys};
use crate::menu::Entry;
use crate::safe_delete::PlanRefused;
use crate::scan::{self, columns, human_size};
use crate::startup::Startup;
use crate::style::{self, Colour, Tone};
use crate::terminal::Screen;
use crate::{installer, purge, rules};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Kind {
    Caches,
    Builds,
    Installers,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Caches => "Caches",
            Self::Builds => "Project build folders",
            Self::Installers => "Old installers",
        }
    }

    fn command(self) -> &'static str {
        match self {
            Self::Caches => "onyx clean",
            Self::Builds => "onyx purge",
            Self::Installers => "onyx installer",
        }
    }

    /// OV-05
    fn entry(self) -> Entry {
        match self {
            Self::Caches => Entry::Clean,
            Self::Builds => Entry::Purge,
            Self::Installers => Entry::Installers,
        }
    }
}

#[derive(Debug, Serialize)]
struct Line {
    id: Kind,
    bytes: u64,
    /// OV-02: what closing programs would add.
    in_use: u64,
    command: &'static str,
    #[serde(skip)]
    note: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Overview {
    total: u64,
    partial: bool,
    lines: Vec<Line>,
}

/// OV-01, OV-02: measures all three without changing anything.
pub fn overview(startup: &Startup) -> Result<Overview, PlanRefused> {
    let env = &startup.env;
    let caches = scan::scan(startup)?;

    let kinds = purge::rules();
    let roots = purge::roots(startup);
    let found = purge::find(&roots, &env.search_path, SystemTime::now());
    let builds = scan::measure_findings(&kinds, found, startup, None)?.report;

    let mut found = rules::find(&startup.installers, &env.dirs, &env.search_path);
    installer::keep_old_files(&mut found, SystemTime::now());
    let installers = scan::measure_findings(&startup.installers, found, startup, None)?.report;

    let line = |id: Kind, bytes, in_use, note| Line {
        id,
        bytes,
        in_use,
        command: id.command(),
        note,
    };
    let more = (caches.in_use > 0).then(|| format!("+{} in use", human_size(caches.in_use)));
    // OV-03
    let unset = roots.is_empty().then(|| "set purge_paths first".to_owned());
    let trash = (installers.total > 0).then(|| "(to trash)".to_owned());
    let mut lines = vec![
        line(
            Kind::Caches,
            caches.total.saturating_sub(caches.in_use),
            caches.in_use,
            more,
        ),
        line(Kind::Builds, builds.total, 0, unset),
        line(Kind::Installers, installers.total, 0, trash),
    ];
    lines.sort_by_key(|line| Reverse(line.bytes));
    Ok(Overview {
        total: lines.iter().map(|line| line.bytes).sum(),
        partial: caches.partial || builds.partial || installers.partial,
        lines,
    })
}

impl Overview {
    /// OV-04
    pub fn exit_code(&self) -> u8 {
        if self.partial { 3 } else { 0 }
    }

    /// The report names each line's command; the list has a bar instead, as Enter opens
    /// it. Both fit 80 columns.
    fn row(&self, line: &Line, colour: Colour, list: bool) -> String {
        const BAR: usize = 12;
        let largest = self.lines.iter().map(|line| line.bytes).max().unwrap_or(0);
        let mut row = columns(colour, line.id.label(), 22, line.bytes);
        if list {
            let bar = match style::filled(line.bytes, largest, BAR) {
                0 => " ".repeat(BAR),
                _ => colour.bar(Tone::Good, line.bytes, largest, BAR),
            };
            row += &format!("  {bar}");
        } else {
            row += &format!("  {:<14}", line.command);
        }
        if let Some(note) = &line.note {
            row += &format!("  {}", colour.paint(Tone::Dim, note));
        }
        row.trim_end().to_owned()
    }

    fn footer(&self, colour: Colour) -> Vec<String> {
        let total = colour.paint(Tone::Large, &human_size(self.total));
        let mut lines = vec![format!("{} {total}.", colour.paint(Tone::Strong, "Total:"))];
        if self.partial {
            let text = "Partial: some folders couldn't be read, so sizes may be higher.";
            lines.push(colour.paint(Tone::Warn, text));
        }
        lines
    }

    fn screen(&self, selected: usize, width: usize, colour: Colour) -> Vec<String> {
        let mut lines = vec![
            colour.paint(Tone::Heading, "  What onyx can free"),
            String::new(),
        ];
        for (index, line) in self.lines.iter().enumerate() {
            let marker = if index == selected {
                colour.paint(Tone::Chosen, "❯")
            } else {
                " ".to_owned()
            };
            lines.push(format!("  {marker} {}", self.row(line, colour, true)));
        }
        lines.push(String::new());
        lines.extend(self.footer(colour).iter().map(|line| format!("  {line}")));
        lines.push(String::new());
        lines.push(colour.paint(Tone::Dim, "  ↑↓/jk move  ·  Enter open  ·  q back"));
        lines.iter().map(|line| style::cut(line, width)).collect()
    }
}

impl fmt::Display for Overview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let colour = Colour::of(f);
        for line in &self.lines {
            writeln!(f, "{}", self.row(line, colour, false))?;
        }
        writeln!(f)?;
        for line in self.footer(colour) {
            writeln!(f, "{line}")?;
        }
        Ok(())
    }
}

/// OV-05: the menu entry of the line the user picks; `None` to go back.
pub fn pick(startup: &Startup) -> Result<Option<Entry>, Box<dyn Error>> {
    let colour = Colour::on(&io::stdout());
    let screen = Screen::enter()?;
    screen.draw(&[colour.paint(Tone::Dim, "  Measuring…")])?;
    let overview = overview(startup)?;
    let mut selected = 0;
    loop {
        let (width, _) = screen.size();
        screen.draw(&overview.screen(selected, width, colour))?;
        let bytes = screen.read_bytes()?;
        // A lone Esc.
        if bytes == [0x1b] {
            return Ok(None);
        }
        for key in keys(&bytes) {
            match key {
                Key::Up => selected = selected.saturating_sub(1),
                Key::Down => selected = (selected + 1).min(overview.lines.len() - 1),
                Key::Open => return Ok(Some(overview.lines[selected].id.entry())),
                Key::Quit => return Ok(None),
                _ => {}
            }
        }
    }
}
