//! Tests for the reminder's files and threshold (RM-01, RM-03, RM-06).

use super::*;

#[test]
fn rm_01_it_is_due_at_the_threshold() {
    let check = |used_percent| Check {
        used_percent,
        free: 5 << 30,
        at: 90,
    };
    assert!(!check(89).is_due());
    assert!(check(90).is_due() && check(100).is_due());
    assert_eq!(
        check(91).text(),
        "Your home disk is 91% full, with 5.0 GiB free."
    );
}

#[test]
fn rm_03_the_service_runs_this_onyx_with_its_path_quoted() {
    let units = Units::new(Path::new("/c"));
    let [(service, text), (timer, schedule)] = units.files("/h/my \"100%\" $x/onyx", 85);
    assert_eq!(service, Path::new("/c/systemd/user/onyx-remind.service"));
    assert_eq!(timer, Path::new("/c/systemd/user/onyx-remind.timer"));
    let line = r#"ExecStart="/h/my \"100%%\" $$x/onyx" remind --live --at 85"#;
    assert!(text.lines().any(|l| l == line), "{text}");
    assert!(schedule.contains("OnCalendar=daily\nPersistent=true\n"));
}

#[test]
fn rm_06_only_a_file_with_the_marker_is_onyxs() {
    let dir = tempfile::TempDir::new().unwrap();
    let units = Units::new(dir.path());
    assert!(units.foreign().is_none() && units.installed().is_empty());
    units.write("/onyx", 90).unwrap();
    assert!(units.foreign().is_none());
    assert_eq!(units.installed().len(), 2);

    fs::write(&units.timer, "[Timer]\n").unwrap();
    assert_eq!(units.foreign(), Some(units.timer.as_path()));
    assert_eq!(units.installed(), std::slice::from_ref(&units.service));

    // A symlink isn't onyx's, even to a file that is.
    let other = Units::new(&dir.path().join("other"));
    fs::create_dir_all(other.service.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&units.service, &other.service).unwrap();
    assert_eq!(other.foreign(), Some(other.service.as_path()));
}
