//! Tests for specs/023-look.md's shared pieces.

use super::*;

#[test]
fn lk_01_plain_text_has_no_escape_codes() {
    assert_eq!(Colour::Off.paint(Tone::Bad, "x"), "x");
    assert_eq!(Colour::Off.bar(Tone::Good, 1, 2, 4), "━━──");
    assert_eq!(Colour::On.paint(Tone::Bad, "x"), "\x1b[31mx\x1b[0m");
}

#[test]
fn lk_04_bars_fill_to_the_nearest_step_and_never_overflow() {
    assert_eq!(filled(0, 0, 10), 0);
    assert_eq!(filled(1, 100, 10), 0);
    assert_eq!(filled(55, 100, 10), 6);
    assert_eq!(filled(200, 100, 10), 10);
    assert_eq!(filled(u64::MAX, u64::MAX, 10), 10);
}

#[test]
fn lk_08_coloured_text_is_cut_by_what_shows() {
    assert_eq!(cut("abcdef", 3), "abc");
    assert_eq!(cut("abc", 3), "abc");
    assert_eq!(cut("\x1b[31mabcdef\x1b[0m", 3), "\x1b[31mabc\x1b[0m");
    assert_eq!(cut("\x1b[31mabc\x1b[0m", 3), "\x1b[31mabc\x1b[0m");
}

#[test]
fn mn_06_wrapping_keeps_colours_and_drops_other_control_codes() {
    assert_eq!(wrap("abcdef\n\ngh", 4), ["abcd", "ef", "", "gh"]);
    assert_eq!(
        wrap("\x1b[32mabcd\x1b[0m", 4),
        ["\x1b[32mabcd\x1b[0m"],
        "codes have no width"
    );
    assert_eq!(wrap("a\x1b[2Jb\x07\r\tc", 20), ["ab c"]);
}

#[test]
fn an_16_long_names_are_shortened_in_the_middle() {
    assert_eq!(shorten("abcdefghij", 7), "abc…hij");
    assert_eq!(shorten("abc", 7), "abc");
    assert_eq!(shorten("abcdef", 1), "…");
    assert_eq!(shorten("abcdef", 0), "");
}
