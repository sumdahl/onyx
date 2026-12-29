# 026: `onyx remind`

Status: Implemented
Prefix: RM

## Goal

onyx can tell you when your disk is nearly full, before it is. `onyx remind` checks once and sends a desktop notification; `onyx remind --on` has systemd run that check daily.

## Non-goals

- Cleaning anything, ever, on its own. The reminder names a command; you run it (P-06, P-14).
- A background program. systemd starts the check and it ends at once.
- Other schedulers. Without systemd, run `onyx remind` from cron or a login script.

## Requirements

- **RM-01** `onyx remind` works out how full the filesystem holding the home folder is, as the menu does (LK-08). At or above `--at <PERCENT>` (1 to 100, default 90) it sends one notification with `notify-send`, saying how full it is, how much is free, and to run `onyx`. Below that it sends nothing. Either way it prints the numbers and exits 0. It never measures caches or removes anything.
- **RM-02** `--dry-run` says what it would send, and sends nothing. If `notify-send` is missing or fails, onyx says so and exits 1. `--json` prints `{"used_percent", "free", "at", "notified"}`.
- **RM-03** `onyx remind --on` writes `onyx-remind.service` and `onyx-remind.timer` in `$XDG_CONFIG_HOME/systemd/user`, then runs `systemctl --user daemon-reload` and `systemctl --user enable --now onyx-remind.timer`. The timer runs daily, and after a missed day at the next start. The service runs this onyx, by its full path, with `remind --live --at <PERCENT>`, so `dry_run` in the config doesn't silence it. Never as root.
- **RM-04** `onyx remind --off` runs `systemctl --user disable --now onyx-remind.timer`, deletes the two files through safe delete (P-01), and reloads systemd. If the timer can't be disabled, the files stay.
- **RM-05** Both show the files and the exact commands first, ask once (default no), and change nothing in a dry run (P-05, P-14). Each command is logged (P-09). The exit code is 3 if a command failed.
- **RM-06** onyx writes over or deletes only files that start with its own marker line. A file, symlink or folder of that name that isn't onyx's stops it with nothing changed (P-02).
- **RM-07** `onyx remove` disables the timer first, and takes the two files too.

## Test strategy

- Unit tests: the files' text, a path that needs quoting, and what counts as onyx's own file.
- Smoke tests with a fake `systemctl` and `notify-send` on a temp `$PATH`, which record their arguments: `--at 1` notifies, a dry run doesn't, `--on` and `--off` round trip, a foreign file is refused, a failing `systemctl` exits 3, and `remove` cleans up.

## Decisions

- **Off until asked for, and it never cleans** (maintainer, 2026-12-29, #97).
