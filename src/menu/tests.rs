//! Tests for the menu's keys, moves, entries and screen (MN-02, MN-03).

use super::*;

#[test]
fn mn_02_keys_are_arrows_jk_enter_and_quit() {
    assert_eq!(
        keys(b"jk\x1b[B\x1b[A\x1bOB\r\nq\x03"),
        [
            Key::Down,
            Key::Up,
            Key::Down,
            Key::Up,
            Key::Down,
            Key::Run,
            Key::Run,
            Key::Quit,
            Key::Quit
        ]
    );
    assert_eq!(keys(b"\x1b"), [Key::Quit], "a lone Esc");
    assert!(
        keys(b"\x1b[Zx").is_empty(),
        "unknown sequences and keys do nothing"
    );
}

#[test]
fn mn_02_moves_stop_at_the_ends() {
    assert_eq!(step(0, Key::Up), 0);
    assert_eq!(step(0, Key::Down), 1);
    let last = Entry::ALL.len() - 1;
    assert_eq!(step(last, Key::Down), last);
    assert_eq!(Entry::ALL[last], Entry::Quit);
}

#[test]
fn mn_03_each_entry_runs_its_own_command() {
    let args: Vec<&[&str]> = Entry::ALL.iter().map(|entry| entry.args()).collect();
    assert_eq!(
        args,
        [
            &["overview"][..],
            &["scan"],
            &["clean", "--pick"],
            &["purge"],
            &["installer"],
            &["uninstall"],
            &["analyze"],
            &["status", "--watch"],
            &["system"],
            &["optimize"],
            &["history"],
            &["restore"],
            &[],
        ]
    );
}

#[test]
fn mn_02_lk_08_the_screen_fits_and_marks_the_choice() {
    let view = |colour| View {
        banner: &["ART", "tagline"],
        disk: Some(Disk { used: 82, free: 18 }),
        selected: 2,
        colour,
    };
    let row = |lines: &[String], what: &str| lines.iter().position(|l| l.contains(what)).unwrap();

    let tall = view(Colour::Off).lines(80, 30);
    assert_eq!(tall[0], "ART");
    assert!(
        tall[row(&tall, "Home disk")].contains("82% used"),
        "{tall:?}"
    );
    assert!(
        tall[row(&tall, "Clean")].starts_with("  ❯ Clean"),
        "{tall:?}"
    );
    assert!(tall[row(&tall, "Scan")].starts_with("    Scan"), "{tall:?}");
    assert_eq!(tall[row(&tall, "Analyze") - 1], "", "a gap between groups");
    assert!(tall.last().unwrap().contains("Enter run"));
    assert!(!tall.concat().contains('\x1b'), "LK-01");

    let shorter = view(Colour::Off).lines(80, 20);
    assert_eq!(shorter[0], "ART", "the gaps go first");
    assert!(shorter.len() <= 20, "{shorter:?}");
    let small = view(Colour::On).lines(30, 17);
    assert!(
        !small.concat().contains("ART"),
        "then the banner: {small:?}"
    );
    assert!(small.len() <= 17, "{small:?}");
    let tiny = view(Colour::Off).lines(30, 15);
    assert!(!tiny.concat().contains("Home disk"), "then the disk");
    assert!(tiny.len() <= 15, "{tiny:?}");
    for line in &small {
        assert_eq!(&style::cut(line, 30), line, "too wide");
    }
}
