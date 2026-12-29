//! `onyx restore` (specs/025-restore.md): what onyx trashed that can go back. The moving is
//! safe delete's (RS-06).

use std::io;
use std::path::{Path, PathBuf};

use jiff::tz::TimeZone;
use serde_json::{Value, json};

use crate::history;
use crate::pick::{Row, State};
use crate::safe_delete::{self, Context, Execution, NotRestored, PlanRefused, Trashed};
use crate::scan::human_size;
use crate::style::{Colour, Tone};

/// RS-01, RS-02: newest first. No log means nothing.
pub fn find(log: &Path, ctx: &Context) -> io::Result<Vec<Trashed>> {
    let logged = history::read(log)?.map_or_else(Vec::new, |history| history.trashed());
    Ok(safe_delete::trashed(&logged, &ctx.data_home, ctx.euid))
}

/// RS-03: the newest item of each path, or the first path that has none.
pub fn newest_of(
    items: &[Trashed],
    paths: &[PathBuf],
) -> io::Result<Result<Vec<Trashed>, PathBuf>> {
    let mut chosen: Vec<Trashed> = Vec::new();
    for path in paths {
        let path = std::path::absolute(path)?;
        match items.iter().find(|item| item.path == path) {
            None => return Ok(Err(path)),
            Some(item) if chosen.iter().any(|other| other.path == item.path) => {}
            Some(item) => chosen.push(item.clone()),
        }
    }
    Ok(Ok(chosen))
}

fn date(item: &Trashed) -> String {
    let time = item.time.to_zoned(TimeZone::system());
    time.strftime("%Y-%m-%d").to_string()
}

/// RS-02: the checklist's lines, which fit 80 columns.
pub fn rows(
    items: &[Trashed],
    home: &Path,
    ctx: &Context,
) -> Result<Vec<Row<PathBuf>>, PlanRefused> {
    let checked = safe_delete::restore(items, ctx, Execution::DryRun)?;
    Ok(items
        .iter()
        .zip(checked)
        .map(|(item, result)| Row {
            id: item.location(),
            name: short(&item.path, home, 30),
            bytes: item.bytes,
            note: date(item),
            opt_in: false,
            state: match result {
                Ok(()) => State::Unticked,
                Err(why) => State::Blocked(why.to_string()),
            },
        })
        .collect())
}

/// `path` from `~`, keeping its end when it's longer than `width`.
fn short(path: &Path, home: &Path, width: usize) -> String {
    let text = path.strip_prefix(home).map_or_else(
        |_| path.display().to_string(),
        |rest| format!("~/{}", rest.display()),
    );
    let extra = text.chars().count().saturating_sub(width);
    if extra == 0 {
        return text;
    }
    let end: String = text.chars().skip(extra + 1).collect();
    format!("…{end}")
}

/// RS-02, without a terminal.
pub fn list(items: &[Trashed]) -> String {
    items
        .iter()
        .map(|item| {
            format!(
                "{}  {:>10}  {}\n",
                date(item),
                human_size(item.bytes),
                item.path.display()
            )
        })
        .collect()
}

pub fn json(items: &[Trashed]) -> Vec<Value> {
    items
        .iter()
        .map(|item| {
            json!({
                "path": item.path.to_string_lossy(),
                "trashed": item.time.to_string(),
                "bytes": item.bytes,
            })
        })
        .collect()
}

/// RS-05: one line per item: `done`, or why it stays.
pub fn results(
    items: &[Trashed],
    results: &[Result<(), NotRestored>],
    done: &str,
    colour: Colour,
) -> String {
    items
        .iter()
        .zip(results)
        .map(|(item, result)| {
            let (mark, tone, what) = match result {
                Ok(()) => ("✓", Tone::Good, done.to_owned()),
                Err(why) => ("✗", Tone::Bad, format!("stays in the trash: {why}")),
            };
            format!(
                "{} {:>10}  {}  {}\n",
                colour.paint(tone, mark),
                human_size(item.bytes),
                item.path.display(),
                colour.paint(Tone::Dim, &what)
            )
        })
        .collect()
}

pub fn results_json(items: &[Trashed], results: &[Result<(), NotRestored>]) -> Vec<Value> {
    items
        .iter()
        .zip(results)
        .map(|(item, result)| {
            json!({
                "path": item.path.to_string_lossy(),
                "bytes": item.bytes,
                "ok": result.is_ok(),
                "reason": result.err().map(|why| why.to_string()),
            })
        })
        .collect()
}
