# 025: `onyx restore`

Status: Implemented
Prefix: RS

## Goal

`onyx restore` puts back what onyx moved to the trash, where it was. It works from the operation log, so it offers only what onyx itself trashed and what is still in the trash.

## Non-goals

- Bringing back what was deleted permanently. Nothing can.
- Being a trash manager. Items other programs trashed are the file manager's business, and onyx never empties the trash.
- Reinstalling a package that `uninstall` removed.

## Requirements

- **RS-01** An item can be restored when the log has a `trashed` entry for its path and a trash onyx uses (SD-11) has a `.trashinfo` naming that path, with its item beside it. Finding them changes nothing. When a path was trashed more than once, each copy is an item with its own date.
- **RS-02** `onyx restore` on a terminal shows them, newest first, in the checklist of CN-14, all unticked, with their sizes and dates. An item that can't go back (RS-04) can't be ticked, and its line says why. With `--json`, or without a terminal, it lists them and changes nothing.
- **RS-03** `onyx restore <path>…` restores the newest copy of each named path. If one has none, onyx says so, changes nothing and exits 1.
- **RS-04** An item goes back only to its own path. If something is there now, or its folder is gone or is reached through a symlink, it's left in the trash and reported. Nothing is ever overwritten (`RENAME_NOREPLACE`), no folder is created, and nothing is copied across filesystems.
- **RS-05** The usual order holds: the preview with full paths, one question (default no), then only what the preview showed; an item that changed in between is skipped (P-14, SD-08, SD-10). `--yes` and `--dry-run` work as everywhere.
- **RS-06** Restoring goes through the safe-delete module (P-01). Each restored item is logged with the outcome `restored`; `history` shows it, and doesn't count it as freed. The `.trashinfo` is removed after the item is back. If a log write fails, the rest stay in the trash (SD-15).
- **RS-07** The exit code is 3 if any chosen item stayed in the trash.
- **RS-08** `Restore` is in the menu after `History`, shown inside it (MN-06).

## Test strategy

- Unit tests on real files in a temp home: a round trip of a file and of a folder, a taken place, a missing folder, two copies of one path, an item changed after the preview, and names that need encoding.
- Smoke tests: trash with `installer --yes`, then list, dry run, restore by path, and `history`; a pty test ticks one item and answers `y`.

## Decisions

- **Its own command**, which replaces 017's non-goal of undoing (maintainer, 2026-12-29, #96).
