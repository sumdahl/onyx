//! `onyx scan` (specs/005-scan.md): what could be freed, measured by a safe-delete dry run.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::processes;
use crate::rules::{self, Category, Findings, Match, Rule, RuleId, SkipReason};
use crate::safe_delete::{
    self, Candidate, Context, Execution, Mode, Outcome, Permissions, Plan, PlanRefused, Privilege,
};
use crate::startup::Startup;
use crate::style::{self, Colour, Tone};

#[cfg(test)]
mod tests;

#[derive(Debug, Serialize)]
pub struct ScanReport {
    pub total: u64,
    /// SC-11: the part of `total` that `clean` leaves out while its programs run.
    pub in_use: u64,
    /// P-12: some directory couldn't be read, so sizes may be higher.
    pub partial: bool,
    pub rules: Vec<RuleReport>,
    pub skipped: Vec<SkipEntry>,
    pub inactive: Vec<RuleId>,
    /// SC-05: the command that frees what `onyx scan` shows. `None` in a command's own
    /// preview, where naming the command being run says nothing.
    #[serde(skip)]
    pub freed_by: Option<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct RuleReport {
    pub id: RuleId,
    pub name: String,
    pub category: Category,
    pub mode: Mode,
    pub bytes: u64,
    pub clean_with: Vec<String>,
    pub items: Vec<Item>,
    /// LF-06: folders the user owns but can't read; their contents weren't measured.
    pub locked: Vec<String>,
    /// SC-11: the running program that keeps `clean` from this rule.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_use_by: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Item {
    pub path: String,
    pub bytes: u64,
    pub outcome: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Something inside was kept: a locked folder or a mount (LF-01, SD-07).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
}

#[derive(Debug, Serialize)]
pub struct SkipEntry {
    pub rule: RuleId,
    pub path: String,
    pub reason: String,
}

/// A dry-run measurement of some rules, with the candidates it measured, so that a live run
/// acts on exactly what was shown (P-14, CN-09).
#[derive(Debug)]
pub struct Survey {
    pub report: ScanReport,
    /// Each match with the outcome its dry run had.
    pub measured: Vec<(Match, Outcome)>,
}

/// Matches the enabled rules and measures them without changing anything (SC-01).
pub fn scan(startup: &Startup) -> Result<ScanReport, PlanRefused> {
    // CN-13: what a plain `onyx clean` would act on.
    let rules: Vec<Rule> = startup
        .rules
        .iter()
        .filter(|rule| !rule.opt_in)
        .cloned()
        .collect();
    let mut report = survey(&rules, startup, None)?.report;
    report.mark_in_use(&rules, &processes::running());
    report.freed_by = Some("onyx clean");
    Ok(report)
}

/// Matches `rules` and measures them with a safe-delete dry run. `mode` overrides every
/// rule's mode (CN-10).
pub fn survey(
    rules: &[Rule],
    startup: &Startup,
    mode: Option<Mode>,
) -> Result<Survey, PlanRefused> {
    let env = &startup.env;
    let findings = rules::find(rules, &env.dirs, &env.search_path);
    measure_findings(rules, findings, startup, mode)
}

/// Measures `findings` for `rules` with a safe-delete dry run (SC-02). `mode` overrides
/// every rule's mode (CN-10).
pub fn measure_findings(
    rules: &[Rule],
    mut findings: Findings,
    startup: &Startup,
    mode: Option<Mode>,
) -> Result<Survey, PlanRefused> {
    let env = &startup.env;
    if let Some(mode) = mode {
        findings
            .matches
            .iter_mut()
            .for_each(|found| found.mode = mode);
    }
    let (outcomes, locked) = measure(&findings.matches, &env.context(&startup.config))?;

    let mut reports: Vec<RuleReport> = rules.iter().map(RuleReport::new).collect();
    if let Some(mode) = mode {
        reports.iter_mut().for_each(|rule| rule.mode = mode);
    }
    for (found, outcome) in findings.matches.iter().zip(&outcomes) {
        if let Some(rule) = reports.iter_mut().find(|rule| rule.id == found.rule) {
            let path = found.candidate.path();
            rule.add(path, *outcome);
            rule.locked.extend(
                locked
                    .iter()
                    .filter(|folder| folder.starts_with(path))
                    .map(|folder| folder.to_string_lossy().into_owned()),
            );
        }
    }
    // SC-03: rules with no matches are left out.
    reports.retain(|rule| !rule.items.is_empty());
    sort_largest_first(&mut reports);

    let unreadable = findings
        .skipped
        .iter()
        .any(|skip| matches!(skip.reason, SkipReason::Unreadable(_)));
    let failed = reports
        .iter()
        .flat_map(|rule| &rule.items)
        .any(|item| item.outcome == "failed");
    let report = ScanReport {
        total: reports.iter().map(|rule| rule.bytes).sum(),
        in_use: 0,
        partial: unreadable || failed,
        rules: reports,
        skipped: findings
            .skipped
            .into_iter()
            .map(|skip| SkipEntry {
                rule: skip.rule,
                path: skip.path.to_string_lossy().into_owned(),
                reason: skip.reason.to_string(),
            })
            .collect(),
        inactive: findings.inactive,
        freed_by: None,
    };
    Ok(Survey {
        report,
        measured: findings.matches.into_iter().zip(outcomes).collect(),
    })
}

/// SC-02: a safe-delete dry run of each mode's candidates. Returns one outcome per match,
/// and the locked folders found (LF-06).
fn measure(matches: &[Match], ctx: &Context) -> Result<(Vec<Outcome>, Vec<PathBuf>), PlanRefused> {
    let mut locked = Vec::new();
    let mut outcomes = vec![None; matches.len()];
    for mode in [Mode::Permanent, Mode::Trash] {
        let (indices, candidates): (Vec<usize>, Vec<Candidate>) = matches
            .iter()
            .enumerate()
            .filter(|(_, found)| found.mode == mode)
            .map(|(i, found)| (i, found.candidate.clone()))
            .unzip();
        let plan = Plan {
            candidates,
            mode,
            execution: Execution::DryRun,
            privilege: Privilege::User,
            permissions: Permissions::Keep,
        };
        let report = safe_delete::execute(&plan, ctx)?;
        locked.extend(report.locked);
        for (i, (_, outcome)) in indices.into_iter().zip(report.results) {
            outcomes[i] = Some(outcome);
        }
    }
    Ok((outcomes.into_iter().flatten().collect(), locked))
}

/// SC-03: categories by total size, then rules within each, largest first.
fn sort_largest_first(rules: &mut [RuleReport]) {
    let mut totals: HashMap<Category, u64> = HashMap::new();
    for rule in rules.iter() {
        *totals.entry(rule.category).or_default() += rule.bytes;
    }
    rules.sort_by_key(|rule| {
        (
            Reverse(totals[&rule.category]),
            rule.category,
            Reverse(rule.bytes),
        )
    });
}

impl RuleReport {
    fn new(rule: &Rule) -> Self {
        Self {
            id: rule.id.clone(),
            name: rule.name.clone(),
            category: rule.category,
            mode: match rule.kind {
                rules::Kind::Regenerable => Mode::Permanent,
                rules::Kind::UserContent => Mode::Trash,
            },
            bytes: 0,
            clean_with: rule.clean_with.clone(),
            items: Vec::new(),
            locked: Vec::new(),
            in_use_by: None,
        }
    }

    fn add(&mut self, path: &Path, outcome: Outcome) {
        let item = Item::new(path, outcome);
        self.bytes += item.bytes;
        self.items.push(item);
    }

    fn count(&self, outcome: &str) -> usize {
        self.items
            .iter()
            .filter(|item| item.outcome == outcome)
            .count()
    }
}

impl Item {
    pub(crate) fn new(path: &Path, outcome: Outcome) -> Self {
        let (bytes, outcome, reason, partial) = match outcome {
            Outcome::WouldRemove { bytes, partial } => (bytes, "would-remove", None, partial),
            Outcome::WouldTrash { bytes } => (bytes, "would-trash", None, false),
            Outcome::Removed { bytes, partial } => (bytes, "removed", None, partial),
            Outcome::Trashed { bytes } => (bytes, "trashed", None, false),
            // SC-02: what safe delete would skip isn't counted.
            Outcome::Skipped(reason) => (0, "skipped", Some(reason.to_string()), false),
            Outcome::Failed { errno, bytes } => (bytes, "failed", Some(errno.to_string()), false),
        };
        Self {
            path: path.to_string_lossy().into_owned(),
            bytes,
            outcome,
            reason,
            partial,
        }
    }
}

const UNITS: [&str; 6] = ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];

/// SC-04: binary units, one decimal from KiB up.
pub fn human_size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    // Display precision only; u64 to f64 loses nothing visible at one decimal.
    #[allow(clippy::cast_precision_loss)]
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    // Compare the rounded value, so 1023.96 KiB shows as 1.0 MiB, not 1024.0 KiB.
    while (value * 10.0).round() / 10.0 >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

fn category_label(category: Category) -> &'static str {
    match category {
        Category::DevTools => "Developer tools",
        Category::Browsers => "Browsers",
        Category::Apps => "Apps",
        Category::SystemUser => "System (your files)",
        Category::Trash => "Trash",
        Category::Installers => "Installers",
    }
}

/// The rule names' column: wide enough for the longest, within reason.
pub(crate) fn name_width<'a>(names: impl Iterator<Item = &'a str>) -> usize {
    names
        .map(|name| name.chars().count())
        .max()
        .unwrap_or(0)
        .clamp(26, 42)
}

/// `name` and `bytes` in columns. Padded before painting, as escape codes have no width.
pub(crate) fn columns(colour: Colour, name: &str, width: usize, bytes: u64) -> String {
    let size = format!("{:>10}", human_size(bytes));
    format!(
        "{name:<width$}  {}",
        colour.paint(Tone::of_size(bytes), &size)
    )
}

impl RuleReport {
    /// LK-05: the short notes after a rule's size.
    fn notes(&self, colour: Colour) -> String {
        let mut notes = Vec::new();
        if let Some(tool) = self.clean_with.first() {
            notes.push(colour.paint(Tone::Dim, &format!("via {tool}")));
        }
        // SC-11
        if let Some(program) = &self.in_use_by {
            notes.push(colour.paint(Tone::Warn, &format!("({program} is running)")));
        }
        // CN-04: say when items go to the trash rather than being deleted.
        if self.mode == Mode::Trash {
            notes.push(colour.paint(Tone::Dim, "(to trash)"));
        }
        // SC-02, LF-06
        for (count, what, tone) in [
            (self.count("skipped"), "skipped", Tone::Dim),
            (self.count("failed"), "failed", Tone::Bad),
            (self.locked.len(), "locked", Tone::Warn),
        ] {
            if count > 0 {
                notes.push(colour.paint(tone, &format!("({count} {what})")));
            }
        }
        notes.iter().map(|note| format!("  {note}")).collect()
    }
}

impl fmt::Display for ScanReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const BAR: usize = 12;
        let colour = Colour::of(f);
        if self.rules.is_empty() {
            writeln!(f, "Nothing to clean.\n")?;
        }
        let width = name_width(self.rules.iter().map(|rule| rule.name.as_str()));
        let largest = self.rules.iter().map(|rule| rule.bytes).max().unwrap_or(0);
        for group in self.rules.chunk_by(|a, b| a.category == b.category) {
            let total: u64 = group.iter().map(|rule| rule.bytes).sum();
            let label = format!("{:<1$}", category_label(group[0].category), width + 2);
            let size = format!("{:>10}", human_size(total));
            writeln!(
                f,
                "{}  {}",
                colour.paint(Tone::Heading, &label),
                colour.paint(Tone::Strong, &size)
            )?;
            for rule in group {
                write!(f, "  {}", columns(colour, &rule.name, width, rule.bytes))?;
                // LK-04
                if colour == Colour::On {
                    // An empty bar on every small rule is only noise.
                    let bar = match style::filled(rule.bytes, largest, BAR) {
                        0 => " ".repeat(BAR),
                        _ => colour.bar(Tone::Good, rule.bytes, largest, BAR),
                    };
                    write!(f, "  {bar}")?;
                }
                writeln!(f, "{}", rule.notes(colour))?;
            }
            writeln!(f)?;
        }
        self.write_commands(f, colour)?;
        self.write_warnings(f, colour)?;
        let now = self.total.saturating_sub(self.in_use);
        let total = colour.paint(Tone::Large, &human_size(now));
        let label = colour.paint(Tone::Strong, "Total:");
        match self.freed_by {
            Some(command) => writeln!(f, "{label} {total} can be freed with `{command}`.")?,
            None => writeln!(f, "{label} {total}.")?,
        }
        self.write_in_use(f, colour)
    }
}

impl ScanReport {
    /// SC-11
    fn mark_in_use(&mut self, rules: &[Rule], running: &HashSet<String>) {
        for report in &mut self.rules {
            report.in_use_by = rules
                .iter()
                .find(|rule| rule.id == report.id)
                .and_then(|rule| rule.in_use_by(running))
                .map(str::to_owned);
            if report.in_use_by.is_some() {
                self.in_use += report.bytes;
            }
        }
    }

    /// SC-11: what closing programs would add.
    fn write_in_use(&self, f: &mut fmt::Formatter<'_>, colour: Colour) -> fmt::Result {
        if self.in_use == 0 {
            return Ok(());
        }
        let programs: BTreeSet<&str> = self
            .rules
            .iter()
            .filter(|rule| rule.bytes > 0)
            .filter_map(|rule| rule.in_use_by.as_deref())
            .collect();
        let programs: Vec<&str> = programs.into_iter().collect();
        let text = format!(
            "{} more after closing {}.",
            human_size(self.in_use),
            programs.join(", ")
        );
        writeln!(f, "{}", colour.paint(Tone::Warn, &text))
    }

    /// SC-05, CN-04, LK-05: every cleanup command in full.
    fn write_commands(&self, f: &mut fmt::Formatter<'_>, colour: Colour) -> fmt::Result {
        let mut commands = self
            .rules
            .iter()
            .filter(|rule| !rule.clean_with.is_empty() && rule.in_use_by.is_none())
            .peekable();
        if commands.peek().is_none() {
            return Ok(());
        }
        writeln!(f, "{}", colour.paint(Tone::Heading, "Runs these commands"))?;
        for rule in commands {
            let command = rule.clean_with.join(" ");
            writeln!(f, "  {}", colour.paint(Tone::Dim, &command))?;
        }
        writeln!(f)
    }

    fn write_warnings(&self, f: &mut fmt::Formatter<'_>, colour: Colour) -> fmt::Result {
        if !self.inactive.is_empty() {
            let text = match self.inactive.len() {
                1 => "1 rule inactive: its tool isn't installed or has no version set.".to_owned(),
                n => format!(
                    "{n} rules inactive: their tools aren't installed or have no version set."
                ),
            };
            writeln!(f, "{}", colour.paint(Tone::Dim, &text))?;
        }
        let locked: usize = self.rules.iter().map(|rule| rule.locked.len()).sum();
        if locked > 0 {
            let text = match locked {
                1 => "1 locked folder: you own it but can't read it, so its contents weren't \
                      measured. `onyx clean` will ask before opening it (u+rwx)."
                    .to_owned(),
                n => format!(
                    "{n} locked folders: you own them but can't read them, so their contents \
                     weren't measured. `onyx clean` will ask before opening them (u+rwx)."
                ),
            };
            writeln!(f, "{}", colour.paint(Tone::Warn, &text))?;
        }
        if self.partial {
            let text = "Partial scan: some folders couldn't be read or measured, so sizes may be \
                        higher. See --json.";
            writeln!(f, "{}", colour.paint(Tone::Warn, text))?;
        }
        Ok(())
    }
}
