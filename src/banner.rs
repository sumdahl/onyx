//! The onyx banner (specs/016-banner.md): an ASCII-art greeting on a terminal only.

use std::io::IsTerminal;

use crate::style::Colour;

#[cfg(test)]
mod tests;

/// BN-01
const ART: &str = r"  ___  _ __  _   ___  __
 / _ \| '_ \| | | \ \/ /
| (_) | | | | |_| |>  <
 \___/|_| |_|\__, /_/\_\
             |___/";

const TAGLINE: &str = "  a careful disk cleaner for Linux";

/// BN-04
fn banner(colour: Colour) -> String {
    match colour {
        Colour::On => format!("\x1b[32m{ART}\n\x1b[0m\x1b[2m{TAGLINE}\x1b[0m\n\n"),
        Colour::Off => format!("{ART}\n{TAGLINE}\n\n"),
    }
}

/// BN-02, BN-03: the banner when stdout is a terminal, else nothing.
pub fn for_terminal() -> Option<String> {
    if !std::io::stdout().is_terminal() {
        return None;
    }
    Some(banner(Colour::on(&std::io::stdout())))
}
