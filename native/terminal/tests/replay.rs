use std::path::{Path, PathBuf};
use togle_native_terminal::{Recording, Rgb, Terminal};

fn engine() -> PathBuf {
    std::env::var_os("TOGLE_GHOSTTY_VT")
        .expect("Set TOGLE_GHOSTTY_VT to the trusted libghostty-vt 1.1.0 library")
        .into()
}

#[test]
#[ignore = "requires the platform libghostty-vt 1.1.0 library"]
fn renders_all_recorded_terminal_paths() {
    let library = engine();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../mobile/modules/terminal/recordings/terminal");
    let mut paths = 0;
    for entry in std::fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|value| value.to_str()) != Some("json") {
            continue;
        }
        let recording = Recording::open(&path).unwrap();
        let outcomes = if recording.answers.is_empty() {
            vec![None]
        } else {
            recording
                .answers
                .keys()
                .map(|answer| Some(answer.as_str()))
                .collect()
        };
        for outcome in outcomes {
            let mut terminal =
                unsafe { Terminal::load(&library, recording.cols, recording.rows).unwrap() };
            recording.replay(&mut terminal, outcome).unwrap();
            let frame = terminal.frame().unwrap();
            assert_eq!(frame.rows.len(), recording.rows as usize, "{path:?}");
            assert!(
                frame
                    .rows
                    .iter()
                    .all(|row| row.len() == recording.cols as usize),
                "{path:?}"
            );
            assert!(
                frame
                    .rows
                    .iter()
                    .flatten()
                    .any(|cell| !cell.text.trim().is_empty()),
                "{path:?}"
            );
            paths += 1;
        }
    }
    assert_eq!(paths, 12);
}

#[test]
#[ignore = "requires the platform libghostty-vt 1.1.0 library"]
fn reads_colors_cursor_and_unicode_from_the_engine() {
    let mut terminal = unsafe { Terminal::load(&engine(), 40, 5).unwrap() };
    terminal.write("\x1b[38;2;255;128;0mA界e\u{0301}\x1b[0m".as_bytes());
    let frame = terminal.frame().unwrap();
    let first = &frame.rows[0];
    assert_eq!(first[0].text, "A");
    assert_eq!(first[0].foreground, Rgb(255, 128, 0));
    assert_eq!(first[1].text, "界");
    assert!(first[2].text.is_empty());
    assert_eq!(first[3].text, "e\u{0301}");
    assert_eq!(frame.cursor, Some((4, 0)));
    terminal.enable_replies().unwrap();
    terminal.write(b"\x1b[6n");
    assert_eq!(terminal.take_replies(), b"\x1b[1;5R");
    assert!(terminal.take_replies().is_empty());
}
