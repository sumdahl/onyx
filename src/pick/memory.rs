//! What the user left unticked last time (CN-18): a JSON list of rule ids in onyx's
//! state folder. Losing it only means the list starts as it does the first time.

use std::collections::BTreeSet;
use std::io;
use std::path::Path;

use super::Picked;
use crate::rules::RuleId;

/// The remembered ids; none if there's no file or it can't be read.
pub fn load(file: &Path) -> BTreeSet<String> {
    std::fs::read(file)
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok())
        .unwrap_or_default()
}

/// Rules that weren't offered, or were in use, keep what was remembered for them.
pub fn save(file: &Path, picked: &Picked<RuleId>) -> io::Result<()> {
    let before = load(file);
    let mut unticked = before.clone();
    for id in &picked.ticked {
        unticked.remove(&id.to_string());
    }
    unticked.extend(picked.unticked.iter().map(ToString::to_string));
    if unticked == before {
        return Ok(());
    }
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(file, serde_json::to_vec(&unticked)?)
}
