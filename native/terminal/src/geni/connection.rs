//! The host owns the saved AI accounts. What someone types in the settings stays in this window until they save or leave
//! it, even across a reconnect.
use super::Geni;
use crate::launcher::refresh::Errand;
use std::time::Duration;
use togle_native_host::Client;
use togle_native_terminal::{
    pages::settings::accounts::{Connections, Step, Wish},
    ui::assistant::Goals,
};
use togle_session::{
    Action, GeniConnection, Reply,
    assistant::{Identity, Rename},
    geni_connections::Source,
};

/// Another window or a phone can change it as well.
const AGAIN: Duration = Duration::from_secs(5);
const UNCONNECTED: &str = "Connect an AI account first.";
const UNSURE_NAME: &str = "Check the saved name before trying again.";

impl Geni {
    pub fn settings_edited(&self) -> bool {
        self.accounts.edited()
    }

    pub fn key_edited(&self) -> bool {
        self.accounts.key_edited()
    }

    /// Geni uses this ChatGPT account from now on.
    pub(crate) fn use_account(&mut self, profile: String) {
        self.accounts.switch(Source::Profile(profile));
    }

    pub(crate) fn account_failed(&mut self, problem: String) {
        self.accounts.failed(problem);
    }

    /// Reads the AI connection, and again while the panel or a page of Geni is open. A slow host never holds up the
    /// window: the pages stay as they are until it answers.
    pub(super) fn connect_info(&mut self, client: &mut Client) {
        let first = self.connection_read.first();
        let shows = self.open || self.page_tab().is_some();
        if !first && (!shows || self.pending.is_some()) {
            self.connection_read.pause();
            return;
        }
        let read = self
            .connection_read
            .read(client, AGAIN, || Action::GeniConnection);
        let Some(reply) = read else {
            return;
        };
        match reply {
            Ok(Reply::GeniConnection(connection)) => {
                self.connection_error = None;
                self.update_connection(connection);
            }
            // The next look comes in a few seconds.
            _ if !first => return,
            Ok(Reply::Error(error)) => self.connection_error = Some(error),
            _ => self.connection_error = Some("Could not read the AI connection.".into()),
        }
        if !first {
            return;
        }
        // The library is local. A locked or missing model credential store
        // must not make it impossible to open or edit a saved instruction.
        if client.supports_geni_goals() || !self.goals.dirty() {
            self.goals.configure(client.supports_geni_goals());
        }
        self.skills.configure(client.supports_geni_skills());
    }

    fn update_connection(&mut self, connection: GeniConnection) {
        if self.connection.as_ref().is_none_or(|current| {
            current.context != connection.context
                || current.profile != connection.profile
                || current.model != connection.model
        }) {
            self.put_expansion_back();
            self.draft.connection_changed();
            self.service_setup.close();
            self.enrollment.clear();
            self.skills.edited("");
            self.asks = None;
            self.prompt_error = None;
            self.messages.disconnect();
            self.talks.disconnect();
            self.library.disconnect();
            self.forget_sent();
            self.interrupt_memory();
            self.meeting_sent = None;
            self.forget_checks();
            self.work = Default::default();
            self.completed = None;
            self.assistant = Default::default();
            self.checks.interrupt();
            self.check_folder = None;
            self.check_choosing = Default::default();
            let available = self.goals.available();
            self.goals = Goals::default();
            self.goals.configure(available);
            self.offered_screen = None;
        }
        self.connection_read.known();
        self.messages
            .configure(connection.history && connection.connected());
        self.assistant.refresh(connection.assistant.clone());
        self.connection = Some(connection);
    }

    pub(crate) fn sorting_connection(&self) -> Option<&str> {
        if self.connection_error.is_some() {
            return None;
        }
        self.connection.as_ref()?.context.as_deref()
    }

    /// The AI connection of this computer, or why nobody can change it.
    pub(crate) fn reached(&mut self, client: &mut Client) -> Result<&GeniConnection, String> {
        self.connect_info(client);
        self.saved_connection()
    }

    fn saved_connection(&self) -> Result<&GeniConnection, String> {
        if let Some(error) = &self.connection_error {
            return Err(error.clone());
        }
        match &self.connection {
            Some(saved) if saved.available => Ok(saved),
            Some(_) => Err("This build of Togle can’t connect an AI model.".into()),
            None => Err("Togle still reads the AI connection.".into()),
        }
    }

    /// The AI accounts for the settings, or why they can't show.
    pub(crate) fn accounts(&mut self, client: &mut Client) -> Result<&mut Connections, String> {
        self.connect_info(client);
        if self.connection.is_none() && self.connection_error.is_none() {
            // The list says that Togle reads it.
            return Ok(&mut self.accounts);
        }
        self.saved_connection()?;
        if !client.supports_geni_connections() {
            return Err("Update Togle on this computer to manage its AI accounts.".into());
        }
        self.accounts_request(client);
        Ok(&mut self.accounts)
    }

    /// Does what someone pressed. The request goes out now, or right after the one that the host still works on.
    /// Returns what only the window can do.
    pub(crate) fn change_accounts(&mut self, step: Step, client: &mut Client) -> Option<Wish> {
        let wish = self.accounts.act(step);
        self.accounts_request(client);
        wish
    }

    /// Asks for the AI connection again, after it could not be read.
    pub(crate) fn connect_again(&mut self) {
        self.connection_read.again();
    }

    /// Someone can choose the model of the chat here.
    pub(super) fn chooses_model(&self) -> bool {
        let connection = self.connection.as_ref();
        connection.is_some_and(|connection| connection.chat_model.is_some())
    }

    /// Opens the models of the chat in the list of the accounts.
    pub(super) fn show_models(&mut self) {
        self.accounts.chat_models();
    }

    /// This computer keeps preferences for the account in use.
    pub(super) fn remembers(&self) -> bool {
        let keeps = |connection: &GeniConnection| connection.memory;
        self.assistant.available() && self.connection.as_ref().is_some_and(keeps)
    }

    /// What is wrong with the store of the keys.
    pub(crate) fn storage_problem(&self) -> Option<String> {
        self.connection.as_ref()?.storage.clone()
    }

    fn accounts_request(&mut self, client: &mut Client) {
        self.accounts_answer(client);
        if self.accounts_sent.is_none()
            && let Some(command) = self.accounts.take_request()
        {
            self.accounts_sent = Some(Errand::start(client, Action::GeniConnections { command }));
            self.accounts_answer(client);
        }
    }

    pub(super) fn accounts_answer(&mut self, client: &Client) {
        let sent = self.accounts_sent.as_ref();
        let Some(reply) = sent.and_then(|sent| sent.take(client)) else {
            return;
        };
        self.accounts_sent = None;
        match reply {
            Ok(Reply::GeniConnections(view)) => {
                if self.accounts.receive(view) {
                    self.connection_read.again();
                }
            }
            Ok(Reply::Error(problem)) => self.accounts.failed(problem),
            _ => {
                let problem = "Could not reach the AI accounts on this computer.";
                self.accounts.failed(problem.into());
            }
        }
    }

    /// Saves a name for the assistant in place of the one that someone saw.
    /// Fails with the words for them. [`Geni::renamed`] says how it ended.
    pub(crate) fn rename(&mut self, client: &mut Client, change: Rename) -> Result<(), String> {
        let context = self.connection.as_ref().and_then(|c| c.context.clone());
        let context = context.ok_or(UNCONNECTED)?;
        let action = Action::RenameAssistant {
            context: context.clone(),
            change,
        };
        self.renamed = None;
        self.rename_sent = Some((Errand::start(client, action), context));
        self.connection_read.known();
        Ok(())
    }

    /// The name that the host has after a change, once, or why it has not.
    pub(crate) fn renamed(&mut self, client: &Client) -> Option<Result<Identity, String>> {
        self.rename_answer(client);
        self.renamed.take()
    }

    pub(super) fn rename_answer(&mut self, client: &Client) {
        let sent = self.rename_sent.as_ref();
        let Some(reply) = sent.and_then(|(sent, _)| sent.take(client)) else {
            return;
        };
        let asked = self.rename_sent.take().map(|(_, context)| context);
        let now = self.connection.as_ref().and_then(|c| c.context.as_ref());
        if now != asked.as_ref() {
            // It is the name for another account.
            return self.connection_read.again();
        }
        self.renamed = Some(match reply {
            Ok(Reply::GeniConnection(connection)) => {
                let saved = connection.assistant.clone();
                self.update_connection(connection);
                saved.ok_or_else(|| UNCONNECTED.into())
            }
            Ok(Reply::Error(error)) => Err(error),
            _ => Err(UNSURE_NAME.into()),
        });
    }

    /// The host is gone, so nobody knows whether it has the new name.
    pub(super) fn interrupt_rename(&mut self) {
        if self.rename_sent.take().is_some() {
            self.renamed = Some(Err(UNSURE_NAME.into()));
        }
    }

    /// The settings changed the skills. The menu of the box reads them again.
    pub(crate) fn skills_changed(&mut self) {
        self.skills.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{launcher::refresh::Window, made_up_host::MadeUpHost};
    use eframe::egui::Context;
    use std::{
        sync::{Arc, Condvar, Mutex},
        time::Instant,
    };
    use togle_session::geni_connections::{Command, Row, State, View};

    #[test]
    fn a_new_name_goes_out_once_and_says_how_it_ended() {
        use crate::made_up_host::Held;
        let host = Held::start(|action| {
            let Action::RenameAssistant { change, .. } = action else {
                panic!("another request")
            };
            // The connection ends without a word about the last one.
            (change.name != "Lost").then(|| match change.name.as_str() {
                "Taken" => Reply::Error("Another device changed the name.".into()),
                _ => Reply::GeniConnection(GeniConnection {
                    assistant: Some(Identity {
                        name: change.name,
                        at: "2".into(),
                    }),
                    ..saved("work")
                }),
            })
        });
        let (mut client, _window) = host.client();
        let mut geni = Geni {
            connection: Some(saved("work")),
            ..Geni::default()
        };
        let mut ends = |name: &str| {
            host.hold(true);
            let change = Rename {
                at: "1".into(),
                name: name.into(),
            };
            geni.rename(&mut client, change).unwrap();
            for _ in 0..5 {
                assert!(geni.renamed(&client).is_none());
            }
            host.hold(false);
            let end = Held::until(|| geni.renamed(&client));
            assert!(geni.renamed(&client).is_none(), "it says so once");
            end.map(|identity| identity.name)
        };
        assert_eq!(ends("Robin"), Ok("Robin".into()));
        let taken = "Another device changed the name.";
        assert_eq!(ends("Taken"), Err(taken.into()));
        assert_eq!(ends("Lost"), Err(UNSURE_NAME.into()));
        assert_eq!(host.asked(), ["RenameAssistant"; 3]);
        let name = geni.connection.and_then(|saved| saved.assistant);
        assert_eq!(name.unwrap().name, "Robin");
    }

    fn saved(profile: &str) -> GeniConnection {
        GeniConnection {
            profile: Some(profile.into()),
            context: Some(profile.into()),
            available: true,
            memory: true,
            history: true,
            model: None,
            chat_model: None,
            assistant: None,
            storage: None,
            unavailable: false,
        }
    }

    /// A frame that waits for the host gets its answer after this time, and the test fails.
    const STUCK: Duration = Duration::from_secs(20);

    /// The accounts of a computer, by the rules of the real host.
    struct Book {
        /// Nobody gets an answer.
        held: bool,
        profile: String,
        changes: u32,
        log: Vec<String>,
        waited: bool,
    }

    impl Book {
        fn answer(&mut self, action: Action) -> Reply {
            let command = match action {
                Action::GeniConnection => {
                    self.log.push("look".into());
                    return Reply::GeniConnection(saved(&self.profile));
                }
                Action::GeniConnections { command } => command,
                other => panic!("unexpected {other:?}"),
            };
            if let Command::Use { at, source } = command {
                let Source::Profile(id) = source else {
                    panic!("only profiles");
                };
                if at != self.changes.to_string() {
                    return Reply::Error("The AI accounts changed.".into());
                }
                self.log.push(format!("use {id}"));
                self.profile = id;
                self.changes += 1;
            }
            let row = |id: &str| Row {
                source: Source::Profile(id.into()),
                name: id.into(),
                service: None,
                local: false,
                address: None,
                model: None,
                state: State::Connected,
                default: self.profile == id,
                spaces: Vec::new(),
            };
            Reply::GeniConnections(View {
                at: self.changes.to_string(),
                rows: ["first", "second", "third"].map(row).to_vec(),
                routes: Vec::new(),
                check: None,
                models: None,
                space: None,
            })
        }
    }

    struct Desk {
        book: Arc<(Mutex<Book>, Condvar)>,
        ctx: Context,
        client: Client,
        window: Window,
        geni: Geni,
        _host: MadeUpHost,
    }

    impl Desk {
        fn new(held: bool) -> Self {
            let book = Book {
                held,
                profile: "first".into(),
                changes: 1,
                log: Vec::new(),
                waited: false,
            };
            let book = Arc::new((Mutex::new(book), Condvar::new()));
            let kept = Arc::clone(&book);
            let host = MadeUpHost::start(move |_, action| {
                let (book, changed) = &*kept;
                let mut book = book.lock().unwrap();
                // A late answer says what was true when it was asked.
                let reply = book.answer(action);
                let held = |book: &mut Book| book.held;
                let (mut book, late) = changed.wait_timeout_while(book, STUCK, held).unwrap();
                book.waited |= late.timed_out();
                Some(reply)
            });
            // The window knows what a host can do before a page opens.
            let mut client = Client::connect(&host.endpoint).unwrap();
            client.call(Action::HostInfo).unwrap();
            Self {
                book,
                ctx: Context::default(),
                client,
                window: Window::default(),
                geni: Geni::default(),
                _host: host,
            }
        }

        fn with<R>(&self, change: impl FnOnce(&mut Book) -> R) -> R {
            let result = change(&mut self.book.0.lock().unwrap());
            self.book.1.notify_all();
            result
        }

        /// One frame of the settings. Returns whether the list of the accounts is there.
        fn frame(&mut self) -> bool {
            self.window.prepare(&self.ctx, &self.client);
            let accounts = self.geni.accounts(&mut self.client);
            accounts.expect("the accounts").view().is_some()
        }

        #[track_caller]
        fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
            let started = Instant::now();
            while !done(self) {
                assert!(started.elapsed() < STUCK, "still no {what}");
                std::thread::sleep(Duration::from_millis(3));
                self.frame();
            }
            assert!(
                !self.with(|book| book.waited),
                "a frame waited for the host"
            );
        }

        fn choose(&mut self, id: &str) {
            self.window.prepare(&self.ctx, &self.client);
            let step = Step::Use(Source::Profile(id.into()));
            assert!(self.geni.change_accounts(step, &mut self.client).is_none());
        }

        fn uses(&self) -> Option<&str> {
            self.geni.connection.as_ref()?.profile.as_deref()
        }
    }

    #[test]
    fn the_accounts_of_a_slow_host_come_later_and_no_frame_waits_for_them() {
        let mut desk = Desk::new(true);
        for _ in 0..20 {
            assert!(!desk.frame() && desk.uses().is_none());
        }
        // One read is on its way, and the pages say nothing wrong meanwhile.
        desk.until("read", |desk| desk.with(|book| !book.log.is_empty()));
        assert_eq!(desk.with(|book| book.log.clone()), ["look"]);
        assert!(desk.geni.connection_error.is_none());
        desk.with(|book| book.held = false);
        desk.until("connection", |desk| desk.uses() == Some("first"));
        desk.until("list", |desk| desk.geni.accounts.view().is_some());
    }

    #[test]
    fn a_read_from_before_a_switch_does_not_bring_the_old_account_back() {
        let mut desk = Desk::new(false);
        desk.until("list", |desk| desk.geni.accounts.view().is_some());
        desk.with(|book| book.held = true);
        desk.geni.connect_again();
        desk.frame();
        desk.choose("second");
        desk.choose("third");
        desk.with(|book| book.held = false);
        desk.until("third account", |desk| desk.uses() == Some("third"));
        for _ in 0..30 {
            std::thread::sleep(Duration::from_millis(3));
            desk.frame();
            assert_eq!(desk.uses(), Some("third"));
        }
        let mut log = desk.with(|book| book.log.clone());
        log.retain(|line| line != "look");
        assert_eq!(log, ["use second", "use third"]);
        assert!(desk.geni.accounts.problem().is_none());
    }

    #[test]
    fn a_host_that_goes_away_does_not_empty_the_page() {
        let mut desk = Desk::new(false);
        desk.until("list", |desk| desk.geni.accounts.view().is_some());
        desk.with(|book| book.held = true);
        desk.choose("second");
        desk.geni.host_reconnected();
        desk.with(|book| book.held = false);
        desk.until("second account", |desk| desk.uses() == Some("second"));
        assert!(desk.geni.accounts.view().is_some());
    }

    #[test]
    fn a_draft_survives_reconnect_but_requires_review_on_a_new_connection() {
        let mut geni = Geni::default();
        geni.update_connection(saved("first"));
        geni.draft.text = "/private my draft".into();
        geni.stage("/updates".into());
        geni.host_reconnected();
        geni.update_connection(saved("first"));
        assert_eq!(geni.draft.text, "/private my draft");
        assert!(geni.asks.is_some(), "nothing replaces a draft by itself");
        geni.update_connection(saved("second"));
        assert!(geni.asks.is_none() && geni.draft.text.is_empty());
        assert!(geni.draft.needs_review());
        assert_eq!(
            geni.reload_reason(),
            Some("Review or discard the unsent draft in Ask Geni")
        );
        geni.update_connection(saved("second"));
        assert!(geni.draft.needs_review());
    }
}
