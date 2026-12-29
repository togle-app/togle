//! Geni sessions on a real host, with made-up accounts and a pretend agent in
//! a real terminal. No provider is contacted. These are the rules that the
//! design checks in `coordination-cases.test.mjs`.
use super::*;
use crate::workspace::Workspace;
use std::{env, fs, process::Command, thread};
use togle_session::{
    Provider,
    geni_manage::{Command as Keep, OFF, WorkerAccess},
    launch::ProfileChoice,
    team::{Link, Request, Response},
};

#[test]
fn geni_sessions_follow_the_rules_of_the_design() -> Result<()> {
    rehearse(
        "server::geni_sessions::tests::geni_sessions_follow_the_rules_of_the_design",
        exercise,
    )
}

#[test]
fn a_geni_session_does_what_its_busiest_agent_does() {
    use AgentStatus::{Idle, Ready, Waiting, Watching, Working};
    let led = |own, members: &[AgentStatus]| led(own, members.iter().copied());
    assert_eq!(led(Idle, &[]), Idle);
    assert_eq!(led(Ready, &[Idle, Waiting]), Ready);
    assert_eq!(led(Ready, &[Watching, Idle]), Watching);
    assert_eq!(led(Watching, &[Watching, Working]), Working);
    assert_eq!(led(Watching, &[Ready]), Watching);
    assert_eq!(led(Waiting, &[Working]), Waiting);
}

/// Runs a test in a process of its own, with an empty data folder and the
/// pretend agent as every CLI.
pub(super) fn rehearse(name: &str, exercise: fn(&Path) -> Result<()>) -> Result<()> {
    rehearse_with(name, |_, _| {}, exercise)
}

/// The same with what `prepare` adds for that process.
pub(super) fn rehearse_with(
    name: &str,
    prepare: fn(&mut Command, &Path),
    exercise: fn(&Path) -> Result<()>,
) -> Result<()> {
    if let Some(directory) = env::var_os("TOGLE_TEST_TEAM_CHILD") {
        let root = PathBuf::from(directory);
        ensure!(env::var_os("TOGLE_NATIVE_DEV_DATA").as_deref() == Some(root.as_os_str()));
        ensure!(root.join("isolated-test").is_file());
        // A missing override would start a program of this computer.
        ensure!(env::var_os("TOGLE_NATIVE_CODEX").is_some_and(|path| Path::new(&path).is_file()));
        return exercise(&root);
    }
    if env::var_os("TOGLE_GHOSTTY_VT").is_none() {
        eprintln!("Set TOGLE_GHOSTTY_VT to run the Geni session rehearsal");
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("data");
    fs::create_dir(&root)?;
    fs::write(root.join("isolated-test"), b"")?;
    let exe = crate::cli::scripted::terminal_agent(dir.path())?;
    let mut child = Command::new(env::current_exe()?);
    child
        .args(["--exact", name, "--nocapture"])
        .env("TOGLE_TEST_TEAM_CHILD", &root)
        .env("TOGLE_NATIVE_DEV_DATA", &root)
        .env("TOGLE_NATIVE_CODEX", &exe)
        .env("TOGLE_NATIVE_CLAUDE", &exe)
        .env("TOGLE_NATIVE_HERMES", &exe)
        .env("TOGLE_NATIVE_FIND_AGENTS", "0")
        .env("TOGLE_NATIVE_SHARE_ALL", "0")
        .env_remove("TOGLE_NATIVE_UPDATE_GATE");
    prepare(&mut child, &root);
    let child = child.status()?;
    ensure!(
        child.success() && root.join("completed").exists(),
        "The rehearsal failed"
    );
    Ok(())
}

pub(super) struct Desk {
    pub host: Host,
    pub folder: String,
    pub work: Account,
    pub personal: Account,
}

impl Desk {
    pub fn new(root: &Path) -> Result<Self> {
        let folder = root.join("storefront");
        fs::create_dir_all(&folder)?;
        let folder = folder.canonicalize()?.display().to_string();
        let mut accounts = Vec::new();
        for name in ["Work", "Personal"] {
            let profile = local::save(Provider::Codex, None, name)?;
            let home = local::home(Provider::Codex, &profile.id)?;
            fs::write(home.join("auth.json"), b"{}")?;
            accounts.push(Account {
                provider: Provider::Codex,
                id: profile.id,
            });
        }
        let [work, personal] = <[Account; 2]>::try_from(accounts).unwrap();
        Ok(Self {
            host: Host::new(Workspace::open(root)?, root.to_owned())?,
            folder,
            work,
            personal,
        })
    }

    /// Another host for the same person, with the same accounts.
    #[cfg(feature = "reach-setup")]
    pub fn beside(&self, host: Host) -> Self {
        Self {
            host,
            folder: self.folder.clone(),
            work: self.work.clone(),
            personal: self.personal.clone(),
        }
    }

    pub fn ask(&mut self, request: Request) -> Response {
        self.host.geni_sessions(request)
    }

    fn refusal(&mut self, request: Request) -> String {
        match self.ask(request) {
            Response::Refused { text } => text,
            other => panic!("Expected a refusal, got {other:?}"),
        }
    }

    pub fn create(&mut self, name: &str, links: &[u64], children: Vec<Child>) -> Response {
        self.ask(Request::Create {
            account: self.work.clone(),
            folder: self.folder.clone(),
            settings: settings(name, links),
            children,
        })
    }

    pub fn saved(&mut self, response: Response) -> u64 {
        match response {
            Response::Saved { lead } => lead,
            other => panic!("Expected a saved session, got {other:?}"),
        }
    }

    pub fn view(&mut self, lead: u64) -> View {
        match self.ask(Request::Open { lead }) {
            Response::Open { view } => *view,
            other => panic!("Expected a view, got {other:?}"),
        }
    }

    pub fn child(&self, title: &str, read_only: bool) -> Child {
        Child {
            account: self.work.clone(),
            folder: self.folder.clone(),
            title: title.into(),
            read_only,
            host: None,
        }
    }

    pub fn agent(&mut self, account: &Account) -> u64 {
        let folder = PathBuf::from(&self.folder);
        let reply = self
            .host
            .launch_profile(account.provider, account.id.clone(), folder);
        match reply.unwrap() {
            Reply::Started(session) => session.id,
            other => panic!("Expected a session, got {other:?}"),
        }
    }

    /// What a person types into the terminal of a session.
    pub fn types(&mut self, id: u64, line: &str) {
        let bytes = format!("{line}\r").into_bytes();
        let state = self.host.sessions.get_mut(&id).unwrap();
        assert_eq!(state.process.send(bytes).unwrap(), None);
    }

    /// Waits until the agent waits for an answer.
    pub fn asks(&mut self, id: u64) {
        let started = Instant::now();
        while self.host.cli[&id].attention().is_none() {
            assert!(started.elapsed() < Duration::from_secs(20), "No question");
            thread::sleep(Duration::from_millis(40));
        }
    }

    fn receipt(&mut self, lead: u64, turn: &str) -> Receipt {
        let turns = self.view(lead).turns;
        let talk = turns.iter().find(|row| row.id == turn).unwrap();
        match &talk.items[0].said {
            Said::Sent { receipt, .. } => receipt.clone(),
            other => panic!("Expected a message, got {other:?}"),
        }
    }

    /// Waits until the agent shows its prompt.
    pub fn rests(&mut self, id: u64) {
        // This desk invokes Host::tool directly, with no bridge process.
        self.host.cli[&id].authenticated(false);
        let started = Instant::now();
        loop {
            let row = self.host.cli[&id].live();
            if matches!(
                row.agent_status,
                Some(AgentStatus::Ready | AgentStatus::Idle)
            ) {
                return;
            }
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "The agent did not show its prompt: {:?}",
                row.agent_status
            );
            thread::sleep(Duration::from_millis(40));
        }
    }
}

fn settings(name: &str, links: &[u64]) -> Settings {
    Settings {
        name: name.into(),
        purpose: "Ship the storefront on Friday.".into(),
        links: links
            .iter()
            .map(|&id| Link {
                key: Key::here(id),
                read_only: false,
            })
            .collect(),
    }
}

pub(super) fn keys(view: &View) -> Vec<u64> {
    view.members
        .iter()
        .map(|member| member.agent.key.session)
        .collect()
}

fn exercise(root: &Path) -> Result<()> {
    let mut desk = Desk::new(root)?;
    starting_needs_a_child_and_saves_all_or_nothing(&mut desk);
    let lead = desk.saved_by_two_children();
    children_and_links_keep_their_rules(&mut desk, lead);
    messages_go_only_after_a_review(&mut desk, lead)?;
    a_hidden_profile_waits_until_someone_restores_it(&mut desk, lead)?;
    reviews_and_receipts_stay_with_their_device(&mut desk, lead)?;
    a_role_change_keeps_the_session(&mut desk, lead);
    a_result_goes_to_one_agent(&mut desk);
    #[cfg(feature = "reach-setup")]
    {
        a_paired_device_sees_only_what_is_shared(&mut desk, root)?;
        a_paired_computer_hires_within_what_it_may(&mut desk)?;
    }
    fs::write(root.join("completed"), b"")?;
    Ok(())
}

/// CHT-05: the session of a hidden CLI profile keeps its links and what was
/// said, and it asks and sends nothing.
fn a_hidden_profile_waits_until_someone_restores_it(desk: &mut Desk, lead: u64) -> Result<()> {
    let id = desk.work.id.clone();
    let choose = |choice| local::offers::choose(Provider::Codex, &id, choice);
    let ask = Request::Ask {
        lead,
        text: "What is ready now?".into(),
        only: None,
        answer: false,
    };
    let prepare = Request::Prepare {
        lead,
        only: None,
        from: None,
        text: "Check the release".into(),
    };
    let before = desk.view(lead);
    assert!(!before.lead.missing);
    choose(ProfileChoice::Hide)?;
    let hidden = desk.view(lead);
    assert!(hidden.lead.missing);
    assert_eq!(keys(&hidden), keys(&before));
    assert_eq!(hidden.turns.len(), before.turns.len());
    assert_eq!(desk.refusal(ask.clone()), MISSING);
    assert_eq!(desk.refusal(prepare), MISSING);
    choose(ProfileChoice::Offer)?;
    assert!(!desk.view(lead).lead.missing);
    assert_eq!(desk.ask(ask), Response::Done);
    Ok(())
}

/// GEN-09, GEN-19 to GEN-21: at least one child, and nothing half made.
fn starting_needs_a_child_and_saves_all_or_nothing(desk: &mut Desk) {
    let empty = desk.create("Friday release", &[], Vec::new());
    assert_eq!(
        empty,
        Response::Refused {
            text: CHILD_REQUIRED.into()
        }
    );
    let unnamed = desk.child(" ", false);
    let response = desk.create("Friday release", &[], vec![unnamed]);
    assert_eq!(
        response,
        Response::Refused {
            text: NAME_CHILD.into()
        }
    );
    let mut other = desk.child("Review the export", false);
    other.account = desk.personal.clone();
    let good = desk.child("Fix the export", false);
    let response = desk.create("Friday release", &[], vec![good.clone(), other]);
    assert_eq!(
        response,
        Response::Refused {
            text: CHILD_ACCOUNT.into()
        }
    );
    let gone = desk.create("Friday release", &[99], vec![good]);
    assert_eq!(gone, Response::Refused { text: GONE.into() });
    assert!(desk.host.sessions.is_empty(), "Nothing started.");
    let Response::Leads { leads, .. } = desk.ask(Request::List) else {
        panic!("a list");
    };
    assert!(leads.is_empty());
}

impl Desk {
    /// GEN-09: two children start with it, one of them for reading only.
    fn saved_by_two_children(&mut self) -> u64 {
        let children = vec![
            self.child("Fix the export", false),
            self.child("Review the export", true),
        ];
        let response = self.create("Friday release", &[], children);
        let lead = self.saved(response);
        assert_eq!(self.host.sessions.len(), 3);
        let view = self.view(lead);
        assert_eq!(view.lead.name, "Friday release");
        assert_eq!(view.lead.revision, 1);
        let titles: Vec<_> = view.members.iter().map(|m| &m.agent.title).collect();
        assert_eq!(titles, ["Fix the export", "Review the export"]);
        assert_eq!(view.members[1].agent.closed, Some(Closed::ReadOnly));
        let groups = self.host.groups.read().unwrap().clone();
        let row = self.host.cli[&lead].live();
        assert_eq!(groups.title(&row), "Friday release");
        lead
    }
}

/// GEN-11, GEN-13, GEN-21: who can be linked, and old answers count for nothing.
fn children_and_links_keep_their_rules(desk: &mut Desk, lead: u64) {
    let ordinary = desk.agent(&desk.work.clone());
    let personal = desk.agent(&desk.personal.clone());
    let Response::Choices { agents, .. } = desk.ask(Request::Choices {
        lead: Some(lead),
        account: None,
    }) else {
        panic!("choices");
    };
    let offered: Vec<_> = agents.iter().map(|agent| agent.key.session).collect();
    assert!(offered.contains(&ordinary));
    assert!(!offered.contains(&personal), "Another account.");
    assert!(!offered.contains(&lead), "A Geni session leads no other.");
    let children = keys(&desk.view(lead));
    let save = |revision, links: &[u64]| Request::Save {
        lead,
        revision,
        settings: settings("Friday release", links),
        children: Vec::new(),
    };
    assert_eq!(desk.refusal(save(1, &[])), CHILD_REQUIRED);
    assert_eq!(desk.refusal(save(1, &[personal])), GONE);
    assert_eq!(desk.refusal(save(0, &[ordinary])), CHANGED);
    let links = [children[0], ordinary];
    let response = desk.ask(save(1, &links));
    assert_eq!(desk.saved(response), lead);
    assert_eq!(keys(&desk.view(lead)), links);
    // The stale editor changes nothing.
    assert_eq!(desk.refusal(save(1, &[children[0]])), CHANGED);
    // Converting the only child of another session is refused.
    let response = desk.create("Export audit", &[children[1]], Vec::new());
    desk.saved(response);
    let convert = Request::Save {
        lead: children[1],
        revision: 0,
        settings: settings("Another lead", &[ordinary]),
        children: Vec::new(),
    };
    let words = desk.refusal(convert);
    assert!(
        words.starts_with("This is the only child of Export audit."),
        "{words}"
    );
}

/// GEN-10, MSG-02, MSG-08, MSG-12 to MSG-14.
fn messages_go_only_after_a_review(desk: &mut Desk, lead: u64) -> Result<()> {
    let view = desk.view(lead);
    let members = keys(&view);
    for &id in members.iter().chain([&lead]) {
        desk.rests(id);
    }
    let one = Key::here(members[0]);
    let prepare = |only: Option<Key>, text: &str| Request::Prepare {
        lead,
        only,
        from: None,
        text: text.into(),
    };
    let revision = desk.view(lead).lead.revision;
    let pause = Request::Pause {
        lead,
        revision,
        paused: true,
    };
    assert_eq!(desk.ask(pause.clone()), Response::Done);
    assert_eq!(desk.refusal(pause), CHANGED);
    let refused = desk.refusal(prepare(None, "Check the release"));
    assert_eq!(refused, "Resume this Geni session before sending.");
    let resume = Request::Pause {
        lead,
        revision: revision + 1,
        paused: false,
    };
    assert_eq!(desk.ask(resume), Response::Done);
    // A question reads the reports and sends nothing.
    let ask = Request::Ask {
        lead,
        text: "What is ready?".into(),
        only: None,
        answer: false,
    };
    assert_eq!(desk.ask(ask), Response::Done);
    let turn = desk.view(lead).turns.pop().context("No turn")?;
    assert_eq!(turn.asked, "What is ready?");
    assert_eq!(turn.items.len(), 2);
    let Response::Review { review } = desk.ask(prepare(None, "Check the release")) else {
        panic!("a review");
    };
    assert_eq!(review.agents.len(), 2);
    assert!(review.agents.iter().all(|row| row.chosen));
    assert!(review.agents[0].text.starts_with("Check the release\n"));
    let message = |text: &str| Message {
        key: one.clone(),
        text: text.into(),
    };
    let send = |ticket: &str, messages: Vec<Message>| Request::Send {
        ticket: ticket.into(),
        messages,
    };
    for nothing in ["  ", "\u{200b}"] {
        let empty = desk.refusal(send(&review.ticket, vec![message(nothing)]));
        assert_eq!(empty, togle_session::team::EMPTY);
    }
    let long = "x".repeat(togle_session::team::MESSAGE + 1);
    let refused = desk.refusal(send(&review.ticket, vec![message(&long)]));
    assert_eq!(refused, togle_session::team::LONG);
    // A review older than 15 minutes needs a new look.
    let held = desk.host.leading.reviews.get_mut(&review.ticket).unwrap();
    held.made = Instant::now()
        .checked_sub(Duration::from_secs(REVIEW))
        .context("The clock is too young")?;
    let expired = desk.refusal(send(&review.ticket, vec![message("Run the checks")]));
    assert_eq!(expired, EXPIRED);
    // Pausing, even with a resume after it, ends an open review.
    let Response::Review { review } = desk.ask(prepare(Some(one.clone()), "Run the checks")) else {
        panic!("a review");
    };
    let revision = desk.view(lead).lead.revision;
    for (revision, paused) in [(revision, true), (revision + 1, false)] {
        let request = Request::Pause {
            lead,
            revision,
            paused,
        };
        assert_eq!(desk.ask(request), Response::Done);
    }
    let stale = desk.refusal(send(&review.ticket, vec![message("Run the checks")]));
    assert_eq!(stale, "Open the message review again.");
    let check = Request::Check {
        ticket: review.ticket.clone(),
        chosen: vec![one.clone()],
    };
    let Response::Checked { problem } = desk.ask(check) else {
        panic!("a check");
    };
    assert!(problem.unwrap().refresh, "What someone wrote goes on.");
    let Response::Review { review } = desk.ask(prepare(Some(one.clone()), "Run the checks")) else {
        panic!("a review");
    };
    let check = Request::Check {
        ticket: review.ticket.clone(),
        chosen: vec![one.clone()],
    };
    assert_eq!(desk.ask(check), Response::Checked { problem: None });
    // Geni is off on this computer. The open review sends nothing.
    desk.host.control.run(Keep::Enable { on: false }, 1)?;
    let off = desk.refusal(send(&review.ticket, vec![message("Run the checks")]));
    assert_eq!(off, OFF);
    assert_eq!(desk.refusal(prepare(None, "Check the release")), OFF);
    desk.host.control.run(Keep::Enable { on: true }, 1)?;
    // Only what a person can see goes out.
    let words = "Run\u{200b} the checks\u{e0041}";
    let sent = desk.ask(send(&review.ticket, vec![message(words)]));
    let Response::Sent { turn, open, .. } = sent else {
        panic!("sent, got {sent:?}");
    };
    assert!(!open, "It has a receipt.");
    // It counts once.
    let again = desk.refusal(send(&review.ticket, vec![message("Run the checks")]));
    assert_eq!(again, "Open the message review again.");
    let started = Instant::now();
    loop {
        let turns = desk.view(lead).turns;
        let talk = turns.iter().find(|row| row.id == turn).context("No turn")?;
        let Said::Sent { receipt, text } = &talk.items[0].said else {
            panic!("a message");
        };
        assert_eq!(text, "Run the checks");
        if *receipt == Receipt::Received {
            break;
        }
        ensure!(
            matches!(receipt, Receipt::Queued | Receipt::Sending),
            "{receipt:?}"
        );
        ensure!(
            started.elapsed() < Duration::from_secs(20),
            "It never arrived"
        );
        thread::sleep(Duration::from_millis(40));
    }
    // Read only for all workers stops messages, not questions.
    let policy = Request::Workers {
        read_only: Some(true),
    };
    assert_eq!(desk.ask(policy), Response::Workers { read_only: true });
    assert_eq!(desk.refusal(prepare(None, "Check the release")), READ_ONLY);
    assert!(desk.view(lead).read_only);
    let policy = Request::Workers {
        read_only: Some(false),
    };
    assert_eq!(desk.ask(policy), Response::Workers { read_only: false });

    // "Worker access" in Settings is the same choice.
    for (access, read_only) in [
        (WorkerAccess::ReadOnly, true),
        (WorkerAccess::AskFirst, false),
    ] {
        desk.host.control.run(Keep::Workers { access }, 1)?;
        assert_eq!(desk.view(lead).read_only, read_only);
        let policy = Request::Workers { read_only: None };
        assert_eq!(desk.ask(policy), Response::Workers { read_only });
        if read_only {
            assert_eq!(desk.refusal(prepare(None, "Check the release")), READ_ONLY);
        }
    }
    Ok(())
}

/// MSG-03: the result of one agent goes to one other, unless someone chooses
/// more. The agent it comes from is not among them.
fn a_result_goes_to_one_agent(desk: &mut Desk) {
    let names = ["Storefront", "Release checks", "Release notes"];
    let children = names.map(|name| desk.child(name, name == "Release checks"));
    let response = desk.create("Hand off", &[], children.to_vec());
    let lead = desk.saved(response);
    let members = keys(&desk.view(lead));
    desk.rests(lead);
    let prepare = Request::Prepare {
        lead,
        only: None,
        from: Some(Key::here(members[2])),
        text: String::new(),
    };
    let chosen = |desk: &mut Desk, request: &Request| {
        let Response::Review { review } = desk.ask(request.clone()) else {
            panic!("a review");
        };
        assert_eq!(review.from.unwrap().key, Key::here(members[2]));
        let rows = review.agents.into_iter();
        let rows = rows.map(|row| (row.agent.key.session, row.chosen));
        rows.collect::<Vec<_>>()
    };
    let rows = chosen(desk, &prepare);
    assert_eq!(rows, [(members[0], true), (members[1], false)]);
    let save = Request::Save {
        lead,
        revision: 1,
        settings: settings("Hand off", &members),
        children: Vec::new(),
    };
    assert_eq!(desk.ask(save), Response::Saved { lead });
    let rows = chosen(desk, &prepare);
    assert_eq!(rows, [(members[0], true), (members[1], false)]);
}

/// MSG-12: read only for all workers, a review on one device, nothing for half
/// a review, and a message that may not arrive is never sent again.
fn reviews_and_receipts_stay_with_their_device(desk: &mut Desk, lead: u64) -> Result<()> {
    // A new child obeys the policy for workers.
    let policy = |read_only| Request::Workers {
        read_only: Some(read_only),
    };
    assert_eq!(
        desk.ask(policy(true)),
        Response::Workers { read_only: true }
    );
    let children = vec![desk.child("Release notes", false)];
    let response = desk.create("Release", &[], children);
    assert_eq!(
        response,
        Response::Refused {
            text: RESTRICTED.into()
        }
    );
    assert_eq!(
        desk.ask(policy(false)),
        Response::Workers { read_only: false }
    );

    let member = keys(&desk.view(lead))[0];
    desk.rests(member);
    // A question of the agent takes the place of its prompt.
    desk.types(member, "trust");
    desk.asks(member);
    let one = Key::here(member);
    let prepare = Request::Prepare {
        lead,
        only: Some(one.clone()),
        from: None,
        text: "Run the checks again".into(),
    };
    let Response::Review { review } = desk.ask(prepare) else {
        panic!("a review");
    };
    // The phone did not open this review.
    let check = || Request::Check {
        ticket: review.ticket.clone(),
        chosen: vec![one.clone()],
    };
    let phone = paired(true, &desk.folder, true, false);
    let response = desk.host.geni_session_request(&phone, check())?;
    let Response::Checked { problem } = response else {
        panic!("a check");
    };
    assert_eq!(problem.unwrap().text, "Open the message review again.");
    // One agent that can't get it stops the message to every other.
    let message = |session, text: &str| Message {
        key: Key::here(session),
        text: text.into(),
    };
    let before = desk.view(lead).turns.len();
    let response = desk.ask(Request::Send {
        ticket: review.ticket.clone(),
        messages: vec![
            message(member, "Run the checks again"),
            message(999, "And you"),
        ],
    });
    assert!(matches!(response, Response::Refused { .. }), "{response:?}");
    assert_eq!(desk.view(lead).turns.len(), before, "Nothing was sent.");
    let response = desk.ask(Request::Send {
        ticket: review.ticket.clone(),
        messages: vec![message(member, "Run the checks again")],
    });
    let Response::Sent { turn, .. } = response else {
        panic!("sent, got {response:?}");
    };
    assert_eq!(desk.receipt(lead, &turn), Receipt::Queued);
    // Pausing ends the wait. The message is not sent again.
    let pause = |desk: &mut Desk, paused| {
        let revision = desk.view(lead).lead.revision;
        let request = Request::Pause {
            lead,
            revision,
            paused,
        };
        assert_eq!(desk.ask(request), Response::Done);
    };
    pause(desk, true);
    let lost = Receipt::Unconfirmed { dismissed: false };
    assert_eq!(desk.receipt(lead, &turn), lost);
    pause(desk, false);
    assert_eq!(desk.receipt(lead, &turn), lost);
    let dismiss = Request::Dismiss {
        lead,
        turn: turn.clone(),
        key: one.clone(),
    };
    assert_eq!(desk.ask(dismiss), Response::Done);
    let dismissed = Receipt::Unconfirmed { dismissed: true };
    assert_eq!(desk.receipt(lead, &turn), dismissed);
    desk.types(member, "yes");
    Ok(())
}

/// GEN-03, GEN-13: going back keeps the session and its history.
fn a_role_change_keeps_the_session(desk: &mut Desk, lead: u64) {
    let revision = desk.view(lead).lead.revision;
    let stale = Request::Return {
        lead,
        revision: revision - 1,
    };
    assert_eq!(desk.refusal(stale), CHANGED);
    let returning = Request::Return { lead, revision };
    assert_eq!(desk.ask(returning), Response::Done);
    assert!(
        desk.host.cli.contains_key(&lead),
        "The agent keeps running."
    );
    assert_eq!(desk.refusal(Request::Open { lead }), CHANGED);
}

fn paired(phone: bool, folder: &str, writes: bool, starts: bool) -> Asker {
    Asker::paired(PairedAsker {
        id: if phone { "phone-1" } else { "laptop-1" }.into(),
        phone,
        #[cfg(feature = "reach-setup")]
        folder: crate::reach_setup::SharedFolder::test(std::path::Path::new(folder)),
        #[cfg(not(feature = "reach-setup"))]
        folder: folder.into(),
        writes,
        starts,
        devices: vec![togle_session::FromDevice {
            device: "phone-1".into(),
            membership: 1,
        }],
    })
}

/// GEN-12: a device that sees fewer folders neither learns of the other
/// agents nor takes them out.
#[cfg(feature = "reach-setup")]
fn a_paired_device_sees_only_what_is_shared(desk: &mut Desk, root: &Path) -> Result<()> {
    let private = root.join("private");
    fs::create_dir(&private)?;
    let mut hidden = desk.child("Release checks", true);
    hidden.folder = private.canonicalize()?.display().to_string();
    let children = vec![desk.child("Storefront", false), hidden];
    let response = desk.create("Restricted", &[], children);
    let lead = desk.saved(response);
    let all = keys(&desk.view(lead));
    for &id in all.iter().chain([&lead]) {
        desk.rests(id);
    }
    let ask = Request::Ask {
        lead,
        text: "What is ready?".into(),
        only: None,
        answer: false,
    };
    assert_eq!(desk.ask(ask), Response::Done);

    let phone = paired(true, &desk.folder, true, true);
    let open =
        |desk: &mut Desk, who: &Asker| match desk.host.serve(who.clone(), Request::Open { lead }) {
            Response::Open { view } => *view,
            other => panic!("Expected a view, got {other:?}"),
        };
    let view = open(desk, &phone);
    assert_eq!(keys(&view), [all[0]]);
    assert!(view.hidden && view.writes);
    assert_eq!(view.lead.members, [Key::here(all[0])]);
    assert!(view.turns.is_empty(), "A turn that names a hidden agent.");
    let save = |revision, links: &[u64]| Request::Save {
        lead,
        revision,
        settings: settings("Restricted", links),
        children: Vec::new(),
    };
    // The hidden agent can't be named, and a message can't reach it.
    let response = desk.host.serve(phone.clone(), save(1, &all));
    assert_eq!(response, Response::Refused { text: GONE.into() });
    let prepare = Request::Prepare {
        lead,
        only: None,
        from: None,
        text: "Run the checks".into(),
    };
    let Response::Review { review } = desk.host.serve(phone.clone(), prepare) else {
        panic!("a review");
    };
    assert_eq!(review.agents.len(), 1);
    let send = Request::Send {
        ticket: review.ticket,
        messages: vec![Message {
            key: Key::here(all[1]),
            text: "Run the checks".into(),
        }],
    };
    let response = desk.host.serve(phone.clone(), send);
    assert!(matches!(response, Response::Refused { .. }), "{response:?}");
    // It takes out what it sees. The hidden one stays, read only, and counts
    // as the child that the session needs.
    let response = desk.host.serve(phone.clone(), save(1, &[]));
    assert_eq!(response, Response::Saved { lead });
    let view = desk.view(lead);
    assert_eq!(keys(&view), [all[1]]);
    assert!(view.members[0].read_only);
    assert!(keys(&open(desk, &phone)).is_empty());
    // A session in a folder that is not shared does not exist for it.
    let elsewhere = paired(
        true,
        &private.canonicalize()?.display().to_string(),
        true,
        true,
    );
    let Response::Leads { leads, .. } = desk.host.serve(elsewhere.clone(), Request::List) else {
        panic!("a list");
    };
    assert!(leads.is_empty());
    let response = desk.host.serve(elsewhere, Request::Open { lead });
    assert!(matches!(response, Response::Refused { .. }), "{response:?}");
    // Without terminal input it only reads.
    let looks = paired(true, &desk.folder, false, false);
    assert!(!open(desk, &looks).writes);
    let revision = desk.view(lead).lead.revision;
    let pause = Request::Pause {
        lead,
        revision,
        paused: true,
    };
    let response = desk.host.serve(looks, pause);
    assert!(matches!(response, Response::Refused { .. }), "{response:?}");
    Ok(())
}

/// GEN-02, GEN-19: an agent that starts for a session of another computer.
#[cfg(feature = "reach-setup")]
fn a_paired_computer_hires_within_what_it_may(desk: &mut Desk) -> Result<()> {
    let hire = Request::Hire {
        account: desk.work.clone(),
        folder: String::new(),
        title: "Review the export".into(),
        mark: "a1".into(),
    };
    let before = desk.host.sessions.len();
    let typing = paired(false, &desk.folder, true, false);
    for request in [hire.clone(), Request::Places] {
        let response = desk.host.serve(typing.clone(), request);
        assert!(matches!(response, Response::Refused { .. }), "{response:?}");
    }
    let outside = Request::Hire {
        account: desk.work.clone(),
        folder: "..".into(),
        title: "Outside".into(),
        mark: "a2".into(),
    };
    let laptop = paired(false, &desk.folder, true, true);
    let response = desk.host.serve(laptop.clone(), outside);
    assert!(matches!(response, Response::Refused { .. }), "{response:?}");
    assert_eq!(desk.host.sessions.len(), before, "Nothing started.");
    let Response::Places { folders, .. } = desk.host.serve(laptop.clone(), Request::Places) else {
        panic!("places");
    };
    assert_eq!(folders[0], "");
    let Response::Hired { agent } = desk.host.serve(laptop.clone(), hire.clone()) else {
        panic!("an agent");
    };
    assert_eq!(agent.title, "Review the export");
    assert_eq!(desk.host.sessions.len(), before + 1);
    let release = |mark: &str| Request::Release { mark: mark.into() };
    let other = paired(true, &desk.folder, true, true);
    desk.host.serve(other, release("a1"));
    let kept = desk.host.sessions.len();
    assert_eq!(kept, before + 1, "Another device ends nothing.");
    assert_eq!(
        desk.host.serve(laptop.clone(), release("a1")),
        Response::Done
    );
    assert_eq!(desk.host.sessions.len(), before);

    // The computer that asked gave up before its request arrived here.
    let back = desk.host.serve(laptop.clone(), release("b2"));
    assert_eq!(back, Response::Done);
    let mut late = hire;
    let Request::Hire { mark, .. } = &mut late else {
        panic!("a hire");
    };
    *mark = "b2".into();
    let response = desk.host.serve(laptop, late);
    assert!(matches!(response, Response::Refused { .. }), "{response:?}");
    assert_eq!(desk.host.sessions.len(), before, "Nothing started late.");
    Ok(())
}
