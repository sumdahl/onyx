# 019: The `onyx` menu

Status: Implemented
Prefix: MN

## Goal

A bare `onyx` on a terminal opens a small full-screen menu of what onyx can do, under the banner (016). Picking an entry runs that command exactly as typing it would: its dry run first, its preview, its own question (P-14). Scripts and pipes keep getting `onyx scan`.

## Non-goals

- A second way to delete. The menu only starts commands; each one runs its own code path, flags and question.
- Choosing options inside the menu (`--permanent`, paths). The menu runs each command with its defaults, except that `Clean` opens the checklist (CN-14); the command line is for the rest.
- A dependency. It uses onyx's own terminal code (`src/terminal.rs`, AN-15, AN-16).

## The menu

```text
<banner>

❯ Overview    the biggest things onyx can free
  Scan        what could be freed (changes nothing)
  Clean       caches and other regenerable data
  Purge       build folders of your projects
  Installers  old installers in Downloads and Desktop
  Uninstall   an app and what it left behind
  Analyze     what takes the space in your home
  Status      the machine's health, live
  System      pacman cache, journal, coredumps (sudo)
  Optimize    unneeded packages and upkeep (sudo)
  History     what onyx has removed
  Restore     put back what onyx moved to the trash
  Quit

↑↓/jk move  ·  Enter run  ·  q quit
```

## Requirements

- **MN-01** A bare `onyx`, with stdin and stdout both terminals and no `--json`, opens the menu. Otherwise a bare `onyx` is `onyx scan`, as before. This replaces BN-02's "bare `onyx` run" with "the menu".
- **MN-02** The menu is drawn full screen, laid out as LK-08 says, with onyx's terminal code: raw mode, the alternate screen, redrawn to fit, and the terminal always restored (AN-15, AN-16). `j`/`k` and the arrow keys move, Enter runs, `q`, Esc and Ctrl-C quit with exit 0.
- **MN-03** Running an entry leaves the full screen first, then runs exactly `onyx <command>` with the global flags the menu was started with (`--dry-run`, `--live`, `--yes`), through the same code as the command line: the same preview, dry run and question. `Uninstall` first asks for the app's name on a normal line; an empty name goes back to the menu, and a bad one gets UN-01's error. `Overview` opens the list of 024 (OV-05). `Clean` is `clean --pick` (CN-14). `Analyze` opens the browser on `~`; `Status` opens `status --watch`.
- **MN-04** After a command that isn't shown inside the menu (MN-06) ends, onyx prints its exit code if it wasn't 0 and waits for Enter, then shows the menu again. The menu's own exit code is 0.
- **MN-05** The menu itself changes nothing and runs nothing until Enter.
- **MN-06** `Scan`, `Clean`, `Purge`, `Installers` and `Restore` show their reports inside the menu: a full-screen page that scrolls (arrows, `j`/`k`, Page Up/Down, Space, `g`/`G`), wraps long lines, and says which lines are on screen when they don't all fit. Enter, `q`, Esc or Ctrl-C goes back to the menu. The page has what the command would print on stdout and stderr, errors and a non-zero exit code included. `Analyze`, `Status` and `History` have screens of their own, and leaving one goes straight back to the menu unless it failed. `Uninstall`, `System` and `Optimize` run on the normal screen, because `sudo` and the package managers ask there.
- **MN-07** Such a command's question is asked under its preview, on the same page, and stays on screen while the preview scrolls. Only `y`, typed alone, is a yes; `n`, Enter, `q`, Esc and Ctrl-C are no, and go back to the menu with nothing changed. With `confirm = "fingerprint"` (022), Enter leaves the page for the sensor on the normal screen, as FP-03 describes.
- **MN-08** While a command measures or cleans, the normal screen is back, showing what runs (LK-06), so Ctrl-C stops it as it does outside the menu. After a live run the page shows the result. With `--yes`, the preview is printed there before anything changes (P-14), and is on the page above the result.

## Test strategy

- Unit tests: the key decoder (arrows, `j`/`k`, Enter, `q`, Esc, Ctrl-C), moving past the ends, and each entry's argument list (`scan`, `clean`, … `analyze ~`, `status --watch`) with the global flags passed on.
- MN-06, MN-07: the page is a pure function from text, size and scroll to lines; pty tests answer `y` and Enter to `Clean`'s question and check what was removed.
- Smoke tests: piped bare `onyx` is still a scan with no menu (MN-01); a pty bare `onyx` shows the menu and `q` restores the terminal; in a temp home, picking `Clean` with `--dry-run` shows clean's preview and changes nothing (P-05); picking `Uninstall` with an empty name goes back.

## Decisions

- **Commands run in onyx itself**, through the same parse and dispatch as the command line, so the menu can't drift from what the flags do.
- **No options in the menu.** Every option has a safe default; a menu of options would be a second interface to keep correct. What to clean isn't an option but the user's choice, so it has its list, which is `clean`'s own (CN-14).
- **Status runs live**; a snapshot would vanish behind the "press Enter" line.
- **No full screen while working** (MN-08). There, Ctrl-C is only a byte, and catching the signal instead would need a new dependency; being able to stop a deletion matters more than one continuous screen.
