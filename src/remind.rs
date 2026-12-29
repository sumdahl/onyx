//! `onyx remind` (specs/026-remind.md): a notification when the home disk is nearly full,
//! and the systemd user timer that checks daily. It never cleans anything.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::menu::Disk;
use crate::rules::find_tool;
use crate::scan::human_size;

#[cfg(test)]
mod tests;

/// RM-06: the first line of every file onyx writes for systemd.
const MARKER: &str = "# Written by `onyx remind --on`; `onyx remind --off` removes it.\n";

pub const RELOAD: [&str; 3] = ["systemctl", "--user", "daemon-reload"];
pub const ENABLE: [&str; 5] = [
    "systemctl",
    "--user",
    "enable",
    "--now",
    "onyx-remind.timer",
];
pub const DISABLE: [&str; 5] = [
    "systemctl",
    "--user",
    "disable",
    "--now",
    "onyx-remind.timer",
];

/// RM-01: how full the home disk is, and whether that's worth a notification.
#[derive(Debug, Clone, Copy)]
pub struct Check {
    pub used_percent: u8,
    pub free: u64,
    pub at: u8,
}

impl Check {
    pub fn new(home: &Path, at: u8) -> Option<Self> {
        let disk = Disk::holding(home)?;
        // `Disk` rounds up to a whole 0 to 100.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let used_percent = disk.percent() as u8;
        Some(Self {
            used_percent,
            free: disk.free,
            at,
        })
    }

    pub fn is_due(self) -> bool {
        self.used_percent >= self.at
    }

    pub fn text(self) -> String {
        format!(
            "Your home disk is {}% full, with {} free.",
            self.used_percent,
            human_size(self.free)
        )
    }

    /// RM-01: `Err` says why nothing was sent.
    pub fn notify(self, search_path: &[PathBuf]) -> Result<(), String> {
        let program = find_tool("notify-send", search_path).ok_or("notify-send isn't installed")?;
        let output = Command::new(program)
            .args([
                "--app-name=onyx",
                "--icon=drive-harddisk",
                "Disk nearly full",
            ])
            .arg(format!("{} Run onyx to see what it can free.", self.text()))
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("notify-send couldn't start: {error}"))?;
        if output.status.success() {
            return Ok(());
        }
        let why = String::from_utf8_lossy(&output.stderr);
        Err(format!("notify-send failed: {}", why.trim()))
    }
}

/// RM-03: the two files systemd reads.
#[derive(Debug)]
pub struct Units {
    service: PathBuf,
    timer: PathBuf,
}

impl Units {
    pub fn new(config: &Path) -> Self {
        let folder = config.join("systemd/user");
        Self {
            service: folder.join("onyx-remind.service"),
            timer: folder.join("onyx-remind.timer"),
        }
    }

    /// Each file with its text.
    pub fn files(&self, onyx: &str, at: u8) -> [(&Path, String); 2] {
        let onyx = quoted(onyx);
        [
            (
                &self.service,
                format!(
                    "{MARKER}[Unit]\nDescription=Tell me when the disk is nearly full\n\n\
                     [Service]\nType=oneshot\nExecStart={onyx} remind --live --at {at}\n"
                ),
            ),
            (
                &self.timer,
                format!(
                    "{MARKER}[Unit]\nDescription=Check daily whether the disk is nearly full\n\n\
                     [Timer]\nOnCalendar=daily\nPersistent=true\n\n\
                     [Install]\nWantedBy=timers.target\n"
                ),
            ),
        ]
    }

    /// RM-06: something in the way that onyx didn't write.
    pub fn foreign(&self) -> Option<&Path> {
        [&self.service, &self.timer]
            .into_iter()
            .find(|path| fs::symlink_metadata(path).is_ok() && !is_ours(path))
            .map(PathBuf::as_path)
    }

    /// The files onyx wrote that are there.
    pub fn installed(&self) -> Vec<PathBuf> {
        [&self.service, &self.timer]
            .into_iter()
            .filter(|path| is_ours(path))
            .cloned()
            .collect()
    }

    pub fn write(&self, onyx: &str, at: u8) -> io::Result<()> {
        for (path, text) in self.files(onyx, at) {
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder)?;
            }
            fs::write(path, text)?;
        }
        Ok(())
    }
}

/// A regular file, not a symlink, that starts with the marker.
fn is_ours(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
        && fs::read(path).is_ok_and(|text| text.starts_with(MARKER.as_bytes()))
}

/// systemd.syntax(7), systemd.service(5): quoted, with its special characters escaped.
fn quoted(path: &str) -> String {
    let escaped = path
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%")
        .replace('$', "$$");
    format!("\"{escaped}\"")
}

/// Runs a `systemctl` command and gives its exit code; `None` if it couldn't run. What it
/// prints goes to the terminal.
pub fn run(command: &[&str], search_path: &[PathBuf]) -> Option<i32> {
    let program = find_tool(command[0], search_path)?;
    Command::new(program)
        .args(&command[1..])
        .stdin(Stdio::null())
        .status()
        .ok()?
        .code()
}
