//! Colour and layout for the terminal (specs/023-look.md). Every report's `Display` is
//! plain; `{:#}` is its coloured form, which `Colour::show` picks for a terminal.

use std::fmt;
use std::io::IsTerminal;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Colour {
    On,
    Off,
}

/// LK-03: what a piece of text is, not which colour it gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Heading,
    Strong,
    Large,
    Good,
    Warn,
    Bad,
    Dim,
    /// The chosen entry of a menu.
    Chosen,
    Normal,
}

impl Tone {
    /// The terminal's own 16 colours, so onyx follows its theme.
    fn code(self) -> &'static str {
        match self {
            Self::Heading => "1;36",
            Self::Strong => "1",
            Self::Large => "1;33",
            Self::Good => "32",
            Self::Warn => "33",
            Self::Bad => "31",
            Self::Dim => "2",
            Self::Chosen => "1;32",
            Self::Normal => "",
        }
    }

    /// LK-03: large sizes stand out and small ones step back.
    pub(crate) fn of_size(bytes: u64) -> Self {
        match bytes {
            0x4000_0000.. => Self::Large,
            0x0640_0000.. => Self::Normal,
            _ => Self::Dim,
        }
    }

    /// LK-04: how full something is, in percent.
    pub(crate) fn of_use(percent: f64) -> Self {
        if percent >= 90.0 {
            Self::Bad
        } else if percent >= 75.0 {
            Self::Warn
        } else {
            Self::Good
        }
    }
}

impl Colour {
    /// no-color.org: any non-empty `NO_COLOR` turns colour off, as does `TERM=dumb`.
    pub(crate) fn from_env(no_color: Option<&str>, term: Option<&str>) -> Self {
        if no_color.is_some_and(|value| !value.is_empty()) || term == Some("dumb") {
            Self::Off
        } else {
            Self::On
        }
    }

    /// LK-01
    pub fn on(stream: &impl IsTerminal) -> Self {
        if !stream.is_terminal() {
            return Self::Off;
        }
        let var = |name| std::env::var(name).ok();
        Self::from_env(var("NO_COLOR").as_deref(), var("TERM").as_deref())
    }

    /// The form a report was asked for: `{:#}` is coloured.
    pub(crate) fn of(f: &fmt::Formatter<'_>) -> Self {
        if f.alternate() { Self::On } else { Self::Off }
    }

    pub fn show(self, report: &impl fmt::Display) -> String {
        match self {
            Self::On => format!("{report:#}"),
            Self::Off => report.to_string(),
        }
    }

    pub fn paint(self, tone: Tone, text: &str) -> String {
        if self == Self::Off || tone == Tone::Normal || text.is_empty() {
            return text.to_owned();
        }
        format!("\x1b[{}m{text}\x1b[0m", tone.code())
    }

    /// LK-04: `width` columns, filled to `part` of `whole`.
    pub(crate) fn bar(self, tone: Tone, part: u64, whole: u64, width: usize) -> String {
        let filled = filled(part, whole, width);
        format!(
            "{}{}",
            self.paint(tone, &"━".repeat(filled)),
            self.paint(Tone::Dim, &"─".repeat(width - filled))
        )
    }
}

/// How much of `width` is `part` of `whole`, to the nearest step.
pub(crate) fn filled(part: u64, whole: u64, width: usize) -> usize {
    if whole == 0 {
        return 0;
    }
    let (part, whole) = (u128::from(part), u128::from(whole));
    usize::try_from((part * width as u128 + whole / 2) / whole).map_or(width, |n| n.min(width))
}

/// Cuts `text` to `width` visible characters, keeping its colours and ending them.
pub(crate) fn cut(text: &str, width: usize) -> String {
    let mut out = String::new();
    let mut seen = 0;
    let mut coloured = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            coloured = true;
            out.push(c);
            for c in chars.by_ref() {
                out.push(c);
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else if seen == width {
            if coloured {
                out.push_str("\x1b[0m");
            }
            break;
        } else {
            seen += 1;
            out.push(c);
        }
    }
    out
}

/// MN-06: `text` in lines of at most `width` visible characters. Colours are kept; any
/// other control code (a tool's own output may have some) is dropped.
pub(crate) fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for line in text.split('\n') {
        let mut out = String::new();
        let mut seen = 0;
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                let mut code = String::from(c);
                for c in chars.by_ref() {
                    code.push(c);
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
                if code.starts_with("\x1b[") && code.ends_with('m') {
                    out.push_str(&code);
                }
                continue;
            }
            let c = if c == '\t' { ' ' } else { c };
            if c.is_control() {
                continue;
            }
            if seen == width {
                lines.push(std::mem::take(&mut out));
                seen = 0;
            }
            out.push(c);
            seen += 1;
        }
        lines.push(out);
    }
    lines
}

/// AN-16: shortens `name` in the middle with `…` to fit `room` characters.
// ponytail: counts chars, not terminal columns; wide (CJK) names may overflow a little.
pub(crate) fn shorten(name: &str, room: usize) -> String {
    let len = name.chars().count();
    if len <= room {
        return name.to_owned();
    }
    if room < 2 {
        return "…".chars().take(room).collect();
    }
    let head = (room - 1) / 2;
    let tail = room - 1 - head;
    let start: String = name.chars().take(head).collect();
    let end: String = name.chars().skip(len - tail).collect();
    format!("{start}…{end}")
}
