# 006: `onyx clean`

Status: Implemented
Prefix: CN

## Goal

`onyx clean` frees the space `onyx scan` found. It always shows the full dry run first (P-14), asks before changing anything (P-06), runs a tool's own cleanup command when it has one (P-07), leaves alone the data of programs that are running (P-08), and reports exactly what it freed.

## Non-goals

- System data (pacman cache, journal). That is the system step (007, #7).
- Emptying the trash (010 Decisions).

## Model

1. Start up (004) and match the enabled rules (002), narrowed by `--only` and `--skip` (CN-02).
   With `--pick`, the user then chooses among them from a list (CN-14).
2. Leave out rules whose programs are running (CN-03).
3. **Preview** (P-14): a safe-delete dry run of every remaining candidate, shown like `scan`, plus the exact command line for each rule that has `clean_with`, and the locked folders (LF-06).
4. **Ask** (P-06): one yes/no for the whole preview, default no. Then, if there are locked folders, one more yes/no to open them (LF-05), default no.
5. **Act**: for each rule, run its `clean_with` command, or else run its candidates through safe delete, live, with the modes the preview showed.
6. **Report** what was freed, per rule, and the total.

## Requirements

### Choosing
- **CN-01** With no flags, `clean` acts on every enabled, applicable rule with matches, as `scan` shows them.
- **CN-02** `--only <id>…` limits the run to the named rules; `--skip <id>…` leaves the named rules out. An id that names no loaded rule is a usage error (exit 2), as a typo would otherwise clean more than meant.
- **CN-03** A rule whose `processes` (P-08) include a running program is left out, and the preview names the rule and the program. Running programs are read from `/proc/*/comm`, `/proc/*/cmdline` and `/proc/*/exe` (the executable's base name). `exe` gives the real name of a program started through a symlink or under another name.

- **CN-13** A rule with `opt_in = true` is left out of `scan` and of a plain `clean`. Only naming it with `--only` cleans it.

### Choosing from a list
- **CN-14** `onyx clean --pick` shows a full-screen checklist of the rules with something to clean, largest first, on onyx's terminal code (AN-15, AN-16). It needs a terminal on stdin and stdout and no `--json` (exit 2). The list only picks: nothing changes until the usual preview of what was picked and its question (CN-04, CN-05). `q`, Esc and Ctrl-C leave with "Nothing changed." and exit 0.
- **CN-15** Every rule `--only` and `--skip` allow is listed. A rule starts ticked, except an opt-in rule that `--only` doesn't name (CN-13), which starts unticked with a warning. A rule whose program is running (CN-03) can't be ticked, and its line names the program to close. There is no way to force it. Space ticks and unticks, and `a` ticks every rule but the opt-in ones, or unticks everything when they already are. Enter goes on once something is ticked, and the last lines show how many are ticked and their size.
- **CN-16** `r` measures again and looks again for running programs, keeping the user's ticks.
- **CN-18** The list remembers which rules were left unticked, and starts with them unticked next time. It's saved after the yes to the question (CN-05), so a no or a dry run saves nothing, in `$XDG_STATE_HOME/onyx/unticked.json` (a list of rule ids), because onyx never writes its config (003). An opt-in rule always starts unticked, so it's never cleaned out of habit. A rule that wasn't offered or was in use keeps what was remembered. With `--only`, the named rules start ticked and nothing is saved. A missing or unreadable file means nothing is remembered, and a failed save is reported but doesn't stop the run.
- **CN-17** After Enter, the picked rules are measured and checked for running programs again, so the preview shows what is true then, not when the list was drawn.

### Preview and consent
- **CN-04** The live run prints the full preview before the first change: every rule, its size, its mode (rules going to the trash say so), and the command it would run (P-14). With `--json`, the preview is a JSON object on stdout before the result.
- **CN-05** Interactive runs ask once, default no. Anything but `y` or `yes` changes nothing, and onyx exits 0 with "Nothing changed." A run without a terminal on stdin needs `--yes`; without it, onyx prints the preview and exits 1 with nothing changed.
- **CN-06** The locked-folder consent (LF-05) is a second question, after the first yes, default no. Non-interactive runs need `--fix-permissions`. Without consent, locked folders are kept (LF-01).
- **CN-07** `--dry-run` (or a dry run from the config or `ONYX_DRY_RUN`, with the CL-06 notice) prints the preview and stops, changing nothing.

### Acting
- **CN-08** A rule with `clean_with` runs that command, with no shell, `$PATH` limited to its absolute entries (SC-10), stdin closed, `$HOME` as its working folder (#84), and its output shown if it fails (LK-06). onyx never also deletes that rule's files. If the command fails (non-zero exit, or it can't start), the rule is reported as failed and its files are left alone (P-02). Its freed size is measured as the rule's size before minus after.
- **CN-09** Owning-tool commands run first. Every other rule's candidates go through one live safe-delete plan per mode, with the identity recorded by the preview's scan, so anything that changed since the preview is skipped (SD-08, SD-10).
- **CN-10** `--permanent` and `--trash` override the mode of every rule in the run (000 Decisions). They conflict with each other (exit 2).

### Reporting
- **CN-11** The result lists, per rule, what was freed and what was skipped or failed and why, and the total freed. The exit code is 0 when everything planned was done, 3 when anything failed or was kept (P-13).
- **CN-12** Every change is in the operation log (SD-15). An owning-tool command is logged too: its command line, exit status, and the bytes freed.

## Test strategy

- Smoke tests run the real binary in a temp home with `--yes` (and stdin from a pipe for the interactive cases), as 004 and 005 do. Each checks the files that were removed and those that must remain.
- CN-04: the preview text appears on stdout before any change. A rule with a fake `clean_with` tool records when it ran; the test checks the preview was already printed.
- CN-03: a test starts a dummy process named like a rule's `processes` (a copy of `sleep` with that name) and checks the rule is left out.
- CN-08: fake tools on a temp `$PATH`, one that succeeds and one that fails.
- CN-15, CN-16: the list is pure functions from state and key to state and lines, as the browser's is; one pty test unticks a rule and checks only the other is cleaned.
- CN-18: pty runs in one temp home: untick, yes, then the next list starts with it unticked; a no and a dry run leave no file.
- P-05: `clean --dry-run` and `clean` answered "no" leave a snapshot of the temp home unchanged.

## Decisions

- **A plain `onyx clean` stays as it was**: flags and one question (CN-02, CN-05). The list is `--pick`, which the menu uses (MN-03).
- **No force in the list** (CN-15). `uv cache clean --force` deletes the files of tools `uvx` is running from that cache, so forcing breaks P-08 for real.
- **A failing owning tool is reported, never worked around** (CN-08, P-02).
- **Cleanup tools run in `$HOME`** (maintainer, 2026-10-31, #84), never in the folder onyx was started from. Tools read config from their working folder (a project's `.npmrc` can set `cache=`), so a project could otherwise make a tool clean something other than what the preview measured.
- **No terminal and no `--yes`: preview, change nothing, exit 1** (CN-05).
