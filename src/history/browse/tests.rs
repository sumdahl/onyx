//! Tests for the history screen (HI-08 to HI-10).

use super::super::parse;
use super::*;

const LOG: &str = r#"{"time":"2026-10-29T08:00:00Z","mode":"trash","path":"/h/Downloads/a.iso","bytes":4096,"outcome":"trashed"}
{"time":"2026-10-30T10:00:00Z","command":["/usr/bin/sudo","--","/usr/bin/paccache","-rk2"],"exit":0,"bytes":1048576}
{"time":"2026-10-30T10:00:05Z","command":["/usr/bin/sudo","--","/usr/bin/fstrim","--all"],"exit":1,"bytes":0}
{"time":"2026-10-30T11:00:00Z","command":["npm","cache","clean"],"exit":0,"bytes":0}
{"time":"2026-10-30T12:00:00Z","mode":"trash","path":"/h/Downloads/a.iso","bytes":4096,"outcome":"restored"}
"#;

fn browser(log: &str) -> Browser {
    Browser::new(parse(log).select(None, None), "/h".into(), TimeZone::UTC)
}

#[test]
fn hi_08_entries_are_grouped_by_day_with_short_names() {
    let lines = browser(LOG).lines(80, 24, Colour::Off);
    let at = |what: &str| {
        lines
            .iter()
            .position(|line| line.contains(what))
            .unwrap_or_else(|| panic!("no {what:?} in {lines:#?}"))
    };
    assert_eq!(lines.len(), 24);
    assert!(
        lines[0].contains("1.0 MiB freed  ·  5 entries"),
        "{lines:#?}"
    );
    // What was restored freed nothing.
    assert!(at("Friday, 30 October 2026  1.0 MiB freed") < at("Pacman cache, old versions"));
    assert!(at("npm cache clean") < at("TRIM"), "newest first");
    assert!(at("Pacman cache, old versions") < at("Thursday, 29 October 2026"));
    assert!(lines[at("TRIM")].contains("10:00") && lines[at("TRIM")].contains("failed, exit 1"));
    let same_minute = &lines[at("Pacman cache, old versions")];
    assert!(!same_minute.contains("10:00"), "said once: {same_minute}");
    assert!(lines[at("to trash")].contains("~/Downloads/a.iso"));
    assert!(lines[at("restored")].contains('❯'), "the newest is chosen");
    assert!(!lines.concat().contains("sudo"), "{lines:#?}");
}

#[test]
fn hi_09_enter_shows_the_whole_entry_and_enter_goes_back() {
    let mut browser = browser(LOG);
    for _ in 0..3 {
        browser.press(Key::Down);
    }
    browser.press(Key::Open);
    let text = browser.lines(80, 24, Colour::Off).join("\n");
    assert!(
        text.contains("/usr/bin/sudo -- /usr/bin/paccache -rk2"),
        "{text}"
    );
    assert!(
        text.contains("10:00:00") && text.contains("1.0 MiB"),
        "{text}"
    );
    assert_eq!(browser.press(Key::Quit), Effect::Redraw, "back, not out");
    assert_eq!(browser.press(Key::Quit), Effect::Quit);
}

#[test]
fn hi_10_it_scrolls_and_fits() {
    let log: String = (0..60)
        .map(|n| {
            format!(
                "{{\"time\":\"2026-10-{:02}T08:{n:02}:00Z\",\"mode\":\"trash\",\"path\":\"/h/{}{n}\",\"bytes\":1,\"outcome\":\"trashed\"}}\n",
                n / 10 + 1,
                "long".repeat(30)
            )
        })
        .collect();
    let mut browser = browser(&log);
    for key in [Key::Down, Key::PageDown, Key::Last, Key::PageUp, Key::First] {
        browser.press(key);
        for (width, height) in [(80, 24), (30, 8), (20, 5)] {
            let lines = browser.lines(width, height, Colour::On);
            assert!(lines.len() <= height, "{lines:#?}");
            assert!(lines.iter().any(|line| line.contains('❯')), "{lines:#?}");
            for line in &lines {
                assert_eq!(&style::cut(line, width), line, "too wide");
            }
        }
    }
    let lines = browser.lines(80, 24, Colour::Off);
    assert!(
        lines[2].contains("October 2026"),
        "the day is back: {lines:#?}"
    );
}

#[test]
fn hi_08_an_empty_history_says_so() {
    let mut browser = browser("");
    assert_eq!(browser.press(Key::Open), Effect::Redraw);
    let text = browser.lines(80, 24, Colour::Off).join("\n");
    assert!(text.contains("Nothing yet."), "{text}");
}

#[test]
fn hi_11_c_copies_the_path_or_the_whole_command() {
    let mut browser = browser(LOG);
    let copy = |text: &str| Effect::Copy(text.to_owned());
    assert_eq!(browser.press(Key::Copy), copy("/h/Downloads/a.iso"));
    browser.press(Key::Down);
    browser.press(Key::Open);
    assert_eq!(browser.press(Key::Copy), copy("npm cache clean"));
    let text = browser.lines(80, 24, Colour::Off).join("\n");
    assert!(text.contains("Sent to the clipboard."), "{text}");
    assert!(
        text.contains("npm cache clean"),
        "still on the details: {text}"
    );
}
