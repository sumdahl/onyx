#![forbid(unsafe_code)]

use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::SystemTime;

use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use onyx::analyze;
use onyx::clean::{self, Busy};
use onyx::completions::{self, Shell};
use onyx::config::{Confirm, Decision, Requested};
use onyx::fingerprint::{self, Verified};
use onyx::install;
use onyx::installer;
use onyx::optimize;
use onyx::overview;
use onyx::page::Page;
use onyx::pick;
use onyx::processes;
use onyx::purge;
use onyx::remind::{self, Units};
use onyx::restore;
use onyx::rules::{Rule, RuleId};
use onyx::safe_delete::{
    self, Candidate, CommandLog, Confirmed, Execution, Mode, Permissions, Plan, Privilege,
};
use onyx::scan::{self, Survey};
use onyx::startup::{self, Startup};
use onyx::style::{Colour, Tone};
use onyx::system;
use onyx::uninstall::package::{self, PackagePreview};
use onyx::uninstall::{self, AppName};

#[derive(Parser)]
// PK-07: the crate is `onyx-cli`; the command is `onyx`. The about is written here,
// not taken from the crates.io description.
#[command(name = "onyx", version, about = "Reclaim disk space on Linux, safely")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    /// Show what would happen without changing anything.
    #[arg(long, global = true, conflicts_with = "live")]
    dry_run: bool,
    /// Act, even when the config or ONYX_DRY_RUN asks for a dry run.
    #[arg(long, global = true)]
    live: bool,
    /// Don't ask for confirmation.
    #[arg(long, global = true)]
    yes: bool,
    /// Machine-readable output.
    #[arg(long, global = true)]
    json: bool,
    /// MN-06: set by the menu, never by a flag: where reports go instead of stdout.
    #[arg(skip)]
    page: Option<Page>,
}

#[derive(Clone, Subcommand)]
enum Command {
    /// Show how much space onyx could free, without changing anything (the default).
    Scan,
    /// Compare what `clean`, `purge` and `installer` could free, largest first. Changes
    /// nothing.
    Overview,
    /// Free the space `scan` shows: preview first, then ask, then clean.
    Clean(CleanArgs),
    /// Remove build folders (target, node_modules, .venv…) of projects under purge_paths:
    /// preview first, then ask.
    Purge(PurgeArgs),
    /// Move old installers (.deb, .rpm, .AppImage, .iso…) in Downloads and Desktop to the
    /// trash: preview first, then ask.
    Installer(InstallerArgs),
    /// Remove an app and what it left in your home (settings, data, cache, menu
    /// entries), its package through its own manager: preview first, then ask.
    Uninstall(UninstallArgs),
    /// Show what takes the space in a folder, largest first: a browser on a terminal, a
    /// listing otherwise. Changes nothing.
    Analyze(AnalyzeArgs),
    /// Show the machine's health: CPU, memory, disks, sensors and a score. Changes nothing.
    Status(StatusArgs),
    /// Free system space (pacman cache, journal, coredumps) through each tool's own
    /// command, run with sudo: preview first, then ask.
    System(SystemArgs),
    /// Remove packages nothing needs (orphans, autoremove) through each package manager,
    /// run with sudo: preview first, then ask.
    Optimize(OptimizeArgs),
    /// Show what onyx has removed and run, newest first. Changes nothing.
    History(HistoryArgs),
    /// Put back what onyx moved to the trash: choose from a list, or name the paths.
    /// Preview first, then ask.
    Restore(RestoreArgs),
    /// Send a notification if the disk is nearly full. It never cleans anything.
    Remind(RemindArgs),
    /// Print a shell completion script: bash, zsh or fish.
    Completions(CompletionsArgs),
    /// Replace onyx with the newest release the maintainer signed: preview first, then
    /// ask. Only a copy in your home; a package manager updates its own.
    Update,
    /// Take onyx off this machine (binary, config, cache, state): preview first, then
    /// ask. The operation log stays unless --with-log.
    Remove(RemoveArgs),
}

#[derive(Clone, Args)]
struct RemindArgs {
    /// Have systemd check daily: preview first, then ask.
    #[arg(long, conflicts_with = "off")]
    on: bool,
    /// Stop the daily check: preview first, then ask.
    #[arg(long)]
    off: bool,
    /// How full the disk must be, in percent.
    #[arg(long, value_name = "PERCENT", default_value_t = 90, value_parser = clap::value_parser!(u8).range(1..=100))]
    at: u8,
}

#[derive(Clone, Args)]
struct RestoreArgs {
    /// The paths things were trashed from. Without any, choose from a list.
    #[arg(value_name = "PATH")]
    paths: Vec<PathBuf>,
}

#[derive(Clone, Args)]
struct RemoveArgs {
    /// Remove the operation log too.
    #[arg(long)]
    with_log: bool,
    /// Delete permanently instead of moving to the trash.
    #[arg(long)]
    permanent: bool,
}

#[derive(Clone, Args)]
struct CompletionsArgs {
    shell: Shell,
}

/// CO-03: a fixed list of ids, which clap checks and completions offer.
fn ids<const N: usize>(ids: [&'static str; N]) -> clap::builder::PossibleValuesParser {
    clap::builder::PossibleValuesParser::new(ids)
}

#[derive(Clone, Args)]
struct PurgeArgs {
    /// Only these kinds of project.
    #[arg(long, num_args = 1.., value_name = "KIND", value_parser = ids(purge::ProjectKind::ALL.map(purge::ProjectKind::id)))]
    only: Vec<String>,
    /// Leave these kinds out.
    #[arg(long, num_args = 1.., value_name = "KIND", value_parser = ids(purge::ProjectKind::ALL.map(purge::ProjectKind::id)))]
    skip: Vec<String>,
    /// Move to the trash instead of deleting.
    #[arg(long)]
    trash: bool,
}

#[derive(Clone, Args)]
struct InstallerArgs {
    /// Only these rules (ids as in `onyx installer --json`).
    #[arg(long, num_args = 1.., value_name = "ID")]
    only: Vec<String>,
    /// Leave these rules out.
    #[arg(long, num_args = 1.., value_name = "ID")]
    skip: Vec<String>,
    /// Delete permanently instead of moving to the trash.
    #[arg(long)]
    permanent: bool,
}

#[derive(Clone, Args)]
struct UninstallArgs {
    /// The app's folder name, exactly as in ~/.config (case matters).
    app: String,
    /// Delete permanently instead of moving to the trash.
    #[arg(long)]
    permanent: bool,
}

#[derive(Clone, Args)]
struct AnalyzeArgs {
    /// The folder to measure (default: the current directory).
    path: Option<PathBuf>,
    /// How many levels to list.
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
    depth: u32,
    /// List every entry, not just the 20 largest per level.
    #[arg(long)]
    all: bool,
    /// Print the listing even on a terminal, instead of opening the browser.
    #[arg(long)]
    list: bool,
}

#[derive(Clone, Args)]
struct StatusArgs {
    /// Keep the report on screen, refreshed, until q.
    #[arg(long)]
    watch: bool,
    /// Seconds between refreshes with --watch.
    #[arg(
        long,
        requires = "watch",
        default_value_t = 2,
        value_parser = clap::value_parser!(u64).range(1..=60)
    )]
    interval: u64,
}

#[derive(Clone, Args)]
struct SystemArgs {
    /// Run only these tasks.
    #[arg(long, num_args = 1.., value_name = "ID", value_parser = ids(system::TaskId::ALL.map(system::TaskId::id)))]
    only: Vec<String>,
    /// Leave these tasks out.
    #[arg(long, num_args = 1.., value_name = "ID", value_parser = ids(system::TaskId::ALL.map(system::TaskId::id)))]
    skip: Vec<String>,
}

#[derive(Clone, Args)]
struct OptimizeArgs {
    /// Run only these tasks.
    #[arg(long, num_args = 1.., value_name = "ID", value_parser = ids(optimize::TaskId::ALL.map(optimize::TaskId::id)))]
    only: Vec<String>,
    /// Leave these tasks out.
    #[arg(long, num_args = 1.., value_name = "ID", value_parser = ids(optimize::TaskId::ALL.map(optimize::TaskId::id)))]
    skip: Vec<String>,
}

#[derive(Clone, Args)]
struct HistoryArgs {
    /// Show at most this many entries (default: 50 in the listing, all on the screen).
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    limit: Option<u32>,
    /// Show every entry.
    #[arg(long, conflicts_with = "limit")]
    all: bool,
    /// Only entries from this day on (YYYY-MM-DD, local time).
    #[arg(long, value_name = "DATE", value_parser = since_date)]
    since: Option<jiff::Timestamp>,
    /// Print the listing even on a terminal, instead of opening the screen.
    #[arg(long)]
    list: bool,
}

/// HI-04: local midnight at the start of `date`.
fn since_date(date: &str) -> Result<jiff::Timestamp, String> {
    let day: jiff::civil::Date = date
        .parse()
        .map_err(|_| format!("{date:?} isn't a date like 2026-10-30"))?;
    day.to_zoned(jiff::tz::TimeZone::system())
        .map(|midnight| midnight.timestamp())
        .map_err(|error| error.to_string())
}

#[derive(Clone, Args)]
struct CleanArgs {
    /// Clean only these rules (ids as in `onyx scan --json`).
    #[arg(long, num_args = 1.., value_name = "ID")]
    only: Vec<String>,
    /// Leave these rules out.
    #[arg(long, num_args = 1.., value_name = "ID")]
    skip: Vec<String>,
    /// Choose what to clean from a list first.
    #[arg(long)]
    pick: bool,
    /// Delete permanently, whatever each rule's default.
    #[arg(long, conflicts_with = "trash")]
    permanent: bool,
    /// Move to the trash, whatever each rule's default.
    #[arg(long)]
    trash: bool,
    /// Allow opening locked folders you own (u+rwx) so they can be removed.
    #[arg(long)]
    fix_permissions: bool,
}

impl CleanArgs {
    fn mode(&self) -> Option<Mode> {
        match (self.permanent, self.trash) {
            (true, _) => Some(Mode::Permanent),
            (_, true) => Some(Mode::Trash),
            _ => None,
        }
    }
}

impl Cli {
    fn requested(&self) -> Requested {
        match (self.dry_run, self.live) {
            (true, _) => Requested::DryRun,
            (_, true) => Requested::Live,
            _ => Requested::Default,
        }
    }
}

const PREVIEW: &str = "Preview. Nothing has changed yet:";
const CLEAN_ALL: &str = "Clean all of the above?";

/// MN-06: a report, on stdout or on the menu's page.
fn say(cli: &Cli, text: &str) {
    match &cli.page {
        Some(page) => page.add(text),
        None => print!("{text}"),
    }
}

/// `say`, for what goes to stderr outside the menu.
fn warn(cli: &Cli, text: &str) {
    match &cli.page {
        Some(page) => page.add(text),
        None => eprint!("{text}"),
    }
}

/// LK-01
fn colour() -> Colour {
    Colour::on(&std::io::stdout())
}

fn main() -> ExitCode {
    // BN-02: the banner tops the main help on a terminal.
    let mut command = Cli::command();
    if let Some(banner) = onyx::banner::for_terminal() {
        // clap puts its own blank line after it.
        command = command.before_help(banner.trim_end().to_owned());
    }
    // P-13: clap exits 2 on bad usage, and 0 for --help and --version.
    let cli = match Cli::from_arg_matches(&command.get_matches()) {
        Ok(cli) => cli,
        Err(error) => error.exit(),
    };
    match run(&cli) {
        Ok(code) => code,
        Err(error) => {
            // CL-03, CL-09
            eprintln!("onyx: {error}");
            if cli.json {
                println!("{}", serde_json::json!({ "error": error.to_string() }));
            }
            ExitCode::from(1)
        }
    }
}

fn run(cli: &Cli) -> Result<ExitCode, Box<dyn std::error::Error>> {
    // CO-01: before startup, so even a broken config completes.
    if let Some(Command::Completions(args)) = &cli.command {
        print!("{}", completions::script(args.shell, Cli::command()));
        return Ok(ExitCode::SUCCESS);
    }
    // MN-01: a bare `onyx` with a terminal on both ends is the menu.
    let terminal = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    if cli.command.is_none() && !cli.json && terminal {
        return run_menu(cli);
    }
    // BN-02, BN-03: a bare `onyx` only, never above a named command or JSON.
    if cli.command.is_none() && !cli.json {
        if let Some(banner) = onyx::banner::for_terminal() {
            print!("{banner}");
        }
    }
    let startup = startup::start(
        cli.requested(),
        |name| std::env::var_os(name),
        rustix::process::geteuid(),
    )?;
    // SC-09
    match &cli.command {
        None | Some(Command::Scan) => run_scan(cli, &startup),
        // OV-01
        Some(Command::Overview) => {
            let overview = overview::overview(&startup)?;
            if cli.json {
                println!("{}", serde_json::to_string(&overview)?);
            } else {
                print!("{}", colour().show(&overview));
            }
            Ok(ExitCode::from(overview.exit_code()))
        }
        Some(Command::Clean(args)) => run_clean(cli, args, &startup),
        Some(Command::Purge(args)) => run_purge(cli, args, &startup),
        Some(Command::Installer(args)) => run_installer(cli, args, &startup),
        Some(Command::Uninstall(args)) => run_uninstall(cli, args, &startup),
        Some(Command::System(args)) => run_system(cli, args, &startup),
        Some(Command::Optimize(args)) => run_optimize(cli, args, &startup),
        // HI-01: read-only, so a dry run is the same run.
        Some(Command::History(args)) => run_history(cli, args, &startup),
        Some(Command::Restore(args)) => run_restore(cli, args, &startup),
        Some(Command::Remind(args)) if args.on => remind_on(cli, args.at, &startup),
        Some(Command::Remind(args)) if args.off => remind_off(cli, &startup),
        Some(Command::Remind(args)) => run_remind(cli, args.at, &startup),
        Some(Command::Update) => run_update(cli, &startup),
        Some(Command::Remove(args)) => run_remove(cli, args, &startup),
        // Handled before startup (CO-01).
        Some(Command::Completions(_)) => Ok(ExitCode::SUCCESS),
        // AN-09: read-only, so a dry run is the same run.
        Some(Command::Analyze(args)) => run_analyze(cli, args, &startup),
        // ST-01, ST-08: read-only, and always 0.
        Some(Command::Status(args)) if args.watch => run_watch(cli, args),
        Some(Command::Status(_)) => {
            let status = onyx::status::status();
            if cli.json {
                println!("{}", serde_json::to_string(&status)?);
            } else {
                print!("{}", colour().show(&status));
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn run_clean(
    cli: &Cli,
    args: &CleanArgs,
    startup: &Startup,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    // CN-15: the list offers the opt-in rules too.
    let every: Vec<String> = startup.rules.iter().map(|r| r.id.to_string()).collect();
    let only = if args.pick && args.only.is_empty() {
        &every
    } else {
        &args.only
    };
    let mut rules = match clean::select(&startup.rules, only, &args.skip) {
        Ok(rules) => rules,
        Err(unknown) => {
            // CN-02: a typo must not clean more than meant.
            eprintln!("onyx: no enabled rule has the id `{unknown}`; nothing changed");
            return Ok(ExitCode::from(2));
        }
    };
    let mut choice = None;
    if args.pick {
        // CN-14
        if cli.json || !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
            eprintln!("onyx: --pick needs a terminal, and no --json; nothing changed");
            return Ok(ExitCode::from(2));
        }
        let Some(picked) = pick::pick("Choose what to clean", || pick_rows(&rules, args, startup))?
        else {
            if cli.page.is_none() {
                println!("Nothing changed.");
            }
            return Ok(ExitCode::SUCCESS);
        };
        rules.retain(|rule| picked.ticked.contains(&rule.id));
        // CN-18: `--only` is a choice for this run alone.
        choice = args.only.is_empty().then_some(picked);
    }
    // CN-17: looked up again, as a program may have started since the list was drawn.
    let (rules, busy) = clean::leave_out_busy(rules, &processes::running());
    let preview = scan::survey(&rules, startup, args.mode())?;
    print_preview(cli, &preview, &busy)?;
    // CN-07
    if stop_for_dry_run(cli, startup) || preview.report.rules.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    // CN-05
    if !go_ahead(cli, startup, CLEAN_ALL)? {
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(choice) = choice {
        // Best effort: forgetting it must not stop the cleaning.
        if let Err(error) = pick::memory::save(&unticked_file(startup), &choice) {
            warn(
                cli,
                &format!("onyx: can't remember what was ticked: {error}\n"),
            );
        }
    }
    act_on(cli, startup, &preview, &rules, args.fix_permissions)
}

/// CN-18
fn unticked_file(startup: &Startup) -> PathBuf {
    startup.env.dirs.state.join("onyx/unticked.json")
}

/// CN-15: every rule with something to clean, measured now.
fn pick_rows(
    rules: &[Rule],
    args: &CleanArgs,
    startup: &Startup,
) -> Result<Vec<pick::Row<RuleId>>, Box<dyn std::error::Error>> {
    let running = processes::running();
    let unticked = pick::memory::load(&unticked_file(startup));
    let survey = scan::survey(rules, startup, args.mode())?;
    let mut rows: Vec<_> = survey
        .report
        .rules
        .iter()
        .filter(|report| report.bytes > 0 || !report.locked.is_empty())
        .filter_map(|report| {
            let rule = rules.iter().find(|rule| rule.id == report.id)?;
            let id = rule.id.to_string();
            let ticked = args.only.contains(&id) || (!rule.opt_in && !unticked.contains(&id));
            Some(pick::Row::new(
                rule,
                report,
                rule.in_use_by(&running),
                ticked,
            ))
        })
        .collect();
    pick::largest_first(&mut rows);
    Ok(rows)
}

/// PG-01..PG-08: finds build folders under `purge_paths`, then goes on as `clean` does.
fn run_purge(
    cli: &Cli,
    args: &PurgeArgs,
    startup: &Startup,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let all = purge::rules();
    let kinds = match clean::select(&all, &args.only, &args.skip) {
        Ok(kinds) => kinds,
        Err(unknown) => {
            // PG-08
            eprintln!("onyx: there is no project kind `{unknown}`; nothing changed");
            return Ok(ExitCode::from(2));
        }
    };
    let roots = purge::roots(startup);
    // PG-01
    if roots.is_empty() {
        warn(
            cli,
            &format!(
                "onyx: no purge_paths set. Add the folders holding your projects to {}, \
                 e.g. purge_paths = [\"~/projects\"]\n",
                startup.env.dirs.config.join("onyx/config.toml").display()
            ),
        );
    }
    let mut findings = purge::find(&roots, &startup.env.search_path, SystemTime::now());
    let picked = |rule: &RuleId| kinds.iter().any(|kind| kind.id == *rule);
    findings.matches.retain(|found| picked(&found.rule));
    // Walk errors belong to no kind, so they stay.
    let is_kind = |rule: &RuleId| all.iter().any(|kind| kind.id == *rule);
    findings
        .skipped
        .retain(|skip| picked(&skip.rule) || !is_kind(&skip.rule));
    let preview =
        scan::measure_findings(&kinds, findings, startup, args.trash.then_some(Mode::Trash))?;
    print_preview(cli, &preview, &[])?;
    if !cli.json {
        print_left_out(
            cli,
            &preview,
            ("build folder", "build folders"),
            &[
                ("recently-changed", "changed in the last 7 days"),
                ("git-tracked", "may hold Git-tracked files"),
            ],
        );
    }
    ask_and_act(cli, startup, &preview, &kinds, false)
}

/// IN-01..IN-05: old installers in Downloads and Desktop, then on as `clean` does.
fn run_installer(
    cli: &Cli,
    args: &InstallerArgs,
    startup: &Startup,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let rules = match clean::select(&startup.installers, &args.only, &args.skip) {
        Ok(rules) => rules,
        Err(unknown) => {
            eprintln!("onyx: no installer rule has the id `{unknown}`; nothing changed");
            return Ok(ExitCode::from(2));
        }
    };
    let env = &startup.env;
    let mut findings = onyx::rules::find(&rules, &env.dirs, &env.search_path);
    installer::keep_old_files(&mut findings, SystemTime::now());
    // IN-04
    let mode = args.permanent.then_some(Mode::Permanent);
    let preview = scan::measure_findings(&rules, findings, startup, mode)?;
    print_preview(cli, &preview, &[])?;
    if !cli.json {
        print_left_out(
            cli,
            &preview,
            ("installer", "installers"),
            &[("recently-changed", "changed in the last 14 days")],
        );
    }
    ask_and_act(cli, startup, &preview, &rules, false)
}

/// UN-01 to UN-07: an app's leftovers in the home, then on as `clean` does.
fn run_uninstall(
    cli: &Cli,
    args: &UninstallArgs,
    startup: &Startup,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let app = match args.app.parse::<AppName>() {
        Ok(app) => app,
        Err(why) => {
            eprintln!("onyx: {why}; nothing changed");
            return Ok(ExitCode::from(2));
        }
    };
    let search_path = &startup.env.search_path;
    let (rules, busy) = clean::leave_out_busy(uninstall::rules(&app)?, &processes::running());
    // UN-14: a running app keeps its package too.
    let package = busy
        .is_empty()
        .then(|| package::find(&app, search_path))
        .flatten();
    let sudo = onyx::rules::find_tool("sudo", search_path);
    let package_preview = package
        .as_ref()
        .map(|package| package::preview(package, sudo.as_deref(), search_path));
    // UN-05
    let mode = args.permanent.then_some(Mode::Permanent);
    let preview = scan::survey(&rules, startup, mode)?;
    print_uninstall_preview(cli, &app, &preview, &busy, package_preview.as_ref())?;

    // UN-10: a dry run never reaches sudo.
    let removal = package
        .as_ref()
        .and_then(|package| package.command(sudo.as_deref()));
    if stop_for_dry_run(cli, startup) || (removal.is_none() && preview.report.rules.is_empty()) {
        return Ok(ExitCode::SUCCESS);
    }
    // UN-11: one question for both.
    if !go_ahead(cli, startup, "Remove all of the above?")? {
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(removal) = &removal {
        // SY-11: fail closed before the command.
        let mut log = CommandLog::open(&startup.env.context(&startup.config))?;
        let run = package::remove(removal, search_path, &mut log)?;
        if cli.json {
            println!("{}", serde_json::json!({ "package": run }));
        }
        if run.exit != Some(0) {
            // UN-12: the app is still installed, so its settings stay.
            if !cli.json {
                println!("`{}` failed, so the leftovers were kept.", run.command);
            }
            return Ok(ExitCode::from(3));
        }
    }
    if preview.report.rules.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    act_on(cli, startup, &preview, &rules, false)
}

/// UN-04, UN-07, UN-10: the package above the leftovers, all before anything changes.
fn print_uninstall_preview(
    cli: &Cli,
    app: &AppName,
    preview: &Survey,
    busy: &[Busy],
    package: Option<&PackagePreview>,
) -> Result<(), Box<dyn std::error::Error>> {
    if cli.json {
        let preview = serde_json::json!({
            "preview": { "report": preview.report, "busy": busy, "package": package }
        });
        println!("{preview}");
        return Ok(());
    }
    println!("{}\n", colour().paint(Tone::Strong, PREVIEW));
    if let Some(package) = package {
        print!("{}", colour().show(&package));
    }
    print!("{}", colour().show(&preview.report));
    if !busy.is_empty() {
        println!("{app} is running: quit {app} first, then run this again.");
    } else if preview.report.rules.is_empty() {
        println!("Nothing of {app} in your home.");
    }
    if package.is_none() {
        println!("{app} itself isn't removed: no package manager here owns it.");
    }
    Ok(())
}

/// PG-04, PG-05, IN-03: how many items the preview left out, and why. `what` is the
/// item's name, one and many; `reasons` pairs a skip reason with what to say about it.
fn print_left_out(cli: &Cli, preview: &Survey, what: (&str, &str), reasons: &[(&str, &str)]) {
    for (reason, why) in reasons {
        let count = preview
            .report
            .skipped
            .iter()
            .filter(|skip| skip.reason == *reason)
            .count();
        let what = if count == 1 { what.0 } else { what.1 };
        if count > 0 {
            say(
                cli,
                &format!("Left out {count} {what}: {why}. See --json.\n"),
            );
        }
    }
}

/// CN-05 to CN-07, CN-11: after the preview, the shared consent and the live run.
fn ask_and_act(
    cli: &Cli,
    startup: &Startup,
    preview: &Survey,
    rules: &[Rule],
    fix_permissions: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    // CN-07
    if stop_for_dry_run(cli, startup) || preview.report.rules.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    // CN-05
    if !go_ahead(cli, startup, CLEAN_ALL)? {
        return Ok(ExitCode::SUCCESS);
    }
    act_on(cli, startup, preview, rules, fix_permissions)
}

/// CN-06 to CN-11: cleans what the preview showed, once the user said yes.
fn act_on(
    cli: &Cli,
    startup: &Startup,
    preview: &Survey,
    rules: &[Rule],
    fix_permissions: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let interactive = !cli.yes;
    // CN-06, LF-05: a separate consent, never implied by --yes.
    let locked: usize = preview
        .report
        .rules
        .iter()
        .map(|rule| rule.locked.len())
        .sum();
    let permissions = if locked > 0
        && (fix_permissions
            || (interactive
                && confirm(
                    cli,
                    &format!(
                        "Open the {locked} locked {} (add u+rwx) so they can be removed too?",
                        if locked == 1 { "folder" } else { "folders" }
                    ),
                )?)) {
        Permissions::FixOwned
    } else {
        Permissions::Keep
    };

    // MN-08: the page now holds only the result; `--yes` keeps the preview on it, as
    // there was no question to show it with.
    if let Some(page) = cli.page.as_ref().filter(|_| !cli.yes) {
        page.clear();
    }
    let result = clean::act(preview, rules, startup, permissions)?;
    warn(cli, &result.failed_output());
    if cli.json {
        println!("{}", serde_json::json!({ "result": result }));
    } else {
        say(cli, &format!("\n{}", colour().show(&result)));
    }
    Ok(ExitCode::from(result.exit_code()))
}

/// AN-01..AN-09
fn run_analyze(
    cli: &Cli,
    args: &AnalyzeArgs,
    startup: &Startup,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let path = match &args.path {
        Some(path) => path.clone(),
        None => std::env::current_dir()?,
    };
    // AN-10
    let terminal = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    if terminal && !cli.json && !args.list {
        // P-05: in a dry run the trash step only previews.
        let dry_run = match startup.decision {
            Decision::DryRun(_) => Some(format!(
                "Dry run, so nothing moved{}.",
                startup::dry_run_notice(startup.decision)
                    .map(|notice| format!(" ({notice})"))
                    .unwrap_or_default()
            )),
            Decision::Live => None,
        };
        analyze::browse(
            &path,
            &startup.env.context(&startup.config),
            dry_run.as_deref(),
        )?;
        return Ok(ExitCode::SUCCESS);
    }
    let depth = usize::try_from(args.depth)?;
    let tree = analyze::measure(&path, depth)?;
    if cli.json {
        println!("{}", serde_json::to_string(&tree)?);
    } else {
        print!(
            "{}",
            colour().show(&analyze::Listing::new(&tree, depth, args.all))
        );
        // AN-25: on stderr, so the listing itself stays the same.
        if let Some(note) = analyze::size_note(std::path::Path::new(&tree.name)) {
            eprintln!("{note}");
        }
    }
    // AN-03, P-13
    Ok(if tree.partial {
        ExitCode::from(3)
    } else {
        ExitCode::SUCCESS
    })
}

/// ST-15 to ST-18: the live view needs a terminal, and isn't for scripts.
fn run_watch(cli: &Cli, args: &StatusArgs) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let terminal = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let refused = match (cli.json, terminal) {
        (true, _) => Some("--watch can't be used with --json; poll `onyx status --json` instead"),
        (_, false) => Some("--watch needs a terminal; use `onyx status` or `--json` instead"),
        _ => None,
    };
    if let Some(why) = refused {
        eprintln!("onyx: {why}");
        return Ok(ExitCode::from(2));
    }
    onyx::status::watch(std::time::Duration::from_secs(args.interval))?;
    Ok(ExitCode::SUCCESS)
}

/// SY-01..SY-11: previews every task, asks once, then runs each through sudo.
fn run_system(
    cli: &Cli,
    args: &SystemArgs,
    startup: &Startup,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let search_path = &startup.env.search_path;
    let tasks = system::detect(search_path);
    let selected = match system::select(tasks.active.clone(), &args.only, &args.skip) {
        Ok(selected) => selected,
        Err(unknown) => {
            eprintln!("onyx: there is no system task `{unknown}`; nothing changed");
            return Ok(ExitCode::from(2));
        }
    };
    let root = std::path::Path::new("/");
    let preview = system::preview(&tasks, &selected, root, search_path);
    let mut out = std::io::stdout().lock();
    if cli.json {
        writeln!(out, "{}", serde_json::json!({ "preview": preview }))?;
    } else {
        writeln!(out, "{}\n", colour().paint(Tone::Strong, PREVIEW))?;
        write!(out, "{}", colour().show(&preview))?;
    }
    out.flush()?;
    drop(out);

    // SY-05: a dry run never reaches sudo.
    if stop_for_dry_run(cli, startup) || selected.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    let Some(sudo) = &tasks.sudo else {
        return Ok(ExitCode::SUCCESS);
    };
    // SY-06
    if !go_ahead(cli, startup, "Run all of the above with sudo?")? {
        return Ok(ExitCode::SUCCESS);
    }
    // SY-11: fail closed before the first command.
    let mut log = CommandLog::open(&startup.env.context(&startup.config))?;
    let result = system::act(sudo, &selected, root, search_path, &mut log)?;
    if cli.json {
        println!("{}", serde_json::json!({ "result": result }));
    } else {
        print!("{}", colour().show(&result));
    }
    Ok(ExitCode::from(result.exit_code()))
}

/// A plan over `paths` in `mode`, run as `execution`.
fn self_plan(paths: &[PathBuf], mode: Mode, execution: Execution) -> Plan {
    Plan {
        candidates: paths
            .iter()
            .filter_map(|path| Candidate::scan(path).ok())
            .collect(),
        mode,
        execution,
        privilege: Privilege::User,
        permissions: Permissions::Keep,
    }
}

/// SE-06: onyx's own download folder, removed whatever happened and never logged.
fn remove_scratch(folder: &std::path::Path, ctx: &onyx::safe_delete::Context) {
    let mut quiet = ctx.clone();
    quiet.oplog = None;
    let plan = self_plan(&[folder.to_path_buf()], Mode::Permanent, Execution::Live);
    if safe_delete::execute(&plan, &quiet).is_err() {
        eprintln!("onyx: couldn't remove {}", folder.display());
    }
}

/// SE-01 to SE-06: the newest signed release, checked, previewed, then swapped in.
fn run_update(cli: &Cli, startup: &Startup) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let ctx = startup.env.context(&startup.config);
    let current = env!("CARGO_PKG_VERSION");
    // SE-04: decided before anything is fetched.
    let binary = match install::own_binary(&startup.env) {
        Ok(binary) => binary,
        Err(why) => return Err(format!("{why}; nothing changed").into()),
    };
    let tools = install::Tools::find(&startup.env.search_path)?;
    let tag = tools.latest()?;
    if !install::is_newer(&tag, current) {
        println!("onyx {current} is the newest release. Nothing changed.");
        return Ok(ExitCode::SUCCESS);
    }
    let prepared = install::prepare(&tools, &tag)?;
    let result = update_from(cli, startup, &ctx, &binary, current, &prepared);
    remove_scratch(&prepared.folder, &ctx);
    result
}

fn update_from(
    cli: &Cli,
    startup: &Startup,
    ctx: &onyx::safe_delete::Context,
    binary: &std::path::Path,
    current: &str,
    prepared: &install::Prepared,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    // SE-03
    println!("{}\n", colour().paint(Tone::Strong, PREVIEW));
    println!(
        "  onyx {current} -> {}",
        prepared.tag.trim_start_matches('v')
    );
    println!("  from {}", prepared.url);
    for step in &prepared.steps {
        let mark = if step.ok { "ok    " } else { "FAILED" };
        println!("  {mark} {}", step.what);
    }
    let Some(new) = &prepared.binary else {
        return Err("the release didn't pass its checks; nothing changed".into());
    };
    println!(
        "  would replace {} (the old one goes to the trash)\n",
        binary.display()
    );
    if stop_for_dry_run(cli, startup) || !go_ahead(cli, startup, "Replace onyx?")? {
        return Ok(ExitCode::SUCCESS);
    }
    // SY-11: fail closed before the swap.
    let mut log = CommandLog::open(ctx)?;
    let old = safe_delete::swap_in(binary, new, ctx.euid).map_err(|errno| {
        format!("couldn't put the new onyx in place ({errno}); nothing changed")
    })?;
    let version = prepared.tag.trim_start_matches('v');
    log.record(
        &[
            "onyx".into(),
            "update".into(),
            "--to".into(),
            version.into(),
        ],
        Some(0),
        0,
    )?;
    let report = safe_delete::execute(&self_plan(&[old], Mode::Trash, Execution::Live), ctx)?;
    for (path, outcome) in &report.results {
        println!("{}", install::outcome_line(path, outcome));
    }
    println!("onyx is now {version}.");
    Ok(ExitCode::from(
        u8::try_from(report.exit_code()).unwrap_or(3),
    ))
}

/// SE-07, SE-08: onyx's own files, after the preview and a yes.
fn run_remove(
    cli: &Cli,
    args: &RemoveArgs,
    startup: &Startup,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let ctx = startup.env.context(&startup.config);
    let binary = install::own_binary(&startup.env);
    let mut paths = install::leftovers(binary.as_deref().ok(), &startup.env.dirs, args.with_log);
    // RM-07
    let reminder = Units::new(&startup.env.dirs.config).installed();
    paths.extend(reminder.iter().cloned());
    let mode = if args.permanent {
        Mode::Permanent
    } else {
        Mode::Trash
    };
    let preview = safe_delete::execute(&self_plan(&paths, mode, Execution::DryRun), &ctx)?;
    println!("{}\n", colour().paint(Tone::Strong, PREVIEW));
    for (path, outcome) in &preview.results {
        println!("{}", install::outcome_line(path, outcome));
    }
    if let Err(why) = &binary {
        println!("\nThe binary stays: {why}.");
    }
    if !reminder.is_empty() {
        println!("\nRuns `{}` first.", remind::DISABLE.join(" "));
    }
    if !args.with_log {
        println!("The operation log stays (--with-log removes it).");
    }
    if preview.results.is_empty()
        || stop_for_dry_run(cli, startup)
        || !go_ahead(cli, startup, "Remove onyx?")?
    {
        return Ok(ExitCode::SUCCESS);
    }
    // RM-07: best effort, and reported. Without its files the timer is gone at the next
    // login anyway.
    let disabled = reminder.is_empty() || systemctl(&remind::DISABLE, startup)?;
    let report = safe_delete::execute(&self_plan(&paths, mode, Execution::Live), &ctx)?;
    for (path, outcome) in &report.results {
        println!("{}", install::outcome_line(path, outcome));
    }
    println!("onyx is removed.");
    if !disabled {
        return Ok(ExitCode::from(3));
    }
    Ok(ExitCode::from(
        u8::try_from(report.exit_code()).unwrap_or(3),
    ))
}

/// MN-02 to MN-04: the menu, until it's quit. Each pick is parsed and run like a
/// typed command line, with the menu's global flags.
fn run_menu(cli: &Cli) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let banner = onyx::banner::for_terminal().unwrap_or_default();
    let mut selected = 0;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    while let Some(mut entry) = onyx::menu::pick(&banner, home.as_deref(), &mut selected)? {
        // OV-05
        if entry == onyx::menu::Entry::Overview {
            match open_overview(cli) {
                Ok(Some(picked)) => entry = picked,
                Ok(None) => continue,
                Err(error) => {
                    let page = Page::default();
                    page.add(&format!("onyx: {error}\n"));
                    page.read()?;
                    continue;
                }
            }
        }
        let mut args: Vec<std::ffi::OsString> = vec!["onyx".into()];
        for (on, flag) in [
            (cli.dry_run, "--dry-run"),
            (cli.live, "--live"),
            (cli.yes, "--yes"),
        ] {
            if on {
                args.push(flag.into());
            }
        }
        args.extend(entry.args().iter().map(Into::into));
        match entry {
            onyx::menu::Entry::Uninstall => match ask_app()? {
                Some(app) => args.push(app.into()),
                None => continue,
            },
            onyx::menu::Entry::Analyze => args.extend(std::env::var_os("HOME")),
            _ => {}
        }
        let mut picked = Cli::try_parse_from(&args)?;
        if entry.stays_inside() {
            picked.page = Some(Page::default());
            // MN-08: on the normal screen, where Ctrl-C stops it.
            eprintln!("{}", colour().paint(Tone::Dim, "Measuring…"));
        }
        let code = run(&picked).unwrap_or_else(|error| {
            warn(&picked, &format!("onyx: {error}\n"));
            ExitCode::from(1)
        });
        // MN-04: anything but an error was on that screen.
        if entry.has_own_screen() && code != ExitCode::from(1) {
            continue;
        }
        // MN-04: ExitCode can't be read back, and onyx only uses 0 to 3.
        if let Some(n) = (1..=3).find(|n| code == ExitCode::from(*n)) {
            let text = colour().paint(Tone::Warn, &format!("Exit code {n}."));
            say(&picked, &format!("\n{text}\n"));
        }
        if let Some(page) = &picked.page {
            page.read()?;
            continue;
        }
        let back = colour().paint(Tone::Dim, "Press Enter to go back to the menu.");
        print!("\n{back} ");
        std::io::stdout().flush()?;
        std::io::stdin().lock().read_line(&mut String::new())?;
    }
    Ok(ExitCode::SUCCESS)
}

/// OV-05
fn open_overview(cli: &Cli) -> Result<Option<onyx::menu::Entry>, Box<dyn std::error::Error>> {
    let startup = startup::start(
        cli.requested(),
        |name| std::env::var_os(name),
        rustix::process::geteuid(),
    )?;
    overview::pick(&startup)
}

/// MN-03: the app to uninstall, asked on a normal line. `None` when left empty.
fn ask_app() -> std::io::Result<Option<String>> {
    print!("App to uninstall (its exact folder name; empty to go back): ");
    std::io::stdout().flush()?;
    let mut name = String::new();
    std::io::stdin().lock().read_line(&mut name)?;
    let name = name.trim();
    Ok((!name.is_empty()).then(|| name.to_owned()))
}

/// HI-01 to HI-07: the operation log, newest first.
fn run_history(
    cli: &Cli,
    args: &HistoryArgs,
    startup: &Startup,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    // The path the log is written to, even when ONYX_NO_OPLOG stops new entries.
    let log = startup.env.dirs.state.join("onyx/operations.log");
    let history = onyx::history::read(&log)?;
    // HI-08
    let terminal = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    if terminal && !cli.json && !args.list {
        let limit = args.limit.map(|limit| limit as usize);
        let shown = history.map_or_else(Default::default, |h| h.select(args.since, limit));
        let code = shown.exit_code();
        onyx::history::browse(shown, &startup.env.dirs.home)?;
        return Ok(ExitCode::from(code));
    }
    let Some(history) = history else {
        if cli.json {
            println!(
                "{}",
                serde_json::json!({ "entries": [], "skipped_lines": 0, "left_out": 0 })
            );
        } else {
            say(cli, "Nothing in the history yet.\n");
        }
        return Ok(ExitCode::SUCCESS);
    };
    let limit = (!args.all).then_some(args.limit.map_or(50, |limit| limit as usize));
    let shown = history.select(args.since, limit);
    if cli.json {
        println!("{}", serde_json::to_string(&shown)?);
    } else {
        say(cli, &colour().show(&shown));
    }
    Ok(ExitCode::from(shown.exit_code()))
}

/// RS-01 to RS-07
fn run_restore(
    cli: &Cli,
    args: &RestoreArgs,
    startup: &Startup,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let ctx = startup.env.context(&startup.config);
    let log = startup.env.dirs.state.join("onyx/operations.log");
    let items = restore::find(&log, &ctx)?;
    let terminal = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let chosen = if !args.paths.is_empty() {
        match restore::newest_of(&items, &args.paths)? {
            Ok(chosen) => chosen,
            Err(missing) => {
                // RS-03
                return Err(format!(
                    "nothing onyx trashed from {} is still in the trash. Nothing changed",
                    missing.display()
                )
                .into());
            }
        }
    } else if cli.json {
        println!("{}", serde_json::json!({ "items": restore::json(&items) }));
        return Ok(ExitCode::SUCCESS);
    } else if items.is_empty() {
        say(cli, "Nothing onyx trashed is still in the trash.\n");
        return Ok(ExitCode::SUCCESS);
    } else if !terminal {
        print!("{}", restore::list(&items));
        return Ok(ExitCode::SUCCESS);
    } else {
        // RS-02
        let home = &startup.env.dirs.home;
        let load = || Ok(restore::rows(&restore::find(&log, &ctx)?, home, &ctx)?);
        let Some(picked) = pick::pick("Choose what to put back", load)? else {
            if cli.page.is_none() {
                println!("Nothing changed.");
            }
            return Ok(ExitCode::SUCCESS);
        };
        restore::find(&log, &ctx)?
            .into_iter()
            .filter(|item| picked.ticked.contains(&item.location()))
            .collect()
    };

    // RS-05
    let preview = safe_delete::restore(&chosen, &ctx, Execution::DryRun)?;
    if cli.json {
        let items = restore::results_json(&chosen, &preview);
        println!("{}", serde_json::json!({ "preview": items }));
    } else {
        let title = colour().paint(Tone::Strong, PREVIEW);
        let text = restore::results(&chosen, &preview, "goes back", colour());
        say(cli, &format!("{title}\n\n{text}"));
    }
    let kept = preview.iter().any(Result::is_err);
    let ready: Vec<_> = chosen
        .into_iter()
        .zip(&preview)
        .filter_map(|(item, result)| result.is_ok().then_some(item))
        .collect();
    let code = |kept: bool| ExitCode::from(if kept { 3 } else { 0 });
    if ready.is_empty() || stop_for_dry_run(cli, startup) {
        return Ok(code(kept));
    }
    if !go_ahead(cli, startup, "Put all of the above back?")? {
        return Ok(ExitCode::SUCCESS);
    }
    // MN-08
    if let Some(page) = cli.page.as_ref().filter(|_| !cli.yes) {
        page.clear();
    }
    let results = safe_delete::restore(&ready, &ctx, Execution::Live)?;
    if cli.json {
        let items = restore::results_json(&ready, &results);
        println!("{}", serde_json::json!({ "result": items }));
    } else {
        let text = restore::results(&ready, &results, "restored", colour());
        say(cli, &format!("\n{text}"));
    }
    Ok(code(kept || results.iter().any(Result::is_err)))
}

/// RM-01, RM-02
fn run_remind(
    cli: &Cli,
    at: u8,
    startup: &Startup,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let check = remind::Check::new(&startup.env.dirs.home, at)
        .ok_or("can't tell how full the home disk is")?;
    let live = startup.decision.execution() == Execution::Live;
    let notified = check.is_due() && live;
    if notified {
        check.notify(&startup.env.search_path)?;
    }
    if cli.json {
        let report = serde_json::json!({
            "used_percent": check.used_percent,
            "free": check.free,
            "at": at,
            "notified": notified,
        });
        println!("{report}");
        return Ok(ExitCode::SUCCESS);
    }
    println!("{}", check.text());
    match (check.is_due(), live) {
        (true, true) => println!("Sent a notification."),
        (true, false) => println!("Would send a notification."),
        (false, _) => println!("No reminder below {at}%."),
    }
    Ok(ExitCode::SUCCESS)
}

/// RM-05: runs `command` and logs it. Whether it worked.
fn systemctl(command: &[&str], startup: &Startup) -> Result<bool, Box<dyn std::error::Error>> {
    let ctx = startup.env.context(&startup.config);
    let mut log = CommandLog::open(&ctx)?;
    let exit = remind::run(command, &startup.env.search_path);
    let words: Vec<String> = command.iter().map(|word| (*word).to_owned()).collect();
    log.record(&words, exit, 0)?;
    if exit != Some(0) {
        eprintln!("onyx: `{}` failed", words.join(" "));
    }
    Ok(exit == Some(0))
}

/// RM-06
fn reminder_units(startup: &Startup) -> Result<Units, Box<dyn std::error::Error>> {
    let units = Units::new(&startup.env.dirs.config);
    if let Some(path) = units.foreign() {
        return Err(format!(
            "{} is there and onyx didn't write it. Nothing changed",
            path.display()
        )
        .into());
    }
    Ok(units)
}

/// RM-03
fn remind_on(cli: &Cli, at: u8, startup: &Startup) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let units = reminder_units(startup)?;
    if onyx::rules::find_tool("systemctl", &startup.env.search_path).is_none() {
        return Err("the daily check needs systemd, and systemctl isn't installed".into());
    }
    let exe = std::env::current_exe()?;
    let exe = exe.to_str().ok_or("onyx's own path isn't valid UTF-8")?;
    println!("{}\n", colour().paint(Tone::Strong, PREVIEW));
    for (path, text) in units.files(exe, at) {
        println!("Writes {}:", path.display());
        for line in text.lines() {
            println!("  {}", colour().paint(Tone::Dim, line));
        }
        println!();
    }
    println!("Runs these commands");
    println!("  {}", remind::RELOAD.join(" "));
    println!("  {}", remind::ENABLE.join(" "));
    if stop_for_dry_run(cli, startup) || !go_ahead(cli, startup, "Turn on the daily disk check?")? {
        return Ok(ExitCode::SUCCESS);
    }
    units.write(exe, at)?;
    if systemctl(&remind::RELOAD, startup)? && systemctl(&remind::ENABLE, startup)? {
        println!("The disk is checked daily; `onyx remind --off` stops it.");
        return Ok(ExitCode::SUCCESS);
    }
    println!("The files are there, but the check isn't on; `onyx remind --off` removes them.");
    Ok(ExitCode::from(3))
}

/// RM-04
fn remind_off(cli: &Cli, startup: &Startup) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let paths = reminder_units(startup)?.installed();
    if paths.is_empty() {
        println!("The daily disk check isn't on.");
        return Ok(ExitCode::SUCCESS);
    }
    let ctx = startup.env.context(&startup.config);
    let plan = |execution| self_plan(&paths, Mode::Permanent, execution);
    println!("{}\n", colour().paint(Tone::Strong, PREVIEW));
    for (path, outcome) in &safe_delete::execute(&plan(Execution::DryRun), &ctx)?.results {
        println!("{}", install::outcome_line(path, outcome));
    }
    println!("\nRuns these commands");
    println!("  {}", remind::DISABLE.join(" "));
    println!("  {}", remind::RELOAD.join(" "));
    if stop_for_dry_run(cli, startup) || !go_ahead(cli, startup, "Turn off the daily disk check?")?
    {
        return Ok(ExitCode::SUCCESS);
    }
    if !systemctl(&remind::DISABLE, startup)? {
        println!("The check is still on, so its files were kept.");
        return Ok(ExitCode::from(3));
    }
    let report = safe_delete::execute(&plan(Execution::Live), &ctx)?;
    for (path, outcome) in &report.results {
        println!("{}", install::outcome_line(path, outcome));
    }
    let reloaded = systemctl(&remind::RELOAD, startup)?;
    println!("The daily disk check is off.");
    Ok(ExitCode::from(if reloaded && report.exit_code() == 0 {
        0
    } else {
        3
    }))
}

/// OP-01 to OP-08: like `onyx system`, the preview, one question, then each command
/// through sudo.
fn run_optimize(
    cli: &Cli,
    args: &OptimizeArgs,
    startup: &Startup,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let search_path = &startup.env.search_path;
    let tasks = optimize::detect(search_path);
    let selected = match optimize::select(tasks.active.clone(), &args.only, &args.skip) {
        Ok(selected) => selected,
        Err(unknown) => {
            eprintln!("onyx: there is no optimize task `{unknown}`; nothing changed");
            return Ok(ExitCode::from(2));
        }
    };
    let preview = optimize::preview(&tasks, &selected, search_path);
    if cli.json {
        println!("{}", serde_json::json!({ "preview": preview }));
    } else {
        println!("{}\n", colour().paint(Tone::Strong, PREVIEW));
        print!("{}", colour().show(&preview));
    }
    // OP-07: a dry run never reaches sudo.
    if stop_for_dry_run(cli, startup) || !preview.has_work() {
        return Ok(ExitCode::SUCCESS);
    }
    if !go_ahead(cli, startup, &preview.question())? {
        return Ok(ExitCode::SUCCESS);
    }
    // SY-11: fail closed before the first command.
    let mut log = CommandLog::open(&startup.env.context(&startup.config))?;
    let result = optimize::act(&preview, search_path, &mut log)?;
    if cli.json {
        println!("{}", serde_json::json!({ "result": result }));
    } else {
        print!("{}", colour().show(&result));
    }
    Ok(ExitCode::from(result.exit_code()))
}

/// CN-07, SY-05: a dry run stops after the preview, saying why.
fn stop_for_dry_run(cli: &Cli, startup: &Startup) -> bool {
    let Decision::DryRun(_) = startup.decision else {
        return false;
    };
    if let Some(notice) = startup::dry_run_notice(startup.decision) {
        warn(cli, &format!("onyx: {notice}\n"));
    }
    true
}

/// CN-05, SY-06: `--yes`, or a yes on the terminal. With neither, nothing changes.
fn go_ahead(
    cli: &Cli,
    startup: &Startup,
    question: &str,
) -> Result<bool, Box<dyn std::error::Error>> {
    let how = if cli.yes {
        // P-14: the preview is seen before anything changes, question or not.
        if let Some(page) = &cli.page {
            print!("{}", page.text());
        }
        Confirmed::YesFlag
    } else if !std::io::stdin().is_terminal() {
        return Err(
            "no terminal to ask for confirmation; pass --yes to go ahead. Nothing changed".into(),
        );
    } else {
        match ask(cli, startup, question)? {
            Some(how) => how,
            None => {
                match &cli.page {
                    // MN-07: straight back to the menu.
                    Some(page) => page.clear(),
                    None => println!("Nothing changed."),
                }
                return Ok(false);
            }
        }
    };
    // FP-06: before anything changes; a failed write stops the run (SD-15).
    let ctx = startup.env.context(&startup.config);
    CommandLog::open(&ctx)?
        .confirmed(how, question)
        .map_err(|error| format!("can't write the operation log: {error}. Nothing changed"))?;
    Ok(true)
}

/// FP-03, FP-04: the fingerprint when the config asks for it, else (or when it isn't
/// confirmed) the typed question. `None` is no.
fn ask(cli: &Cli, startup: &Startup, question: &str) -> std::io::Result<Option<Confirmed>> {
    if startup.config.confirm == Confirm::Fingerprint {
        // MN-07: `fprintd-verify` and what follows it need the normal screen.
        if let Some(page) = &cli.page {
            if !page.go_on(question)? {
                return Ok(None);
            }
        }
        eprintln!("{question}");
        eprintln!("Touch the fingerprint sensor to go ahead, or press Ctrl-C to stop.");
        match fingerprint::verify(&startup.env.search_path) {
            Verified::Matched => return Ok(Some(Confirmed::Fingerprint)),
            other => eprintln!("{other}; answer here instead."),
        }
    }
    Ok(confirm(cli, question)?.then_some(Confirmed::Typed))
}

/// P-14, CN-04: printed in full before anything changes, `--json` included.
fn print_preview(
    cli: &Cli,
    preview: &Survey,
    busy: &[Busy],
) -> Result<(), Box<dyn std::error::Error>> {
    if cli.json {
        let preview = serde_json::json!({ "preview": { "report": preview.report, "busy": busy } });
        println!("{preview}");
    } else {
        let mut text = format!("{}\n\n", colour().paint(Tone::Strong, PREVIEW));
        text += &colour().show(&preview.report);
        if !busy.is_empty() {
            text.push('\n');
        }
        for left_out in busy {
            let line = format!(
                "Left out while {} is running: {}",
                left_out.program, left_out.name
            );
            text += &format!("{}\n", colour().paint(Tone::Dim, &line));
        }
        say(cli, &text);
    }
    std::io::stdout().flush()?;
    Ok(())
}

/// Asks on stderr; only `y` or `yes` is a yes (CN-05).
fn confirm(cli: &Cli, question: &str) -> std::io::Result<bool> {
    if let Some(page) = &cli.page {
        return page.ask(question);
    }
    let question = Colour::on(&std::io::stderr()).paint(Tone::Strong, question);
    eprint!("\n{question} [y/N] ");
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer)?;
    Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
}

fn run_scan(cli: &Cli, startup: &Startup) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let report = scan::scan(startup)?;
    if cli.json {
        println!("{}", serde_json::to_string(&report)?);
    } else {
        say(cli, &colour().show(&report));
    }
    // SC-07, P-13
    Ok(if report.partial {
        ExitCode::from(3)
    } else {
        ExitCode::SUCCESS
    })
}
