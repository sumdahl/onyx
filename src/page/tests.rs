//! Tests for the page's scrolling, footer and answers (MN-06, MN-07).

use super::*;

fn view(count: usize, question: &'static str) -> View<'static> {
    View {
        text: (1..=count).map(|n| format!("line {n}\n")).collect(),
        question,
        hint: "Enter back",
        top: 0,
    }
}

#[test]
fn mn_06_a_long_page_scrolls_and_stops_at_its_ends() {
    let mut view = view(50, "");
    let first = view.lines(80, 12, Colour::Off);
    assert_eq!(first.len(), 12);
    assert_eq!(first[0], "line 1");
    assert!(first[11].contains("1-10 of 50"), "{first:?}");

    view.scroll(Key::Up, 12);
    assert_eq!(view.lines(80, 12, Colour::Off)[0], "line 1");
    view.scroll(Key::Down, 12);
    view.scroll(Key::PageDown, 12);
    assert_eq!(view.lines(80, 12, Colour::Off)[0], "line 12");
    view.scroll(Key::Last, 12);
    view.scroll(Key::Down, 12);
    let last = view.lines(80, 12, Colour::Off);
    assert_eq!(last[9], "line 50");
    assert!(last[11].contains("41-50 of 50"), "{last:?}");
}

#[test]
fn mn_06_a_short_page_has_no_scroll_hint_and_long_lines_wrap() {
    let mut view = view(1, "");
    view.text = "abcdefgh".to_owned();
    assert_eq!(
        view.lines(5, 10, Colour::Off),
        ["abcde", "fgh", "", "Enter"]
    );
}

#[test]
fn mn_07_the_question_stays_on_screen_however_long_the_page_is() {
    let lines = view(50, "Clean all of the above?").lines(80, 12, Colour::Off);
    assert_eq!(lines.len(), 12);
    assert_eq!(lines[10], "Clean all of the above?");
}

#[test]
fn mn_07_only_a_key_typed_alone_answers() {
    assert_eq!(typed(b"y"), Some(Typed::Other(b'y')));
    assert_eq!(typed(b"\r"), Some(Typed::Enter));
    assert_eq!(typed(b"\x1b"), Some(Typed::Leave));
    assert_eq!(typed(b"yes\r"), None, "pasted");
    assert_eq!(typed(b"\x1b[B"), None, "an arrow");
    assert_eq!(typed(b""), None);
}
