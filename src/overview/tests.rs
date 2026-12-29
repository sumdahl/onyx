//! Tests for the overview's lines (OV-02, OV-03, OV-05).

use super::*;

#[test]
fn ov_02_ov_03_the_notes_fit_80_columns() {
    let line = |id: Kind, bytes, note: &str| Line {
        id,
        bytes,
        in_use: 0,
        command: id.command(),
        note: Some(note.to_owned()),
    };
    let overview = Overview {
        total: 1023 << 30,
        partial: false,
        lines: vec![
            line(Kind::Caches, 1023 << 30, "+1023.9 GiB in use"),
            line(Kind::Installers, 5, "(to trash)"),
            line(Kind::Builds, 0, "set purge_paths first"),
        ],
    };
    let list = overview.screen(1, 80, Colour::Off).join("\n");
    assert!(list.contains("❯ Old installers"), "{list}");
    let report = overview.to_string();
    for text in [&list, &report] {
        for note in ["+1023.9 GiB in use", "(to trash)", "set purge_paths first"] {
            assert!(text.contains(note), "{text}");
        }
    }
    for line in report.lines() {
        assert_eq!(style::cut(line, 80), line, "too wide");
    }
    assert!(report.contains("onyx installer"), "{report}");
}
