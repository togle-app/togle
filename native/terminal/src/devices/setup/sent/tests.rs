//! The relay takes its time, says no, or the host is gone in the middle.
use super::super::*;
use crate::{launcher::refresh::Window, made_up_host::MadeUpHost};
use std::sync::{Arc, Condvar, Mutex};

const STUCK: Duration = Duration::from_secs(20);
const NO_ANSWER: &str = "Togle did not answer. Try again.";

#[derive(Default)]
struct Book {
    /// Every request waits, but not the look at the state.
    held: bool,
    refused: bool,
    /// The host is gone with the next request.
    dies: bool,
    log: Vec<&'static str>,
    waited: bool,
}

impl Book {
    fn answer(&mut self, action: &Action) -> Option<Reply> {
        let name = match action {
            Action::DeviceSetup => return Some(Reply::DeviceSetup(group())),
            Action::DeviceRecoveryKey => "key",
            Action::SignOutDevices => "sign out",
            Action::ManageDevices {
                request: ManageDevices::Remove { .. },
            } => "remove",
            Action::ManageDevices {
                request: ManageDevices::Rename { .. },
            } => "rename",
            other => panic!("unexpected {other:?}"),
        };
        self.log.push(name);
        if std::mem::take(&mut self.dies) {
            return None;
        }
        Some(match name {
            _ if self.refused => Reply::Error("The relay said no.".into()),
            "key" => Reply::DeviceRecoveryKey(SecretText("made up".into())),
            _ => Reply::DeviceSetup(group()),
        })
    }
}

/// This computer manages a group with one other computer.
fn group() -> DeviceSetup {
    let laptop = serde_json::json!({ "device": "laptop", "name": "Laptop" });
    DeviceSetup {
        available: true,
        email: Some("person@example.com".into()),
        name: Some("Desk".into()),
        paired: true,
        membership_saved: true,
        manager: Some(DeviceManager {
            online: true,
            invite: None,
        }),
        hosts: vec![serde_json::from_value(laptop).unwrap()],
        ..DeviceSetup::default()
    }
}

struct Desk {
    book: Arc<(Mutex<Book>, Condvar)>,
    ctx: Context,
    client: Client,
    window: Window,
    devices: Devices,
    _host: MadeUpHost,
}

impl Desk {
    fn new() -> Self {
        let book = Arc::<(Mutex<Book>, Condvar)>::default();
        let kept = Arc::clone(&book);
        let host = MadeUpHost::start(move |_, action| {
            let (book, changed) = &*kept;
            let looks = matches!(action, Action::DeviceSetup);
            let held = |book: &mut Book| book.held && !looks;
            let book = book.lock().unwrap();
            let (mut book, late) = changed.wait_timeout_while(book, STUCK, held).unwrap();
            book.waited |= late.timed_out();
            book.answer(&action)
        });
        let mut desk = Self {
            book,
            ctx: Context::default(),
            client: Client::connect(&host.endpoint).unwrap(),
            window: Window::default(),
            devices: Devices::default(),
            _host: host,
        };
        desk.until("the state", |devices| devices.status.is_some());
        desk
    }

    fn with<R>(&self, change: impl FnOnce(&mut Book) -> R) -> R {
        let result = change(&mut self.book.0.lock().unwrap());
        self.book.1.notify_all();
        result
    }

    fn frame(&mut self) {
        self.window.prepare(&self.ctx, &self.client);
        self.devices.refresh(&self.ctx, &mut self.client);
        self.devices.renames = true;
    }

    #[track_caller]
    fn until(&mut self, what: &str, done: impl Fn(&Devices) -> bool) {
        let started = Instant::now();
        while !done(&self.devices) {
            assert!(started.elapsed() < STUCK, "still no {what}");
            std::thread::sleep(Duration::from_millis(3));
            self.frame();
        }
        assert!(
            !self.with(|book| book.waited),
            "a frame waited for the host"
        );
    }

    fn press(&mut self, press: Press) {
        self.window.prepare(&self.ctx, &self.client);
        self.devices.take(press, &self.ctx, &mut self.client);
        self.frame();
    }

    fn remove(&mut self) {
        self.press(Press::Ask(Some(Ask::Remove("laptop".into()))));
        self.press(Press::Remove("laptop".into()));
    }

    fn answered(&mut self) {
        self.with(|book| book.held = false);
        self.until("answer", |devices| !devices.busy());
    }

    fn log(&self) -> Vec<&'static str> {
        self.with(|book| book.log.clone())
    }
}

#[test]
fn a_removal_says_that_it_is_done_only_after_the_answer() {
    let mut desk = Desk::new();
    desk.with(|book| book.held = true);
    desk.remove();
    assert!(desk.devices.busy() && desk.devices.has_unfinished_input());
    assert_eq!(desk.devices.ask, None);
    // The page still turns to something else, and a second press on the same
    // button counts once.
    desk.press(Press::Choose(None));
    desk.press(Press::Remove("laptop".into()));
    desk.answered();
    let removed = Ask::Removed("Laptop".into(), false);
    assert_eq!(desk.devices.ask, Some(removed));
    assert_eq!(desk.log(), ["remove"]);
}

#[test]
fn a_refused_removal_says_why_and_drops_what_waited_behind_it() {
    let mut desk = Desk::new();
    desk.with(|book| (book.held, book.refused) = (true, true));
    desk.remove();
    desk.press(Press::SignOut);
    desk.press(Press::SignOut);
    assert_eq!(desk.devices.waiting.len(), 1);
    desk.answered();
    assert_eq!(desk.devices.ask, None);
    assert_eq!(desk.devices.error.as_deref(), Some("The relay said no."));
    assert_eq!(desk.log(), ["remove"]);
}

#[test]
fn presses_go_out_one_after_the_other() {
    let mut desk = Desk::new();
    desk.with(|book| book.held = true);
    desk.press(Press::CopyRecoveryKey);
    assert!(!desk.devices.recovery_copied);
    desk.press(Press::SignOut);
    desk.answered();
    assert_eq!(desk.log(), ["key", "sign out"]);
    assert!(desk.devices.error.is_none());
}

#[test]
fn a_form_stays_open_until_the_new_name_is_saved() {
    for dies in [true, false] {
        let mut desk = Desk::new();
        desk.with(|book| (book.held, book.dies) = (true, dies));
        desk.press(Press::Rename(Some("laptop".into())));
        desk.devices.form.as_mut().unwrap().name = "Travel laptop".into();
        desk.press(Press::Submit);
        assert!(desk.devices.form.is_some() && desk.devices.busy());
        desk.answered();
        // A host that is gone may have done it, so nobody asks it again.
        assert_eq!(desk.log(), ["rename"]);
        assert_eq!(desk.devices.form.is_some(), dies);
        let error = dies.then_some(NO_ANSWER);
        assert_eq!(desk.devices.error.as_deref(), error);
    }
}
