//! What a screen says besides its letters, read with the real library.
use std::path::Path;
use togle_native_ghostty::Terminal;
use togle_session::{CursorShape, Wheel};

/// None without the library of a build.
fn terminal() -> Option<Terminal> {
    let library = std::env::var_os("TOGLE_GHOSTTY_VT")?;
    Some(unsafe { Terminal::load(Path::new(&library), 30, 4) }.unwrap())
}

#[test]
fn the_wheel_belongs_to_the_program_that_asked_for_it() {
    let Some(mut terminal) = terminal() else {
        return;
    };
    for (written, wheel) in [
        ("one\r\ntwo\r\n", Wheel::History),
        // An editor fills the screen and has the arrow keys in either form.
        ("\x1b[?1049h", Wheel::Arrows),
        ("\x1b[?1h", Wheel::Keypad),
        // It asks for the mouse, first in bytes and then in digits.
        ("\x1b[?1000h", Wheel::MouseBytes),
        ("\x1b[?1006h", Wheel::Mouse),
        ("\x1b[?1000l", Wheel::Keypad),
        ("\x1b[?1l", Wheel::Arrows),
        // It leaves the wheel alone.
        ("\x1b[?1007l", Wheel::History),
        ("\x1b[?1007h", Wheel::Arrows),
        // It ends. A program between the lines can ask for the mouse too.
        ("\x1b[?1049l", Wheel::History),
        ("\x1b[?1002h", Wheel::Mouse),
        ("\x1b[?1002l\x1b[?1003h", Wheel::Mouse),
        ("\x1b[?1003l", Wheel::History),
    ] {
        terminal.write(written.as_bytes());
        assert_eq!(terminal.wheel().unwrap(), wheel, "after {written:?}");
        assert_eq!(terminal.screen().unwrap().1.wheel, wheel);
    }
}

#[test]
fn the_cursor_has_the_shape_that_the_program_chose() {
    let Some(mut terminal) = terminal() else {
        return;
    };
    for (written, shape) in [
        ("", CursorShape::Block),
        ("\x1b[5 q", CursorShape::Bar),
        ("\x1b[4 q", CursorShape::Underline),
        ("\x1b[2 q", CursorShape::Block),
        ("\x1b[6 q", CursorShape::Bar),
        ("\x1b[0 q", CursorShape::Block),
    ] {
        terminal.write(written.as_bytes());
        let (_, view) = terminal.screen().unwrap();
        assert_eq!(view.cursor, shape, "after {written:?}");
    }
}
