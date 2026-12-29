# 027: Copy

- **Status:** Implemented
- **Prefix:** CP

## Context

A path or a command seen in onyx is often needed in another program. `c` copies it (#111). `y` isn't used, because it means yes to a deletion.

## Requirements

- **CP-01** `c` hands the text to the terminal with the OSC 52 escape, so it needs no other program and works over SSH. The terminal doesn't say whether it took it, so onyx says "Sent to the clipboard.", in place of the keys, until the next key.
- **CP-02** Text with control characters isn't copied, as a pasted newline can run a command. Nor is a name that isn't valid UTF-8, as the copy would name something else. The screen says so.
- **CP-03** The words of a command are quoted for the shell where they must be. A path is copied as it is.

Where: `analyze` (AN-26) and `history` (HI-11). `optimize` has no screen of its own, so it prints the whole command for each failed unit (OP-16).

## Test strategy

Pure functions for the encoding, the check and the quoting; the browsers' tests for the key; one pty test for the bytes sent.

## Decisions

- **No fallback to `wl-copy` or `xclip`.** Most current terminals take OSC 52; in tmux it needs `set-clipboard on`.
