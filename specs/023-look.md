# 023: Colour and layout

Status: Accepted
Prefix: LK

## Goal

onyx's output is easy to take in at a glance: the big numbers stand out, the details step back, and every screen looks like part of the same program.

## Non-goals

- Themes or a colour setting. onyx uses the terminal's own 16 colours, so it follows the terminal's theme.
- A terminal library (012 Decisions).
- Changing `--json`.

## Requirements

- **LK-01** Reports are coloured only when stdout is a terminal, `NO_COLOR` is unset or empty, and `TERM` isn't `dumb`. Otherwise they contain no escape code. Questions follow the same rule for stderr.
- **LK-02** Colour never carries meaning alone. Whatever it shows is also in the text or a mark (`✓`, `✗`, `!`, `❯`).
- **LK-03** One set of tones everywhere: headings bold cyan, large sizes (1 GiB and up) bold yellow, success green, warnings yellow, failures red, details dim.
- **LK-04** On a coloured terminal, sizes in `scan` and in a preview get a bar showing their share of the largest one; `status` shows bars for memory, swap and disks, green, then yellow from 75 % and red from 90 %.
- **LK-05** A rule's line is its name, its size and at most a short note. Cleanup commands are listed in full below the rules, under `Runs these commands`, so long ones don't wrap the table.
- **LK-06** A cleanup tool's own output is shown only when the tool fails. While it runs, onyx names the command.
- **LK-07** The result marks each rule `✓` or `✗`, and ends with the total freed and the names of the rules that weren't finished.
- **LK-08** The menu groups its entries, highlights the chosen one, and shows how full the home folder's disk is. A short terminal loses the gaps first, then the banner, then the disk; no line is wider than the terminal.

## Test strategy

- Unit tests: the plain and coloured form of each report, cutting coloured text to a width, and the menu at several sizes.
- The existing pty tests run the coloured form; the piped ones check there's no escape code.
