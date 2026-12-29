//! Reports shown inside the menu (specs/019-menu.md MN-06 to MN-08): a full-screen,
//! scrolling page, with the command's question under it.

use std::cell::RefCell;
use std::io;

use crate::analyze::{Key, keys};
use crate::style::{self, Colour, Tone};
use crate::terminal::Screen;

#[cfg(test)]
mod tests;

/// What the command run from the menu has reported so far.
#[derive(Debug, Default)]
pub struct Page {
    text: RefCell<String>,
}

impl Page {
    pub fn add(&self, text: &str) {
        self.text.borrow_mut().push_str(text);
    }

    pub fn clear(&self) {
        self.text.borrow_mut().clear();
    }

    pub fn text(&self) -> String {
        self.text.borrow().clone()
    }

    /// MN-06: shows the page until the user goes back. An empty page isn't shown.
    pub fn read(&self) -> io::Result<()> {
        if self.text.borrow().trim().is_empty() {
            return Ok(());
        }
        self.show("", "Enter back", |typed| match typed {
            Typed::Enter | Typed::Leave => Some(()),
            Typed::Other(_) => None,
        })
    }

    /// MN-07: the page with `question` under it. Only `y` is a yes.
    pub fn ask(&self, question: &str) -> io::Result<bool> {
        self.show(question, "y yes  ·  Enter no", |typed| match typed {
            Typed::Other(b'y' | b'Y') => Some(true),
            Typed::Other(b'n' | b'N') | Typed::Enter | Typed::Leave => Some(false),
            Typed::Other(_) => None,
        })
    }

    /// MN-07: the page before a fingerprint, which is asked for on the normal screen.
    pub fn go_on(&self, question: &str) -> io::Result<bool> {
        let hint = "Enter use the fingerprint sensor  ·  q no";
        self.show(question, hint, |typed| match typed {
            Typed::Enter => Some(true),
            Typed::Leave => Some(false),
            Typed::Other(_) => None,
        })
    }

    fn show<T>(
        &self,
        question: &str,
        hint: &str,
        answer: impl Fn(Typed) -> Option<T>,
    ) -> io::Result<T> {
        let colour = Colour::on(&io::stdout());
        let screen = Screen::enter()?;
        let mut view = View {
            text: self.text(),
            question,
            hint,
            top: 0,
        };
        loop {
            let (width, height) = screen.size();
            screen.draw(&view.lines(width, height, colour))?;
            let bytes = screen.read_bytes()?;
            if let Some(answer) = typed(&bytes).and_then(&answer) {
                return Ok(answer);
            }
            for key in keys(&bytes) {
                view.scroll(key, height);
            }
        }
    }
}

/// A key that may answer. Only one typed alone counts, so pasted text never says yes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Typed {
    Enter,
    /// `q`, Esc or Ctrl-C.
    Leave,
    Other(u8),
}

fn typed(bytes: &[u8]) -> Option<Typed> {
    match bytes {
        [b'\r' | b'\n'] => Some(Typed::Enter),
        [b'q' | 0x1b | 0x03] => Some(Typed::Leave),
        [byte] => Some(Typed::Other(*byte)),
        _ => None,
    }
}

struct View<'a> {
    text: String,
    question: &'a str,
    hint: &'a str,
    top: usize,
}

impl View<'_> {
    /// The gap, the question if there is one, and the hint.
    fn footer_height(&self) -> usize {
        if self.question.is_empty() { 2 } else { 3 }
    }

    fn room(&self, height: usize) -> usize {
        height.saturating_sub(self.footer_height()).max(1)
    }

    fn scroll(&mut self, key: Key, height: usize) {
        let page = self.room(height);
        self.top = match key {
            Key::Up => self.top.saturating_sub(1),
            Key::Down => self.top + 1,
            Key::PageUp => self.top.saturating_sub(page),
            Key::PageDown | Key::Mark => self.top + page,
            Key::First => 0,
            // `lines` stops at the last full page.
            Key::Last => usize::MAX / 2,
            _ => self.top,
        };
    }

    fn lines(&mut self, width: usize, height: usize, colour: Colour) -> Vec<String> {
        let body = style::wrap(self.text.trim_matches('\n'), width);
        let room = self.room(height);
        self.top = self.top.min(body.len().saturating_sub(room));
        let mut lines: Vec<String> = body.iter().skip(self.top).take(room).cloned().collect();
        lines.push(String::new());
        if !self.question.is_empty() {
            lines.push(colour.paint(Tone::Strong, self.question));
        }
        let hint = if body.len() > room {
            let last = self.top + room;
            format!(
                "{}  ·  ↑↓ scroll  ·  {}-{last} of {}",
                self.hint,
                self.top + 1,
                body.len()
            )
        } else {
            self.hint.to_owned()
        };
        lines.push(colour.paint(Tone::Dim, &hint));
        let body_end = lines.len() - self.footer_height();
        lines
            .iter()
            .enumerate()
            .map(|(at, line)| {
                if at < body_end {
                    line.clone()
                } else {
                    style::cut(line, width)
                }
            })
            .collect()
    }
}
