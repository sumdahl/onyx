# 024: `onyx overview`

Status: Implemented
Prefix: OV

## Goal

One screen answers "what is the biggest thing onyx can free?" It puts the caches, the projects' build folders and the old installers side by side, largest first, with the command for each. In the menu it's the first entry, and picking a line opens that command.

## Non-goals

- Changing `scan`. It stays the preview of `clean`, and installers stay out of it (009).
- Removing anything. Each command keeps its own preview and question (P-14).
- What needs `sudo` (`system`, `optimize`). Measuring those runs other programs.

## Requirements

- **OV-01** `onyx overview` lists three lines: caches (`onyx clean`), project build folders (`onyx purge`) and old installers (`onyx installer`), largest first, and a total. It changes nothing, with or without `--dry-run`, and never runs an owning tool's cleanup.
- **OV-02** Each size is what that command, run now with its defaults, would act on, from the same finding and dry-run code. For caches that leaves out rules in use (SC-11), and the line says how much is in use. The installers' line says they go to the trash, which frees space only once it's emptied.
- **OV-03** Without `purge_paths` there is nothing to look in, so that line says to set them, not `0 B` alone.
- **OV-04** `--json` prints `{"total", "partial", "lines": [{"id", "bytes", "in_use", "command"}]}`, with ids `caches`, `builds` and `installers`. If something couldn't be read, the report says so and the exit code is 3 (P-12, P-13).
- **OV-05** `Overview` is the menu's first entry. It shows the same lines as a list to pick from; Enter runs that line's menu entry as MN-03 does, and `q`, Esc or Ctrl-C goes back.

## Test strategy

- A unit test: every line of the list and the report fits 80 columns.
- Smoke tests in a temp home with a cache, an old build folder and an old installer: the order, sizes and commands, the JSON shape, and an unchanged snapshot (P-05).
- A pty test picks the first line in the menu and checks its command opens.

## Decisions

- **Its own command, not a new `scan`** (maintainer, 2026-12-29, #95).
