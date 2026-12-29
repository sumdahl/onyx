//! A full-screen terminal for the `analyze` browser and `status --watch` (AN-15, AN-16,
//! ST-16): raw mode through `rustix` termios and ANSI escapes, written in onyx, with no
//! terminal crate (012 Decisions).

use std::io::{self, Write};
use std::os::fd::AsFd;

use rustix::termios::{self, OptionalActions, SpecialCodeIndex, Termios};

/// CP-01, CP-02: what a screen says after `c`.
pub(crate) const COPIED: &str = "Sent to the clipboard.";
pub(crate) const NOT_COPIED: &str = "Not copied: it has characters that aren't safe to paste.";

/// The terminal in raw mode on the alternate screen. Dropping it puts everything back,
/// whether onyx leaves by `q`, an error or a panic (AN-15).
pub(crate) struct Screen {
    saved: Termios,
}

impl Screen {
    pub(crate) fn enter() -> io::Result<Self> {
        let stdin = io::stdin();
        let saved = termios::tcgetattr(stdin.as_fd())?;
        let mut raw = saved.clone();
        raw.make_raw();
        // A read returns after 200 ms with nothing, so the screen keeps up while idle.
        raw.special_codes[SpecialCodeIndex::VMIN] = 0;
        raw.special_codes[SpecialCodeIndex::VTIME] = 2;
        termios::tcsetattr(stdin.as_fd(), OptionalActions::Now, &raw)?;
        let screen = Self { saved };
        // The alternate screen, and no cursor.
        write_out("\x1b[?1049h\x1b[?25l")?;
        Ok(screen)
    }

    /// Columns and rows, or 80 × 24 if the terminal won't say (a 0 × 0 pty).
    pub(crate) fn size(&self) -> (usize, usize) {
        match termios::tcgetwinsize(io::stdout().as_fd()) {
            Ok(size) if size.ws_col > 0 && size.ws_row > 0 => (
                usize::from(size.ws_col.max(20)),
                usize::from(size.ws_row.max(5)),
            ),
            _ => (80, 24),
        }
    }

    /// What was typed, after at most 200 ms; empty if nothing was.
    pub(crate) fn read_bytes(&self) -> io::Result<Vec<u8>> {
        let mut buf = [0u8; 64];
        match rustix::io::read(io::stdin().as_fd(), &mut buf) {
            Ok(len) => Ok(buf[..len].to_vec()),
            Err(rustix::io::Errno::INTR) => Ok(Vec::new()),
            Err(errno) => Err(errno.into()),
        }
    }

    /// CP-01: hands `text` to the terminal for the clipboard (OSC 52). The terminal never
    /// says whether it took it.
    pub(crate) fn copy(&self, text: &str) -> io::Result<()> {
        write_out(&format!("\x1b]52;c;{}\x07", base64(text.as_bytes())))
    }

    /// Waits for a key and gives its first byte.
    pub(crate) fn wait_byte(&self) -> io::Result<u8> {
        loop {
            if let Some(&first) = self.read_bytes()?.first() {
                return Ok(first);
            }
        }
    }

    /// Draws `lines` from the top, clearing what's left of each line and below.
    pub(crate) fn draw(&self, lines: &[String]) -> io::Result<()> {
        let mut frame = String::from("\x1b[H");
        for (index, line) in lines.iter().enumerate() {
            if index > 0 {
                frame.push_str("\r\n");
            }
            frame.push_str(line);
            frame.push_str("\x1b[K");
        }
        frame.push_str("\x1b[J");
        write_out(&frame)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        // Best effort: there is nowhere left to report a failure to.
        let _ = termios::tcsetattr(io::stdin().as_fd(), OptionalActions::Now, &self.saved);
        let _ = write_out("\x1b[?25h\x1b[?1049l");
    }
}

/// CP-02: `text` if it can be pasted safely and is the real name: no control characters
/// (a pasted newline can run a command), and nothing that was unreadable as text.
pub(crate) fn copyable(text: String) -> Option<String> {
    let bad = |c: char| c.is_control() || c == char::REPLACEMENT_CHARACTER;
    (!text.contains(bad)).then_some(text)
}

/// CP-03: `word` as one word of a shell command, quoted only if it must be.
pub(crate) fn shell_word(word: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        return word.to_owned();
    }
    format!("'{}'", word.replace('\'', r"'\''"))
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let at = |index: usize| u32::from(chunk.get(index).copied().unwrap_or(0));
        let bits = at(0) << 16 | at(1) << 8 | at(2);
        for digit in 0..4 {
            text.push(if digit <= chunk.len() {
                char::from(DIGITS[(bits >> (18 - 6 * digit) & 63) as usize])
            } else {
                '='
            });
        }
    }
    text
}

fn write_out(text: &str) -> io::Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(text.as_bytes())?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp_01_base64_matches_the_rfc_4648_examples() {
        for (text, encoded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("~/é", "fi/DqQ=="),
        ] {
            assert_eq!(base64(text.as_bytes()), encoded);
        }
    }

    #[test]
    fn cp_02_unsafe_or_unreadable_names_are_not_copied() {
        assert_eq!(copyable("/h/a b".into()), Some("/h/a b".into()));
        assert_eq!(copyable("/h/a\nrm -r x".into()), None);
        assert_eq!(copyable("/h/a\u{1b}[0m".into()), None);
        assert_eq!(copyable("/h/a\u{fffd}".into()), None);
    }

    #[test]
    fn cp_03_words_are_quoted_only_when_needed() {
        assert_eq!(shell_word("bad@1.service"), "bad@1.service");
        assert_eq!(shell_word("a b"), "'a b'");
        assert_eq!(shell_word("it's"), r"'it'\''s'");
        assert_eq!(shell_word(r"x\x2dy.mount"), r"'x\x2dy.mount'");
        assert_eq!(shell_word(""), "''");
    }
}
