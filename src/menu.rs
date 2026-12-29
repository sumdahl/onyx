//! The `onyx` menu (specs/019-menu.md): a full-screen list of commands. It only picks
//! one; the command line's own code runs it (MN-03).

use std::io;
use std::path::Path;

use crate::scan::human_size;
use crate::style::{self, Colour, Tone};
use crate::terminal::Screen;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    Overview,
    Scan,
    Clean,
    Purge,
    Installers,
    Uninstall,
    Analyze,
    Status,
    System,
    Optimize,
    History,
    Restore,
    Quit,
}

impl Entry {
    const ALL: [Self; 13] = [
        Self::Overview,
        Self::Scan,
        Self::Clean,
        Self::Purge,
        Self::Installers,
        Self::Uninstall,
        Self::Analyze,
        Self::Status,
        Self::System,
        Self::Optimize,
        Self::History,
        Self::Restore,
        Self::Quit,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Scan => "Scan",
            Self::Clean => "Clean",
            Self::Purge => "Purge",
            Self::Installers => "Installers",
            Self::Uninstall => "Uninstall",
            Self::Analyze => "Analyze",
            Self::Status => "Status",
            Self::System => "System",
            Self::Optimize => "Optimize",
            Self::History => "History",
            Self::Restore => "Restore",
            Self::Quit => "Quit",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::Overview => "the biggest things onyx can free",
            Self::Scan => "what could be freed (changes nothing)",
            Self::Clean => "caches and other regenerable data",
            Self::Purge => "build folders of your projects",
            Self::Installers => "old installers in Downloads and Desktop",
            Self::Uninstall => "an app and what it left behind",
            Self::Analyze => "what takes the space in your home",
            Self::Status => "the machine's health, live",
            Self::System => "pacman cache, journal, coredumps (sudo)",
            Self::Optimize => "unneeded packages and upkeep (sudo)",
            Self::History => "what onyx has removed",
            Self::Restore => "put back what onyx moved to the trash",
            Self::Quit => "",
        }
    }

    /// MN-03: the command it runs. `uninstall` gets the app's name and `analyze` the
    /// home folder after these.
    pub fn args(self) -> &'static [&'static str] {
        match self {
            Self::Overview => &["overview"],
            Self::Scan => &["scan"],
            Self::Clean => &["clean", "--pick"],
            Self::Purge => &["purge"],
            Self::Installers => &["installer"],
            Self::Uninstall => &["uninstall"],
            Self::Analyze => &["analyze"],
            Self::Status => &["status", "--watch"],
            Self::System => &["system"],
            Self::Optimize => &["optimize"],
            Self::History => &["history"],
            Self::Restore => &["restore"],
            Self::Quit => &[],
        }
    }
}

impl Entry {
    /// MN-04: whether it has a full screen of its own, so there's nothing left to read
    /// when it ends.
    pub fn has_own_screen(self) -> bool {
        matches!(self, Self::Analyze | Self::Status | Self::History)
    }

    /// MN-06: whether its report is shown inside the menu. The others have a screen of
    /// their own, or start programs that ask on the terminal (sudo, package managers).
    pub fn stays_inside(self) -> bool {
        matches!(
            self,
            Self::Scan | Self::Clean | Self::Purge | Self::Installers | Self::Restore
        )
    }
}

/// MN-02
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Key {
    Up,
    Down,
    Run,
    Quit,
}

fn keys(bytes: &[u8]) -> Vec<Key> {
    let mut keys = Vec::new();
    let mut rest = bytes;
    while let Some((&first, tail)) = rest.split_first() {
        rest = tail;
        let key = match first {
            b'k' => Key::Up,
            b'j' => Key::Down,
            b'\r' | b'\n' => Key::Run,
            // Raw mode turns Ctrl-C into a byte.
            b'q' | 0x03 => Key::Quit,
            0x1b if rest.is_empty() => Key::Quit,
            0x1b => {
                let arrow = [
                    (b"[A", Key::Up),
                    (b"OA", Key::Up),
                    (b"[B", Key::Down),
                    (b"OB", Key::Down),
                ]
                .into_iter()
                .find(|(sequence, _)| rest.starts_with(*sequence));
                // An unknown sequence is skipped whole, so its bytes aren't read as keys.
                let len = arrow.map_or_else(
                    || {
                        rest.iter()
                            .position(|b| b.is_ascii_alphabetic() || *b == b'~')
                            .map_or(rest.len(), |at| at + 1)
                    },
                    |(sequence, _)| sequence.len(),
                );
                rest = &rest[len..];
                match arrow {
                    Some((_, key)) => key,
                    None => continue,
                }
            }
            _ => continue,
        };
        keys.push(key);
    }
    keys
}

fn step(selected: usize, key: Key) -> usize {
    match key {
        Key::Up => selected.saturating_sub(1),
        Key::Down => (selected + 1).min(Entry::ALL.len() - 1),
        Key::Run | Key::Quit => selected,
    }
}

const FOOTER: &str = "↑↓/jk move  ·  Enter run  ·  q quit";

/// LK-08: how full the disk holding the home folder is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Disk {
    used: u64,
    pub(crate) free: u64,
}

impl Disk {
    pub(crate) fn holding(home: &Path) -> Option<Self> {
        let stat = rustix::fs::statvfs(home).ok()?;
        // As `df` counts: free is what this user can still write.
        Some(Self {
            used: stat.f_blocks.saturating_sub(stat.f_bfree) * stat.f_frsize,
            free: stat.f_bavail * stat.f_frsize,
        })
    }

    /// How full it is, rounded up as `df` does.
    pub(crate) fn percent(self) -> f64 {
        let total = self.used.saturating_add(self.free).max(1);
        // Display precision only.
        #[allow(clippy::cast_precision_loss)]
        let percent = self.used as f64 * 100.0 / total as f64;
        percent.ceil()
    }

    fn line(self, colour: Colour) -> String {
        let total = self.used.saturating_add(self.free).max(1);
        let percent = self.percent();
        let bar = colour.bar(Tone::of_use(percent), self.used, total, 24);
        let free = colour.paint(Tone::Strong, &human_size(self.free));
        format!("  Home disk  {bar}  {percent:.0}% used, {free} free")
    }
}

impl Entry {
    /// LK-08: whether a gap goes above it.
    fn starts_group(self) -> bool {
        matches!(self, Self::Analyze | Self::System | Self::History)
    }

    fn row(self, chosen: bool, colour: Colour) -> String {
        let label = format!("{:<10}", self.label());
        if chosen {
            format!(
                "  {}  {}",
                colour.paint(Tone::Chosen, &format!("❯ {label}")),
                self.about()
            )
        } else {
            format!("    {label}  {}", colour.paint(Tone::Dim, self.about()))
        }
    }
}

struct View<'a> {
    banner: &'a [&'a str],
    disk: Option<Disk>,
    selected: usize,
    colour: Colour,
}

impl View<'_> {
    /// MN-02, LK-08: everything when there's room; the gaps go first, then the banner,
    /// then the disk.
    fn lines(&self, width: usize, height: usize) -> Vec<String> {
        let banner_fits = self
            .banner
            .iter()
            .all(|line| style::cut(line, width) == *line);
        let mut lines = Vec::new();
        for (banner, gaps, disk) in [
            (true, true, true),
            (true, false, true),
            (false, false, true),
            (false, false, false),
        ] {
            lines = self.compose(banner && banner_fits, gaps, disk);
            if lines.len() <= height {
                break;
            }
        }
        lines.iter().map(|line| style::cut(line, width)).collect()
    }

    fn compose(&self, banner: bool, gaps: bool, disk: bool) -> Vec<String> {
        let mut lines = Vec::new();
        if banner {
            lines.extend(self.banner.iter().map(|line| (*line).to_owned()));
            lines.push(String::new());
        }
        if let Some(disk) = self.disk.filter(|_| disk) {
            lines.push(disk.line(self.colour));
            lines.push(String::new());
        }
        for (index, entry) in Entry::ALL.iter().enumerate() {
            if gaps && entry.starts_group() {
                lines.push(String::new());
            }
            lines.push(entry.row(index == self.selected, self.colour));
        }
        lines.push(String::new());
        lines.push(format!("  {}", self.colour.paint(Tone::Dim, FOOTER)));
        lines
    }
}

/// MN-02, MN-05: shows the menu until an entry is picked, starting at `selected` and
/// leaving it on the choice. `None` to quit. The screen is restored before returning.
pub fn pick(banner: &str, home: Option<&Path>, selected: &mut usize) -> io::Result<Option<Entry>> {
    let colour = Colour::on(&io::stdout());
    let disk = home.and_then(Disk::holding);
    let screen = Screen::enter()?;
    let banner: Vec<&str> = banner.lines().filter(|line| !line.is_empty()).collect();
    loop {
        let (width, height) = screen.size();
        let view = View {
            banner: &banner,
            disk,
            selected: *selected,
            colour,
        };
        screen.draw(&view.lines(width, height))?;
        for key in keys(&screen.read_bytes()?) {
            match key {
                Key::Quit => return Ok(None),
                Key::Run => {
                    let entry = Entry::ALL[*selected];
                    return Ok((entry != Entry::Quit).then_some(entry));
                }
                Key::Up | Key::Down => *selected = step(*selected, key),
            }
        }
    }
}
