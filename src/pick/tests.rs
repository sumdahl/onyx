//! Tests for the checklist's ticks, keys and screen (CN-15, CN-16).

use super::*;

fn row(id: &str, bytes: u64, opt_in: bool, state: State) -> Row<RuleId> {
    Row {
        id: RuleId::try_from(id.to_owned()).unwrap(),
        name: format!("{id} cache"),
        bytes,
        note: if opt_in {
            "may hold things you can't get back"
        } else {
            ""
        }
        .to_owned(),
        opt_in,
        state,
    }
}

fn picker() -> Picker<RuleId> {
    let mut rows = vec![
        row("maven", 20, true, State::Unticked),
        row("bun", 30, false, State::Ticked),
        row(
            "brave",
            40,
            false,
            State::Blocked("close brave first".to_owned()),
        ),
        row("go", 10, false, State::Ticked),
    ];
    largest_first(&mut rows);
    Picker::new("Choose what to clean", rows)
}

fn ticked(picker: &Picker<RuleId>) -> Vec<String> {
    picker.ticked().map(|row| row.id.to_string()).collect()
}

#[test]
fn cn_15_a_rule_in_use_cant_be_ticked() {
    let mut picker = picker();
    assert_eq!(picker.rows[0].id.to_string(), "brave", "largest first");
    picker.press(Key::Mark);
    picker.press(Key::All);
    picker.press(Key::All);
    assert_eq!(ticked(&picker), ["bun", "go"]);
}

#[test]
fn cn_15_all_never_ticks_an_opt_in_rule() {
    let mut picker = picker();
    picker.press(Key::All);
    assert!(
        ticked(&picker).is_empty(),
        "all were ticked, so none are now"
    );
    assert_eq!(
        picker.press(Key::Open),
        Effect::Redraw,
        "nothing to preview"
    );
    picker.press(Key::All);
    assert_eq!(ticked(&picker), ["bun", "go"]);
    picker.press(Key::Down);
    picker.press(Key::Down);
    picker.press(Key::Mark);
    assert_eq!(ticked(&picker), ["bun", "maven", "go"], "by hand it can be");
    assert_eq!(picker.press(Key::Open), Effect::Done);
}

#[test]
fn cn_16_checking_again_keeps_the_ticks_and_frees_a_closed_program() {
    let mut picker = picker();
    picker.press(Key::Down);
    picker.press(Key::Mark);
    assert_eq!(picker.press(Key::Refresh), Effect::Reload);
    picker.reload(vec![
        row("brave", 40, false, State::Ticked),
        row("bun", 30, false, State::Ticked),
        row("go", 10, false, State::Blocked("close go first".to_owned())),
    ]);
    assert_eq!(
        ticked(&picker),
        ["brave"],
        "bun stays unticked, go is in use"
    );
}

#[test]
fn cn_15_the_screen_fits_and_says_why() {
    let mut picker = picker();
    let text = picker.lines(100, 24, Colour::Off).join("\n");
    assert!(text.contains("❯  –  brave cache"), "{text}");
    assert!(text.contains("close brave first"), "{text}");
    assert!(text.contains("[ ] maven cache"), "{text}");
    assert!(
        text.contains("may hold things you can't get back"),
        "{text}"
    );
    assert!(text.contains("2 selected  ·  40 B"), "{text}");
    assert!(!text.contains('\x1b'), "LK-01");

    picker.press(Key::Last);
    let small = picker.lines(30, 7, Colour::On);
    assert!(small.len() <= 7, "{small:?}");
    assert!(
        small.iter().any(|line| line.contains("go cache")),
        "{small:?}"
    );
    for line in &small {
        assert_eq!(&style::cut(line, 30), line, "too wide");
    }
}

#[test]
fn cn_18_only_choices_are_remembered_and_the_rest_is_kept() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("onyx/unticked.json");
    assert!(memory::load(&file).is_empty(), "no file yet");

    let mut picker = picker();
    picker.press(Key::Down);
    picker.press(Key::Mark);
    memory::save(&file, &picker.picked()).unwrap();
    let saved: Vec<String> = memory::load(&file).into_iter().collect();
    assert_eq!(saved, ["bun"], "not maven (opt-in) or brave (in use)");

    std::fs::write(&file, r#"["brave","bun"]"#).unwrap();
    picker.press(Key::Mark);
    memory::save(&file, &picker.picked()).unwrap();
    let saved: Vec<String> = memory::load(&file).into_iter().collect();
    assert_eq!(
        saved,
        ["brave"],
        "bun was ticked again; brave wasn't offered"
    );

    std::fs::write(&file, "not json").unwrap();
    assert!(memory::load(&file).is_empty());
}
