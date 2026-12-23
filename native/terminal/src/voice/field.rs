//! How dictated words get into the field that has the cursor, in any app. The
//! rules are the ones of `docs/dictation-insertion.md`: only into the field
//! that was there when the person spoke, one line in a terminal, never Enter,
//! never a second try, and the clipboard as it was.
use std::path::Path;
use std::time::Duration;

/// The window in front.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Front {
    pub window: usize,
    pub class: String,
    /// The program's name without its ending.
    pub app: String,
    /// It runs as administrator and Togle does not. Windows drops the keys
    /// and pastes sent to it and says nothing.
    pub above: bool,
    /// One of Togle's own windows.
    pub own: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A text box.
    Edit,
    /// A page or an editor.
    Document,
    /// Something to press or choose.
    Control,
    #[cfg_attr(not(windows), allow(dead_code))]
    Other,
}

/// What a field says about its own words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Value {
    pub text: String,
    pub read_only: bool,
}

/// Where the cursor stands, in UTF-16 units as Windows counts them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Caret {
    pub start: usize,
    pub length: usize,
    /// The words right behind it.
    pub before: String,
}

/// The element with the keyboard. Each question may cost a trip to the other
/// app, so nothing is asked before it matters.
pub trait Element {
    /// The same for as long as the element lives.
    fn id(&self) -> String;
    fn app(&self) -> String;
    fn class(&self) -> String;
    fn role(&self) -> Role;
    fn password(&self) -> bool;
    fn enabled(&self) -> bool;
    fn focused(&self) -> bool;
    fn value(&self) -> Option<Value>;
    /// Whether the text can be read at all, and if so whether it says that it
    /// can't be changed.
    fn text(&self) -> Option<Option<bool>>;
    /// The whole text when the field has no value of its own.
    fn words(&self) -> String;
    /// None when nothing or several things are selected.
    fn caret(&self) -> Option<Caret>;
    /// The selection of an old Windows text box.
    fn plain_caret(&self) -> Option<Caret>;
}

/// The clipboard, saved so that it can be given back.
pub trait Lease {
    fn publish(&mut self, text: &str) -> Result<(), String>;
    fn publish_picture(&mut self, file: &Path) -> Result<(), String>;
    /// Gives back what was there, unless someone copied something since.
    fn give_back(&mut self) -> Result<(), String>;
}

/// The other apps on this computer.
pub trait Desk {
    fn front(&self) -> Option<Front>;
    fn focused(&self) -> Option<Box<dyn Element>>;
    /// Ctrl, Alt, Shift or the Windows key is down.
    fn modifiers(&self) -> bool;
    /// Types the characters themselves, not keys of the keyboard.
    fn type_text(&self, text: &str) -> bool;
    fn paste(&self) -> bool;
    fn save_clipboard(&self) -> Result<Box<dyn Lease>, String>;
    /// Copies for the person, and leaves it there.
    fn copy(&self, text: &str, picture: Option<&Path>) -> bool;
    /// Changes with everything that is copied.
    fn clipboard_number(&self) -> u32;
    fn clipboard_text(&self) -> Option<String>;
    /// A paste pressed now would go somewhere.
    fn takes_paste(&self) -> bool;
    fn wait(&self, time: Duration);
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    /// It takes keys, but its text can't be read reliably.
    Keys(Option<Caret>),
    Text(String, Caret),
}

/// The field the person was in, as it looked then.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    window: usize,
    element: String,
    kind: Kind,
    pub app: String,
    /// A line break would press Enter there.
    pub terminal: bool,
}

/// Where a dictation goes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Target {
    /// The app, as the person knows it.
    pub label: String,
    /// The field, when Togle can type into it.
    pub field: Option<Field>,
    /// Togle's own window. It knows its fields itself.
    pub own: bool,
    /// Why nothing can be typed there.
    pub reason: Option<String>,
    /// The words are copied right away, for this reason.
    pub copy: Option<String>,
    pub terminal: bool,
}

pub const UNAVAILABLE: &str =
    "Automatic insertion is unavailable. Your text will be ready to copy.";
pub const NOT_A_FIELD: &str = "Focus an editable text field before dictating.";
const READ_ONLY: &str = "This text box is read-only.";
pub const MOVED: &str =
    "Togle couldn't type it because the cursor moved. Copy it, then paste with Ctrl+V.";
pub const UNSURE: &str =
    "Could not confirm insertion. Check your text box before copying to avoid duplicate text.";
const ADMIN: &str = "that window runs as administrator, so Togle can't type there.";

/// The text of a field is read up to this length.
const MOST: usize = 200_000;

impl Target {
    /// Nothing is known about the field.
    pub fn unknown(reason: &str) -> Self {
        Self {
            label: "Your text box".into(),
            reason: Some(reason.into()),
            ..Self::default()
        }
    }
}

fn terminal_class(class: &str) -> bool {
    matches!(
        class,
        "ConsoleWindowClass" | "CASCADIA_HOSTING_WINDOW_CLASS"
    )
}

fn terminal_app(app: &str) -> bool {
    const APPS: [&str; 10] = [
        "WindowsTerminal",
        "OpenConsole",
        "conhost",
        "cmd",
        "powershell",
        "pwsh",
        "wezterm-gui",
        "mintty",
        "alacritty",
        "ghostty",
    ];
    APPS.iter().any(|name| name.eq_ignore_ascii_case(app))
}

/// Notes the field with the cursor.
pub fn note(desk: &dyn Desk, picture: bool) -> Target {
    let Some(front) = desk.front() else {
        return Target::unknown("Choose a text box on your desktop first.");
    };
    if front.own {
        return Target {
            label: "Togle".into(),
            own: true,
            ..Target::default()
        };
    }
    if front.above {
        return Target {
            terminal: terminal_class(&front.class) || terminal_app(&front.app),
            label: if front.app.is_empty() {
                "That window".into()
            } else {
                front.app
            },
            copy: Some(ADMIN.into()),
            ..Target::default()
        };
    }
    match read(desk, picture) {
        Ok(field) => Target {
            label: field.app.clone(),
            terminal: field.terminal,
            field: Some(field),
            ..Target::default()
        },
        Err(reason) => Target::unknown(&reason),
    }
}

/// Reads the field that has the cursor now. An error says why it is none.
fn read(desk: &dyn Desk, picture: bool) -> Result<Field, String> {
    let front = desk
        .front()
        .filter(|front| !front.above)
        .ok_or("Choose a text box on your desktop first.")?;
    let window = front.window;
    let console = terminal_class(&front.class);
    let Some(element) = desk.focused() else {
        if !console {
            return Err("Choose an editable, non-password text box.".into());
        }
        return Ok(Field {
            window,
            element: "terminal".into(),
            kind: Kind::Keys(None),
            app: front.app,
            terminal: true,
        });
    };
    if element.password() || !element.enabled() {
        return Err("Choose an editable, non-password text box.".into());
    }
    let role = element.role();
    if picture && role == Role::Control {
        return Err("Focus a text field to insert the screenshot.".into());
    }
    let app = element.app();
    let class = element.class().to_lowercase();
    let mut field = Field {
        window,
        element: element.id(),
        kind: Kind::Keys(None),
        terminal: console
            || terminal_app(&app)
            || class.contains("xterm")
            || class.contains("terminal"),
        app,
    };
    if field.terminal {
        return Ok(field);
    }
    let value = element.value();
    if value.as_ref().is_some_and(|value| value.read_only) {
        return Err(READ_ONLY.into());
    }
    let (content, caret) = if let Some(locked) = element.text() {
        if locked == Some(true) {
            return Err(READ_ONLY.into());
        }
        let free = locked == Some(false);
        // Search and chat boxes can call themselves anything. A value that
        // can be written identifies them, their looks alone do not.
        let writable = value.is_some() || free && element.focused();
        if !writable && role != Role::Edit && role != Role::Document {
            return Err(NOT_A_FIELD.into());
        }
        // A rich editor takes keys while its value and cursor are unreliable.
        if role == Role::Document {
            if (value.is_some() || free) && element.focused() {
                return Ok(field);
            }
            return Err(NOT_A_FIELD.into());
        }
        let Some(caret) = element.caret() else {
            return Ok(field);
        };
        // A browser may give the label of an empty editor as its text. The
        // value is what is really in it.
        let content = value.map_or_else(|| element.words(), |value| value.text);
        (content, caret)
    } else if let Some((value, caret)) = value
        .clone()
        .filter(|_| class.contains("edit"))
        .zip(element.plain_caret())
    {
        (value.text, caret)
    } else if (role == Role::Edit || value.is_some()) && element.focused() {
        return Ok(field);
    } else {
        return Err(NOT_A_FIELD.into());
    };
    let length = content.encode_utf16().count();
    if length > MOST || caret.start + caret.length > length {
        field.kind = Kind::Keys(Some(caret));
        return Ok(field);
    }
    if desk.front().is_none_or(|now| now.window != window) {
        return Err("The focused app changed. Your text will be ready to copy.".into());
    }
    field.kind = Kind::Text(content, caret);
    Ok(field)
}

impl Field {
    /// The same field, and nothing in it changed.
    fn same(&self, now: &Self) -> bool {
        self.same_place(now)
            && match (&self.kind, &now.kind) {
                (Kind::Text(words, caret), Kind::Text(now, now_caret)) => {
                    let place = (caret.start, caret.length);
                    words == now && place == (now_caret.start, now_caret.length)
                }
                (Kind::Keys(None), Kind::Keys(_)) => true,
                (Kind::Keys(caret), Kind::Keys(now)) => caret == now,
                _ => false,
            }
    }

    fn same_place(&self, now: &Self) -> bool {
        let kinds = matches!(
            (&self.kind, &now.kind),
            (Kind::Keys(_), Kind::Keys(_)) | (Kind::Text(..), Kind::Text(..))
        );
        kinds && self.window == now.window && self.element == now.element
    }

    /// Whether `now` shows that `text` went in.
    fn took(&self, text: &str, now: &Self) -> bool {
        let (Kind::Text(before, caret), Kind::Text(after, now_caret)) = (&self.kind, &now.kind)
        else {
            return false;
        };
        let units: Vec<u16> = before.encode_utf16().collect();
        let expected = String::from_utf16_lossy(&units[..caret.start])
            + text
            + &String::from_utf16_lossy(&units[caret.start + caret.length..]);
        // An empty editor may show a line break that typing removes.
        let empty = matches!(before.as_str(), "\r\n" | "\n" | "\r")
            && after == text
            && now_caret.start == text.encode_utf16().count()
            && now_caret.length == 0;
        // Paragraphs come back with other line breaks than they went in.
        if empty || flat(after) == flat(&expected) {
            return true;
        }
        let moved = caret != now_caret;
        let typed = flat(text);
        let typed = typed.trim_matches('\n');
        moved
            && !typed.is_empty()
            && flat(&now_caret.before)
                .trim_end_matches('\n')
                .ends_with(typed)
    }
}

/// The same words with single line breaks of one kind.
fn flat(text: &str) -> String {
    let mut flat = String::with_capacity(text.len());
    for piece in text.replace("\r\n", "\n").replace('\r', "\n").chars() {
        if piece != '\n' || !flat.ends_with('\n') {
            flat.push(piece);
        }
    }
    flat
}

/// Words for a terminal: a line break there would press Enter.
pub fn one_line(text: &str) -> String {
    let lines: Vec<_> = text
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    lines.join(" ").replace('\t', " ").trim().to_owned()
}

fn unprintable(text: &str) -> bool {
    text.chars()
        .any(|sign| sign.is_ascii_control() && !matches!(sign, '\t' | '\n' | '\r'))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entered {
    /// They are in. The note says what else the person should know.
    Yes(Option<String>),
    /// They are not, or nobody can tell.
    No(String),
}

fn no(reason: impl Into<String>) -> Entered {
    Entered::No(reason.into())
}

/// A shortcut may still be down when the words are ready. Never types with
/// Ctrl, Alt or the Windows key down.
fn released(desk: &dyn Desk) -> bool {
    for _ in 0..40 {
        if !desk.modifiers() {
            return true;
        }
        desk.wait(Duration::from_millis(20));
    }
    !desk.modifiers()
}

/// Puts the words into the field once. `start` is asked right before the
/// first key: false means that nobody waits for this any more.
pub fn enter(desk: &dyn Desk, field: &Field, text: &str, start: &dyn Fn() -> bool) -> Entered {
    if text.is_empty() || text.encode_utf16().count() > togle_session::voice::MAX_TEXT {
        return no("This dictation is no longer ready to insert.");
    }
    if unprintable(text) {
        return no("This text contains unsupported control characters.");
    }
    let line = if field.terminal {
        one_line(text)
    } else {
        String::new()
    };
    if field.terminal && line.is_empty() {
        return no("This text cannot be typed into a terminal.");
    }
    if !released(desk) {
        return no("Release the shortcut keys. Your text is ready to copy.");
    }
    match read(desk, false) {
        Ok(now) if field.same(&now) => {}
        Ok(_) => return no(MOVED),
        Err(reason) => return no(reason),
    }
    if field.terminal {
        if desk
            .front()
            .is_none_or(|front| front.window != field.window)
        {
            return no("The focused app changed. Your text is ready to copy.");
        }
        if !start() {
            return no(UNAVAILABLE);
        }
        return if desk.type_text(&line) {
            Entered::Yes(None)
        } else {
            no("Text sent to the focused app. Check the result before retrying.")
        };
    }
    let mut lease = match desk.save_clipboard() {
        Ok(lease) => Some(lease),
        // Something on the clipboard can't be saved. One line of words can be
        // typed without touching it.
        Err(_) if !text.contains(['\r', '\n', '\t']) => None,
        Err(reason) => return no(reason),
    };
    let mut entered = deliver(desk, field, text, &mut lease, start);
    if let Some(lease) = &mut lease
        && lease.give_back().is_err()
        && matches!(entered, Entered::Yes(_))
    {
        entered = Entered::Yes(Some(
            "Text entered. The clipboard could not be restored.".into(),
        ));
    }
    entered
}

fn deliver(
    desk: &dyn Desk,
    field: &Field,
    text: &str,
    lease: &mut Option<Box<dyn Lease>>,
    start: &dyn Fn() -> bool,
) -> Entered {
    if let Some(lease) = lease
        && let Err(reason) = lease.publish(text)
    {
        return no(reason);
    }
    // Preparing the clipboard takes a moment in which the cursor may move.
    if !read(desk, false).is_ok_and(|now| field.same(&now)) {
        return no(MOVED);
    }
    if desk.modifiers() {
        return no("Release the shortcut keys.");
    }
    if !start() {
        return no(UNAVAILABLE);
    }
    let sent = if lease.is_some() {
        desk.paste()
    } else {
        desk.type_text(text)
    };
    if !sent {
        return no(UNSURE);
    }
    if matches!(field.kind, Kind::Keys(_)) {
        // The field can't be read. It gets time to take the paste before the
        // clipboard goes back.
        desk.wait(Duration::from_millis(250));
        return Entered::Yes(None);
    }
    for _ in 0..8 {
        desk.wait(Duration::from_millis(30));
        match read(desk, false) {
            Ok(now) if field.took(text, &now) => return Entered::Yes(None),
            Ok(now) if field.same_place(&now) => {}
            _ => break,
        }
    }
    no(UNSURE)
}

/// Puts a picture into the field, or its path into a terminal. The field is
/// noted again, so the words can follow the picture.
pub fn enter_picture(
    desk: &dyn Desk,
    field: &mut Field,
    file: &Path,
    start: &dyn Fn() -> bool,
) -> Entered {
    let place = file.display();
    if !released(desk) {
        return no(format!(
            "Release the shortcut keys. The picture is saved at {place}."
        ));
    }
    if !read(desk, false).is_ok_and(|now| field.same(&now)) {
        return no(format!(
            "The cursor moved. The picture is saved at {place}."
        ));
    }
    let mut note = None;
    if field.terminal {
        if !start() {
            return no(UNAVAILABLE);
        }
        if !desk.type_text(&format!("\"{place}\" ")) {
            return no(UNSURE);
        }
    } else {
        let Ok(mut lease) = desk.save_clipboard() else {
            return no(format!(
                "The clipboard could not be kept, so the picture was not pasted. It is saved at {place}."
            ));
        };
        let sent = lease.publish_picture(file).and_then(|()| {
            if !read(desk, false).is_ok_and(|now| field.same(&now)) {
                return Err(format!(
                    "The cursor moved. The picture is saved at {place}."
                ));
            }
            if desk.modifiers() {
                return Err("Release the shortcut keys.".into());
            }
            if !start() || !desk.paste() {
                return Err(UNAVAILABLE.into());
            }
            // The app takes the picture before the clipboard goes back.
            desk.wait(Duration::from_millis(400));
            Ok(())
        });
        let restored = lease.give_back();
        if let Err(reason) = sent {
            return no(reason);
        }
        if restored.is_err() {
            note = Some("Picture entered. The clipboard could not be restored.".into());
        }
    }
    // The picture moved the cursor. The words still go to the same field.
    match read(desk, false) {
        Ok(now) if field.same_place(&now) => {
            *field = now;
            Entered::Yes(note)
        }
        _ => no("The picture was sent, but the text box changed. Your words are ready to copy."),
    }
}

#[cfg(test)]
pub mod fixture {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// A text box in a pretend app.
    #[derive(Clone, Debug)]
    pub struct Box_ {
        pub id: &'static str,
        pub app: &'static str,
        pub class: &'static str,
        pub role: Role,
        pub password: bool,
        pub disabled: bool,
        pub read_only: bool,
        /// Tells its text and its cursor.
        pub readable: bool,
        pub text: String,
        pub caret: (usize, usize),
    }

    impl Default for Box_ {
        fn default() -> Self {
            Self {
                id: "1,2,3",
                app: "notepad",
                class: "RichEditD2DPT",
                role: Role::Edit,
                password: false,
                disabled: false,
                read_only: false,
                readable: true,
                text: String::new(),
                caret: (0, 0),
            }
        }
    }

    #[derive(Default)]
    pub struct Room {
        pub front: Option<Front>,
        pub field: Option<Box_>,
        pub modifiers: usize,
        pub clipboard: String,
        pub copies: u32,
        /// The clipboard holds something that can't be saved.
        pub strange_clipboard: bool,
        pub done: Vec<String>,
        /// Runs once, when the clipboard is taken.
        pub meanwhile: Option<fn(&mut Room)>,
        /// The app ignores the paste.
        pub deaf: bool,
    }

    /// Other apps that exist only in this test.
    #[derive(Clone, Default)]
    pub struct Pretend(pub Rc<RefCell<Room>>);

    impl Pretend {
        pub fn with(field: Box_) -> Self {
            let room = Room {
                front: Some(Front {
                    window: 7,
                    class: "Notepad".into(),
                    app: field.app.into(),
                    ..Front::default()
                }),
                field: Some(field),
                clipboard: "the person's own".into(),
                ..Room::default()
            };
            Self(Rc::new(RefCell::new(room)))
        }

        pub fn text(&self) -> String {
            self.0.borrow().field.as_ref().unwrap().text.clone()
        }

        pub fn done(&self) -> Vec<String> {
            self.0.borrow().done.clone()
        }
    }

    impl Room {
        fn put(&mut self, text: &str) {
            if self.deaf {
                return;
            }
            let field = self.field.as_mut().unwrap();
            let units: Vec<u16> = field.text.encode_utf16().collect();
            let (start, length) = field.caret;
            field.text = String::from_utf16_lossy(&units[..start])
                + text
                + &String::from_utf16_lossy(&units[start + length..]);
            field.caret = (start + text.encode_utf16().count(), 0);
        }
    }

    impl Element for Box_ {
        fn id(&self) -> String {
            self.id.into()
        }
        fn app(&self) -> String {
            self.app.into()
        }
        fn class(&self) -> String {
            self.class.into()
        }
        fn role(&self) -> Role {
            self.role
        }
        fn password(&self) -> bool {
            self.password
        }
        fn enabled(&self) -> bool {
            !self.disabled
        }
        fn focused(&self) -> bool {
            true
        }
        fn value(&self) -> Option<Value> {
            (self.role != Role::Control).then(|| Value {
                text: self.text.clone(),
                read_only: self.read_only,
            })
        }
        fn text(&self) -> Option<Option<bool>> {
            self.readable.then_some(None)
        }
        fn words(&self) -> String {
            self.text.clone()
        }
        fn caret(&self) -> Option<Caret> {
            let units: Vec<u16> = self.text.encode_utf16().collect();
            Some(Caret {
                start: self.caret.0,
                length: self.caret.1,
                before: String::from_utf16_lossy(&units[..self.caret.0]),
            })
        }
        fn plain_caret(&self) -> Option<Caret> {
            None
        }
    }

    struct Saved(Pretend, String);

    impl Lease for Saved {
        fn publish(&mut self, text: &str) -> Result<(), String> {
            self.0.0.borrow_mut().clipboard = text.into();
            Ok(())
        }
        fn publish_picture(&mut self, file: &Path) -> Result<(), String> {
            self.0.0.borrow_mut().clipboard = format!("picture {}", file.display());
            Ok(())
        }
        fn give_back(&mut self) -> Result<(), String> {
            self.0.0.borrow_mut().clipboard = self.1.clone();
            Ok(())
        }
    }

    impl Desk for Pretend {
        fn front(&self) -> Option<Front> {
            self.0.borrow().front.clone()
        }
        fn focused(&self) -> Option<Box<dyn Element>> {
            let field = self.0.borrow().field.clone()?;
            Some(Box::new(field))
        }
        fn modifiers(&self) -> bool {
            let mut room = self.0.borrow_mut();
            room.modifiers = room.modifiers.saturating_sub(1);
            room.modifiers > 0
        }
        fn type_text(&self, text: &str) -> bool {
            let mut room = self.0.borrow_mut();
            room.done.push(format!("typed {text}"));
            room.put(text);
            true
        }
        fn paste(&self) -> bool {
            let mut room = self.0.borrow_mut();
            let text = room.clipboard.clone();
            room.done.push(format!("pasted {text}"));
            room.put(&text);
            true
        }
        fn save_clipboard(&self) -> Result<Box<dyn Lease>, String> {
            let mut room = self.0.borrow_mut();
            if let Some(change) = room.meanwhile.take() {
                change(&mut room);
            }
            if room.strange_clipboard {
                return Err("The clipboard could not be preserved.".into());
            }
            let saved = room.clipboard.clone();
            drop(room);
            Ok(Box::new(Saved(self.clone(), saved)))
        }
        fn copy(&self, text: &str, picture: Option<&Path>) -> bool {
            let mut room = self.0.borrow_mut();
            if room.strange_clipboard {
                return false;
            }
            room.copies += 1;
            room.clipboard = match picture {
                Some(file) => format!("{text} and {}", file.display()),
                None => text.into(),
            };
            true
        }
        fn clipboard_number(&self) -> u32 {
            self.0.borrow().copies
        }
        fn clipboard_text(&self) -> Option<String> {
            Some(self.0.borrow().clipboard.clone())
        }
        fn takes_paste(&self) -> bool {
            let room = self.0.borrow();
            room.field
                .as_ref()
                .is_some_and(|field| field.role != Role::Control)
        }
        fn wait(&self, _: Duration) {}
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::{Box_, Pretend};
    use super::*;

    fn dictate(desk: &Pretend, text: &str) -> Entered {
        let target = note(desk, false);
        enter(desk, &target.field.unwrap(), text, &|| true)
    }

    #[test]
    fn words_replace_the_selection_and_the_clipboard_stays_the_persons_own() {
        let desk = Pretend::with(Box_ {
            text: "Send the old menu".into(),
            caret: (9, 3),
            ..Box_::default()
        });
        assert_eq!(dictate(&desk, "new\n\nlunch"), Entered::Yes(None));
        assert_eq!(desk.text(), "Send the new\n\nlunch menu");
        assert_eq!(desk.0.borrow().clipboard, "the person's own");
        assert_eq!(desk.done().len(), 1);
    }

    #[test]
    fn a_terminal_gets_one_typed_line_and_never_enter() {
        for (app, class) in [("alacritty", "Window"), ("Code", "xterm-helper-textarea")] {
            let desk = Pretend::with(Box_ {
                app,
                class,
                ..Box_::default()
            });
            let target = note(&desk, false);
            assert!(target.terminal);
            assert_eq!(
                dictate(&desk, "git status\r\n\n  git\tdiff\n"),
                Entered::Yes(None)
            );
            assert_eq!(desk.done(), ["typed git status git diff"]);
            assert_eq!(desk.0.borrow().clipboard, "the person's own");
        }
        assert_eq!(one_line(" one \n\n two\tthree "), "one two three");
    }

    #[test]
    fn words_never_land_in_another_field() {
        let desk = Pretend::with(Box_::default());
        let field = note(&desk, false).field.unwrap();
        // The person clicked into another box while they spoke.
        desk.0.borrow_mut().field.as_mut().unwrap().id = "9,9";
        assert_eq!(enter(&desk, &field, "secret", &|| true), no(MOVED));
        // The cursor moved in the last moment, while the clipboard was taken.
        let desk = Pretend::with(Box_ {
            text: "one two".into(),
            ..Box_::default()
        });
        desk.0.borrow_mut().meanwhile = Some(|room| room.field.as_mut().unwrap().caret = (4, 0));
        assert_eq!(dictate(&desk, "words"), no(MOVED));
        assert!(desk.done().is_empty());
        assert_eq!(desk.0.borrow().clipboard, "the person's own");
        // The window behind takes the front.
        let desk = Pretend::with(Box_ {
            app: "pwsh",
            ..Box_::default()
        });
        let field = note(&desk, false).field.unwrap();
        desk.0.borrow_mut().front.as_mut().unwrap().window = 8;
        assert!(matches!(
            enter(&desk, &field, "x", &|| true),
            Entered::No(_)
        ));
        assert!(desk.done().is_empty());
    }

    #[test]
    fn passwords_read_only_and_other_controls_take_no_words() {
        let refused = |field: Box_, picture| note(&Pretend::with(field), picture).reason;
        let password = Box_ {
            password: true,
            ..Box_::default()
        };
        assert!(refused(password, false).unwrap().contains("non-password"));
        let fixed = Box_ {
            read_only: true,
            ..Box_::default()
        };
        assert_eq!(refused(fixed, false).as_deref(), Some(READ_ONLY));
        let button = Box_ {
            role: Role::Control,
            ..Box_::default()
        };
        assert_eq!(refused(button.clone(), false).as_deref(), Some(NOT_A_FIELD));
        assert!(refused(button, true).unwrap().contains("screenshot"));
    }

    #[test]
    fn an_administrators_window_gets_a_copy_and_togle_its_own_way() {
        let desk = Pretend::with(Box_::default());
        {
            let mut room = desk.0.borrow_mut();
            let front = room.front.as_mut().unwrap();
            front.above = true;
            front.app = "pwsh".into();
        }
        let target = note(&desk, false);
        assert!(target.field.is_none() && target.terminal);
        assert_eq!(target.copy.as_deref(), Some(ADMIN));
        desk.0.borrow_mut().front.as_mut().unwrap().own = true;
        assert!(note(&desk, false).own);
        desk.0.borrow_mut().front = None;
        assert!(note(&desk, false).reason.is_some());
    }

    #[test]
    fn an_unsure_result_is_never_tried_again() {
        let desk = Pretend::with(Box_::default());
        desk.0.borrow_mut().deaf = true;
        assert_eq!(dictate(&desk, "words"), no(UNSURE));
        assert_eq!(desk.done().len(), 1);
        assert_eq!(desk.0.borrow().clipboard, "the person's own");
        // Nobody waits any more: nothing is typed.
        let desk = Pretend::with(Box_::default());
        let field = note(&desk, false).field.unwrap();
        assert!(matches!(
            enter(&desk, &field, "late", &|| false),
            Entered::No(_)
        ));
        assert!(desk.done().is_empty());
    }

    #[test]
    fn a_clipboard_that_cant_be_saved_is_left_alone() {
        let desk = Pretend::with(Box_::default());
        desk.0.borrow_mut().strange_clipboard = true;
        assert_eq!(dictate(&desk, "one line"), Entered::Yes(None));
        assert_eq!(desk.done(), ["typed one line"]);
        assert!(matches!(dictate(&desk, "two\nlines"), Entered::No(_)));
        assert_eq!(desk.done().len(), 1);
    }

    #[test]
    fn a_held_shortcut_delays_the_words() {
        let desk = Pretend::with(Box_::default());
        desk.0.borrow_mut().modifiers = 20;
        assert_eq!(dictate(&desk, "words"), Entered::Yes(None));
        desk.0.borrow_mut().modifiers = 200;
        assert!(matches!(dictate(&desk, "words"), Entered::No(reason)
            if reason.starts_with("Release the shortcut keys")));
        assert_eq!(desk.done().len(), 1);
    }

    #[test]
    fn a_field_that_only_takes_keys_and_an_empty_editor_count_as_entered() {
        let page = Pretend::with(Box_ {
            role: Role::Document,
            ..Box_::default()
        });
        assert_eq!(dictate(&page, "words"), Entered::Yes(None));
        // CodeMirror shows a line break while it is empty.
        let empty = Field {
            window: 1,
            element: "1".into(),
            kind: Kind::Text("\n".into(), Caret::default()),
            app: "Code".into(),
            terminal: false,
        };
        let caret = |start, before: &str| Caret {
            start,
            length: 0,
            before: before.into(),
        };
        let now = |text: &str, caret| Field {
            kind: Kind::Text(text.into(), caret),
            ..empty.clone()
        };
        assert!(empty.took("hello", &now("hello", caret(5, "hello"))));
        assert!(!empty.took("hello", &now("other", caret(5, "other"))));
        // Paragraphs come back with other line breaks, and a redrawn editor
        // shows only the part around the cursor.
        assert!(empty.took("a\n\nb", &now("a\r\nb\n", caret(4, "a\r\nb"))));
        assert!(empty.took("hello", &now("part … hello", caret(12, "… hello"))));
    }

    #[test]
    fn a_picture_goes_in_first_and_the_words_follow_it() {
        let file = Path::new("C:/pictures/show.png");
        let desk = Pretend::with(Box_::default());
        let mut field = note(&desk, true).field.unwrap();
        let entered = enter_picture(&desk, &mut field, file, &|| true);
        assert_eq!(entered, Entered::Yes(None));
        assert_eq!(enter(&desk, &field, " this", &|| true), Entered::Yes(None));
        assert_eq!(desk.text(), "picture C:/pictures/show.png this");
        assert_eq!(desk.0.borrow().clipboard, "the person's own");

        let terminal = Pretend::with(Box_ {
            app: "pwsh",
            ..Box_::default()
        });
        let mut field = note(&terminal, true).field.unwrap();
        enter_picture(&terminal, &mut field, file, &|| true);
        assert_eq!(terminal.done(), ["typed \"C:/pictures/show.png\" "]);
    }
}
