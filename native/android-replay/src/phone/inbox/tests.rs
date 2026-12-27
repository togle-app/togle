use super::*;
use crate::phone::chat_draft::Drafts;
use eframe::egui::accesskit::{Action, ActionRequest, Node, NodeId};
use std::panic::{AssertUnwindSafe, catch_unwind};
use togle_native_reach::{ProjectInbox, ProjectInboxAgent, ProjectInboxItem};
use togle_native_terminal::{
    areas::talk,
    pages::accounts::{
        Area,
        scope::{Access, Reader, Recipient, Source, Sources, recipients},
    },
    theme,
    ui::group::Origin,
};
use togle_session::{InboxNote, InboxTarget, InboxTurn, InboxUpdateRef};

fn report() -> ProjectInbox {
    let source = InboxTarget {
        job: 7,
        version: 3,
        update: None,
    };
    let target = InboxTarget {
        update: Some(InboxUpdateRef {
            job: 7,
            checked_at: 10,
            published_run: Some(9),
            index: 0,
            version: 1,
        }),
        ..source
    };
    let access = |target| InboxAccess {
        target,
        grant: "approved".into(),
    };
    ProjectInbox {
        items: vec![ProjectInboxItem {
            checked_at: Some(10),
            title: "Review dates".into(),
            next: "Check the deadline".into(),
            urgent: true,
            source: "Email · Project".into(),
            access: Some(access(target)),
            ..ProjectInboxItem::default()
        }],
        agents: vec![ProjectInboxAgent {
            source: "Email · Project".into(),
            access: access(source),
        }],
        ..ProjectInbox::default()
    }
}

fn discussion() -> InboxDiscussion {
    InboxDiscussion {
        channel: "thread".into(),
        revision: "latest".into(),
        can_ask: true,
        note: Some(InboxNote::default()),
        ..InboxDiscussion::default()
    }
}

fn answer() -> DeviceInboxResult {
    DeviceInboxResult::Discussion(discussion())
}

/// The same with a reply that its computer keeps.
fn with_reply(words: &str, version: u64) -> InboxDiscussion {
    InboxDiscussion {
        note: Some(InboxNote {
            reply: words.into(),
            version,
            ..InboxNote::default()
        }),
        ..discussion()
    }
}

/// The agent of the report, as the lists of the accounts have it.
fn reader(host: &str, online: bool) -> Recipient {
    let source = Source {
        account: "Project".into(),
        service: Service::Email,
        reader: Reader {
            host: host.into(),
            host_name: "Studio PC".into(),
            ..Reader::default()
        },
        version: "Email".into(),
        access: Access::Full,
        online,
        issue: None,
        stale: false,
    };
    let sources = Sources {
        sources: vec![source],
        ..Sources::default()
    };
    recipients(&sources, Area::Inbox).remove(0)
}

/// The page on a phone, with the labels that it offers.
struct Screen {
    ctx: egui::Context,
    inbox: Inbox,
    data: ProjectInbox,
    nodes: Vec<(NodeId, Node)>,
    ready: bool,
    shared: Sharing,
    /// The task that the computer shares with the phone.
    shares: Option<u64>,
    /// The computer keeps its calendars from the phone.
    withheld: bool,
    /// The phone can put meetings into a calendar.
    plans: bool,
    /// The computer stopped to answer.
    away: bool,
    /// The page draws nothing of itself.
    only_sheet: bool,
    /// What the computer says when the phone looks for news of the open
    /// message by itself. That happens in any frame of a slow test.
    news: Option<InboxDiscussion>,
}

impl Screen {
    fn new() -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        theme::apply(&ctx);
        Self {
            ctx,
            inbox: Inbox::default(),
            data: report(),
            nodes: Vec::new(),
            ready: true,
            shared: Sharing::Some,
            shares: None,
            withheld: false,
            plans: false,
            away: false,
            only_sheet: false,
            news: None,
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> Option<Effect> {
        self.frame_of("desktop", events)
    }

    fn frame_of(&mut self, host: &str, events: Vec<egui::Event>) -> Option<Effect> {
        let mut effect = None;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(350.0, 710.0),
            )),
            events,
            ..Default::default()
        };
        let (inbox, data, only_sheet) = (&mut self.inbox, &self.data, self.only_sheet);
        let (shares, withheld) = (self.shares, self.withheld);
        let agent = inbox.agent().filter(|(on, access)| {
            let mut agents = data.agents.iter();
            *on == host && agents.any(|one| one.access == **access)
        });
        let agent = agent.map(|_| reader(host, !self.away));
        let around = Around {
            ready: self.ready,
            shared: self.shared,
            offer_setup: true,
            offer: &|(_, computer), _| withheld.then(|| crate::phone::meetings::withheld(computer)),
            plans: self.plans,
            has_task: &|_, id| shares == Some(id),
            name: "Geni",
            agent: agent.as_ref(),
        };
        let output = self.ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let origin = Origin {
                    id: host,
                    name: "Work",
                    preparation: false,
                };
                let report = InboxList::collect([(origin, data)]);
                let checks = data.checks.iter().map(|check| Check {
                    device: host,
                    computer: "Work",
                    server: false,
                    away: false,
                    check,
                    rows: 0,
                });
                let checks: Vec<_> = checks.collect();
                if only_sheet {
                    let shown = data::shown(inbox, ui, &report, &checks, &around);
                    return sheets::show(inbox, ctx, &shown);
                }
                let next = show(inbox, ui, &report, &checks, &around);
                effect = next.or(effect.take());
            });
        });
        if let Some(update) = output.platform_output.accesskit_update {
            self.nodes = update.nodes;
        }
        if let Some(news) = &self.news
            && let Some(Effect::Message(host, look)) = &effect
            && matches!(look.command, InboxCommand::Read)
        {
            let news = DeviceInboxResult::Discussion(news.clone());
            self.inbox.receive(host, look.clone(), news).unwrap();
            return None;
        }
        effect
    }

    /// The computer answers with this from now on.
    fn answers(&mut self, request: DeviceInboxRequest, view: InboxDiscussion) {
        self.news = Some(view.clone());
        let view = DeviceInboxResult::Discussion(view);
        self.inbox.receive("desktop", request, view).unwrap();
    }

    fn rest(&mut self) -> Option<Effect> {
        let mut effect = None;
        for _ in 0..3 {
            effect = self.frame(Vec::new()).or(effect);
        }
        effect
    }

    fn sees(&self, words: &str) -> bool {
        let mut texts = self.nodes.iter();
        texts.any(|(_, node)| {
            let text = node.label().or_else(|| node.value());
            text.is_some_and(|text| text.contains(words))
        })
    }

    /// The control whose name has these words.
    #[track_caller]
    fn find(&self, words: &str) -> (NodeId, egui::Pos2) {
        let found = self.nodes.iter().find(|(_, node)| {
            node.supports_action(Action::Click)
                && !node.is_disabled()
                && node.label().is_some_and(|label| label.contains(words))
        });
        let (id, node) = found.unwrap_or_else(|| {
            let labels = self.nodes.iter().filter_map(|(_, node)| node.label());
            panic!("no {words}: {:?}", labels.collect::<Vec<_>>())
        });
        let bounds = node.bounds().expect("a place on the screen");
        let x = (bounds.x0 + bounds.x1) / 2.;
        let y = (bounds.y0 + bounds.y1) / 2.;
        (*id, egui::pos2(x as f32, y as f32))
    }

    #[track_caller]
    fn press(&mut self, words: &str) -> Option<Effect> {
        let target = self.find(words).0;
        let request = ActionRequest {
            action: Action::Click,
            target,
            data: None,
        };
        let effect = self.frame(vec![egui::Event::AccessKitActionRequest(request)]);
        self.rest().or(effect)
    }

    fn pointer(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// Opens the message and takes what its computer keeps with it.
    fn open(&mut self) -> DeviceInboxRequest {
        self.rest();
        let Some(Effect::Message(host, request)) = self.press("Review dates").or(self.rest())
        else {
            panic!("the message is read")
        };
        assert_eq!(host, "desktop");
        assert!(matches!(request.command, InboxCommand::Read));
        request
    }
}

#[test]
fn the_connections_of_the_inbox_are_in_the_settings() {
    let mut screen = Screen::new();
    screen.rest();
    assert!(matches!(
        screen.press("Inbox connections"),
        Some(Effect::Connections)
    ));
}

#[test]
fn an_empty_inbox_offers_setup_without_an_unsolicited_write() {
    let mut screen = Screen::new();
    screen.data.items.clear();
    screen.rest();
    assert!(screen.sees("No messages yet"));
    assert!(!screen.sees("Set up email with Geni"));
    screen.data.agents.clear();
    assert!(screen.rest().is_none());
    assert!(matches!(
        screen.press("Set up email with Geni"),
        Some(Effect::Setup(_))
    ));
}

#[test]
fn without_a_shared_inbox_it_leads_to_the_connections() {
    let mut screen = Screen::new();
    (screen.data.items, screen.data.agents) = Default::default();
    screen.shared = Sharing::Checking;
    screen.rest();
    assert!(screen.sees("Checking your accounts") && !screen.sees("No shared inbox"));
    screen.shared = Sharing::Nothing;
    screen.rest();
    assert!(screen.sees("No shared inbox") && !screen.sees("Set up email with Geni"));
    assert!(matches!(
        screen.press("Shared connections"),
        Some(Effect::Connections)
    ));
}

#[test]
fn a_failed_check_leads_to_the_status_of_the_sources() {
    use togle_session::{JobState, Service, group_reports::CheckStatus};
    let mut screen = Screen::new();
    screen.data.agents.clear();
    screen.data.items.clear();
    screen.data.checks.push(CheckStatus {
        source: "Email · Project".into(),
        service: Service::Email,
        state: Some(JobState::Failed),
        enabled: false,
        checked_at: Some(100),
        next_at: None,
        partial: false,
        assignment: 0,
        job: None,
        paused: false,
        github: None,
        held: true,
    });
    assert!(screen.data.valid());
    screen.rest();
    assert!(!screen.sees("Set up email with Geni"));
    assert!(matches!(
        screen.press("The last Email check on Work failed."),
        Some(Effect::Status)
    ));
}

#[test]
fn a_phone_opens_the_right_update_and_asks_for_a_private_draft() {
    let mut screen = Screen::new();
    let request = screen.open();
    assert_eq!(Some(&request.access), screen.data.items[0].access.as_ref());
    assert!(
        !screen
            .inbox
            .receive("another", request.clone(), answer())
            .unwrap()
    );
    screen.answers(request.clone(), discussion());
    screen.rest();
    let Some(Effect::Message(_, draft)) = screen.press("Draft with Geni") else {
        panic!("request draft")
    };
    assert!(
        matches!(draft.command, InboxCommand::Ask { draft: true, ref revision, .. } if revision == "latest")
    );
    assert_eq!(draft.access, request.access);
    let mut view = discussion();
    view.turns = vec![InboxTurn {
        role: InboxRole::Draft,
        text: "Private reply".into(),
        at: 10,
        run: Some(9),
    }];
    screen.answers(draft, view);
    screen.rest();
    assert!(screen.sees("Private reply"));
    screen.data.items[0].access = None;
    screen.data.agents.clear();
    screen.rest();
    assert!(!screen.sees("Private reply"));
    assert!(screen.inbox.selected().is_none());
    assert!(!screen.inbox.receive("desktop", request, answer()).unwrap());
    screen.press("Review dates");
    assert!(screen.sees("Summary only"));
    assert!(screen.inbox.selected().is_none());
}

#[test]
fn a_message_makes_one_task_with_the_permission_that_opened_it() {
    let mut screen = Screen::new();
    let request = screen.open();
    // Nothing says yet whether the message has a task.
    assert!(!screen.sees("Make task"));
    let inbox = &mut screen.inbox;
    inbox.receive("desktop", request, answer()).unwrap();
    screen.rest();
    let Some(Effect::MakeTask(origin)) = screen.press("Make task") else {
        panic!("the form of a new task")
    };
    assert_eq!(origin.host, "desktop");
    assert_eq!(Some(&origin.access), screen.data.items[0].access.as_ref());
    assert_eq!(origin.subject, "Review dates");
    assert!(!origin.taken);

    // Its task opens once the computer shares it.
    let mut screen = Screen::new();
    let request = screen.open();
    let mut view = discussion();
    view.task = Some(5);
    let result = DeviceInboxResult::Discussion(view);
    screen.inbox.receive("desktop", request, result).unwrap();
    screen.rest();
    let Some(Effect::MakeTask(origin)) = screen.press("Make task") else {
        panic!("the form says that it has a task")
    };
    assert!(origin.taken);
    screen.shares = Some(5);
    screen.rest();
    assert!(!screen.sees("Make task"));
    let opened = screen.press("Open task");
    assert!(matches!(opened, Some(Effect::OpenTask(host, 5)) if host == "desktop"));
}

/// The agent of a message reads only that message. What needs a task list or a
/// calendar opens a form of the phone.
#[test]
fn the_third_suggestion_of_a_conversation_opens_a_form() {
    let talk = |source: &str, plans: bool, view: InboxDiscussion| {
        let mut screen = Screen::new();
        screen.data.items[0].source = source.into();
        screen.plans = plans;
        let request = screen.open();
        screen.answers(request, view);
        screen.rest();
        screen.press("Ask Geni here");
        screen
    };
    let mut screen = talk("Email · Project", true, discussion());
    assert!(screen.sees("Summarize this email") && !screen.sees("Create a task"));
    let asked = screen.press("Find a meeting time");
    assert!(matches!(asked, Some(Effect::FindTime(subject)) if subject == "Review dates"));
    let screen = talk("Email · Project", false, discussion());
    assert!(screen.sees("Draft a reply") && !screen.sees("Find a meeting time"));

    let mut screen = talk("Slack · Project", true, discussion());
    assert!(screen.sees("Summarize this thread") && !screen.sees("Find a meeting time"));
    let Some(Effect::MakeTask(origin)) = screen.press("Create a task") else {
        panic!("the form of a new task")
    };
    assert_eq!(origin.subject, "Review dates");
    let linked = InboxDiscussion {
        task: Some(5),
        ..discussion()
    };
    let screen = talk("Slack · Project", true, linked);
    assert!(!screen.sees("Create a task"));
}

/// Opens the message and puts these words into its reply.
fn replied(words: &str) -> Screen {
    let mut screen = Screen::new();
    let read = screen.open();
    screen.inbox.receive("desktop", read, answer()).unwrap();
    screen.rest();
    let paper = screen.inbox.paper().expect("the reply");
    paper.open = true;
    paper.reply = words.into();
    paper.typed();
    screen
}

/// The reply that a request saves, and the version that it replaces.
fn written(request: &DeviceInboxRequest) -> Option<(&str, u64)> {
    match &request.command {
        InboxCommand::Write { version, text } => Some((text.as_str(), *version)),
        _ => None,
    }
}

/// A message with these words in its reply, for which Geni wrote others.
fn improved(typed: &str) -> Screen {
    let mut screen = replied(typed);
    let early = screen.rest();
    let asked = screen.press("Improve draft").or(early);
    // The computer gets the words before the question about them.
    let write = next_request(&mut screen, asked);
    assert_eq!(written(&write), Some((typed, 0)));
    screen.answers(write, with_reply(typed, 1));
    let ask = next_request(&mut screen, None);
    let better = matches!(&ask.command, InboxCommand::Ask { draft: true, text, .. }
        if text.contains(typed));
    assert!(better, "{ask:?}");
    let mut view = with_reply(typed, 1);
    view.turns = vec![InboxTurn {
        role: InboxRole::Draft,
        text: "Friday works for us.".into(),
        at: 10,
        run: Some(9),
    }];
    screen.answers(ask, view);
    screen.rest();
    screen
}

#[test]
fn typed_words_stay_until_someone_takes_the_other_wording() {
    let reply = |screen: &mut Screen| screen.inbox.paper().unwrap().reply.clone();
    let mut screen = improved("Friday is fine");
    assert_eq!(reply(&mut screen), "Friday is fine");
    assert!(screen.sees("Geni suggests: “Friday works for us.”"));
    screen.press("Keep mine");
    assert_eq!(reply(&mut screen), "Friday is fine");
    assert!(!screen.sees("Geni suggests"));

    let mut screen = improved("Friday is fine");
    screen.press("Replace my draft");
    assert_eq!(reply(&mut screen), "Friday works for us.");
    assert!(!screen.sees("Geni suggests"));
    assert!(screen.sees("Draft added"));
    screen.press("Undo");
    assert_eq!(reply(&mut screen), "Friday is fine");

    // Words that came after the change are not taken back either.
    let mut screen = improved("Friday is fine");
    screen.press("Replace my draft");
    screen.inbox.paper().unwrap().reply += " Thanks!";
    screen.press("Undo");
    assert_eq!(reply(&mut screen), "Friday works for us. Thanks!");
}

#[test]
fn refreshing_while_pressing_an_update_cannot_open_a_different_thread() {
    for change in ["grant", "job", "revision", "revoked"] {
        let mut screen = Screen::new();
        screen.rest();
        let pos = screen.find("Review dates").1;
        screen.frame(vec![
            egui::Event::PointerMoved(pos),
            Screen::pointer(pos, true),
        ]);
        let access = screen.data.items[0].access.as_mut().unwrap();
        match change {
            "grant" => access.grant = "replacement".into(),
            "job" => access.target.version += 1,
            "revision" => access.target.update.as_mut().unwrap().version += 1,
            _ => screen.data.items[0].access = None,
        }
        assert!(screen.frame(vec![Screen::pointer(pos, false)]).is_none());
        assert!(screen.rest().is_none(), "{change}");
        assert!(screen.inbox.selected().is_none(), "{change}");
    }
}

#[test]
fn an_agent_of_manage_inbox_opens_only_the_exact_shared_source() {
    let mut screen = Screen::new();
    screen.rest();
    // Ask Geni lists the agents, and opens the one that someone chose.
    assert!(matches!(screen.press("Manage Inbox"), Some(Effect::Manage)));
    let access = screen.data.agents[0].access.clone();
    screen.inbox.open_agent("desktop", &access, true);
    let Some(Effect::Message(host, request)) = screen.rest() else {
        panic!("read agent")
    };
    assert_eq!(host, "desktop");
    assert_eq!(request.access, screen.data.agents[0].access);
    assert!(matches!(request.command, InboxCommand::Read));
}

/// Opens the agent of the report and takes its conversation.
fn open_agent(screen: &mut Screen, manage: bool, view: InboxDiscussion) {
    screen.rest();
    let access = screen.data.agents[0].access.clone();
    screen.inbox.open_agent("desktop", &access, manage);
    let effect = screen.rest();
    let request = next_request(screen, effect);
    screen.answers(request, view);
    screen.rest();
}

#[test]
fn the_panel_of_an_agent_asks_it_and_leads_back_to_the_list() {
    let mut screen = Screen::new();
    open_agent(&mut screen, true, discussion());
    for words in ["Project Inbox agent", "Studio PC", "Project · Inbox"] {
        assert!(screen.sees(words), "{words}");
    }
    let words = talk::suggestion(1).unwrap();
    let effect = screen.press(words);
    // The computer takes a draft only for one message.
    assert!(matches!(
        next_request(&mut screen, effect).command,
        InboxCommand::Ask { draft: false, ref text, .. } if text == words
    ));
    let controls = screen.press("Controls");
    assert!(matches!(controls, Some(Effect::Controls(_, true))));
    assert!(!screen.inbox.talks() && screen.inbox.selected().is_none());

    for (manage, name) in [
        (true, "Back to Manage Inbox"),
        (false, "Back to Inbox Geni"),
    ] {
        let mut screen = Screen::new();
        open_agent(&mut screen, manage, discussion());
        let back = screen.press(name);
        assert!(match back {
            Some(Effect::Agents(below)) => manage && below,
            Some(Effect::Geni) => !manage,
            _ => false,
        });
        assert!(!screen.inbox.reading() && screen.inbox.selected().is_none());
    }
}

#[test]
fn an_agent_that_is_away_or_not_shared_gets_no_question() {
    let mut screen = Screen::new();
    open_agent(&mut screen, false, discussion());
    screen.away = true;
    screen.rest();
    assert!(screen.sees("Reconnect Studio PC to continue here."));
    assert!(!screen.sees("Send to account agent"));
    screen.data.agents.clear();
    screen.rest();
    assert!(screen.sees("Agent access changed"));
    assert!(screen.inbox.selected().is_none());
    assert!(matches!(
        screen.press("Choose agent"),
        Some(Effect::Agents(false))
    ));
}

#[test]
fn what_an_agent_said_before_shows_with_the_first_press_and_is_read_with_the_next() {
    let mut view = discussion();
    view.earlier = Some("9".into());
    view.turns = vec![InboxTurn {
        role: InboxRole::Update,
        text: "Review dates\nCheck the deadline".into(),
        at: 10,
        run: None,
    }];
    let mut screen = Screen::new();
    open_agent(&mut screen, false, view);
    assert!(!screen.sees("Check the deadline"));
    let effect = screen.press("Show earlier messages");
    let earlier = |effect: &Option<Effect>| {
        matches!(effect, Some(Effect::Message(_, request))
            if matches!(request.command, InboxCommand::Earlier { .. }))
    };
    assert!(!earlier(&effect) && screen.sees("Check the deadline"));
    let mut effect = screen.press("Show earlier messages");
    for _ in 0..6 {
        if earlier(&effect) {
            return;
        }
        effect = screen.frame(Vec::new());
    }
    panic!("the part before was not read");
}

#[test]
fn a_tap_during_refresh_runs_once_on_the_same_revision_or_is_cancelled() {
    for case in ["steady", "changed", "failed", "revoked"] {
        let mut screen = Screen::new();
        let read = screen.open();
        screen
            .inbox
            .receive("desktop", read.clone(), answer())
            .unwrap();
        screen.rest();
        screen.ready = false;
        screen.press("Mark handled");
        assert!(screen.inbox.has_input(), "{case}");
        let mut update = discussion();
        match case {
            "failed" => screen.inbox.cancel_pending(),
            "changed" => update.revision = "other".into(),
            "revoked" => screen.data.items[0].access = None,
            _ => {}
        }
        let update = DeviceInboxResult::Discussion(update);
        screen.inbox.receive("desktop", read, update).unwrap();
        screen.ready = true;
        let next = screen.frame(Vec::new());
        if case == "steady" {
            let Some(Effect::Message(host, write)) = next else {
                panic!("missing tap")
            };
            assert_eq!(host, "desktop");
            assert!(matches!(
                write.command,
                InboxCommand::SetHandled { handled: true, ref revision } if revision == "latest"
            ));
        } else {
            assert!(
                !matches!(
                    next,
                    Some(Effect::Message(
                        _,
                        DeviceInboxRequest {
                            command: InboxCommand::SetHandled { .. },
                            ..
                        }
                    ))
                ),
                "{case}"
            );
        }
        assert!(!screen.inbox.has_input(), "{case}");
    }
}

#[test]
fn a_reply_that_rests_goes_to_the_computer_of_its_message() {
    let mut screen = Screen::new();
    let read = screen.open();
    screen.answers(read, discussion());
    screen.rest();
    let pos = screen.find("Reply to this email").1;
    screen.frame(vec![
        egui::Event::PointerMoved(pos),
        Screen::pointer(pos, true),
    ]);
    screen.frame(vec![Screen::pointer(pos, false)]);
    screen.rest();
    screen.frame(vec![egui::Event::Text("Thursday works.".into())]);
    let labels: Vec<_> = screen
        .nodes
        .iter()
        .filter_map(|(_, node)| node.label())
        .collect();
    assert!(screen.inbox.has_input(), "{labels:?}");
    std::thread::sleep(RESTS + Duration::from_millis(100));
    let Some(Effect::Message(_, write)) = screen.rest() else {
        panic!("the reply is saved")
    };
    assert!(matches!(
        write.command,
        InboxCommand::Write { version: 0, ref text } if text == "Thursday works."
    ));
}

#[test]
fn another_grant_cannot_reuse_a_pending_response() {
    let data = report();
    let mut inbox = Inbox::default();
    let access = data.items[0].access.clone().unwrap();
    inbox.talk.select(
        "desktop",
        &InboxAccess {
            grant: "new".into(),
            ..access.clone()
        },
    );
    let request = DeviceInboxRequest {
        access,
        command: InboxCommand::Read,
    };
    assert!(!inbox.receive("desktop", request, answer()).unwrap());
    assert!(inbox.talk.view().is_none());
}

#[test]
fn removing_a_source_cannot_replace_it_with_an_identical_update_from_a_sibling() {
    let mut screen = Screen::new();
    let request = screen.open();
    screen
        .inbox
        .receive("desktop", request.clone(), answer())
        .unwrap();
    assert!(screen.frame_of("vps", Vec::new()).is_none());
    assert!(screen.inbox.selected().is_none());
    assert!(!screen.inbox.receive("vps", request, answer()).unwrap());
    assert!(screen.inbox.talk.view().is_none());
}

#[test]
fn an_older_read_cannot_take_a_reply_that_is_only_on_this_phone() {
    let mut paper = Paper {
        reply: "Thursday works.".into(),
        ..Paper::default()
    };
    let mut view = discussion();
    // Someone wrote before the conversation was there, which has no draft.
    for _ in 0..2 {
        paper.follow(&view);
        assert_eq!(paper.reply, "Thursday works.");
        assert!(paper.other.is_none());
    }
    // Another device wrote meanwhile. Both texts stay until someone chooses.
    view.note = Some(InboxNote {
        reply: "Friday is better.".into(),
        version: 1,
        ..InboxNote::default()
    });
    paper.follow(&view);
    assert_eq!(paper.reply, "Thursday works.");
    assert_eq!(paper.other.as_deref(), Some("Friday is better."));
}

/// CAL-07: the message stays readable without the calendar.
#[test]
fn a_letter_that_asks_for_a_meeting_says_when_the_calendar_is_off() {
    let mut screen = Screen::new();
    screen.withheld = true;
    screen.data.items[0].meeting = Some(MeetingRequest {
        id: "asks".into(),
        ..MeetingRequest::default()
    });
    let read = screen.open();
    screen.inbox.receive("desktop", read, answer()).unwrap();
    screen.rest();
    assert!(screen.sees("Calendar access needed"));
    let words = "Enable calendar sharing on Work before checking availability.";
    assert!(screen.sees(words) && screen.sees("Check the deadline"));
}

/// Opens the message of the report, puts the pointer in its reply and types.
fn write_a_reply(screen: &mut Screen, words: &str) -> Vec<Effect> {
    let read = screen.open();
    screen.inbox.receive("desktop", read, answer()).unwrap();
    let mut effects: Vec<_> = screen.rest().into_iter().collect();
    let pos = screen.find("Reply to this email").1;
    screen.frame(vec![
        egui::Event::PointerMoved(pos),
        Screen::pointer(pos, true),
    ]);
    screen.frame(vec![Screen::pointer(pos, false)]);
    effects.extend(screen.rest());
    effects.extend(screen.frame(vec![egui::Event::Text(words.into())]));
    std::thread::sleep(RESTS + Duration::from_millis(100));
    effects.extend(screen.rest());
    effects
}

#[test]
fn reading_and_a_reply_of_your_own_start_no_agent() {
    let mut screen = Screen::new();
    for effect in write_a_reply(&mut screen, "Thursday works.") {
        let Effect::Message(_, request) = effect else {
            panic!("something else than the message was asked");
        };
        assert!(matches!(
            request.command,
            InboxCommand::Read | InboxCommand::Seen | InboxCommand::Write { .. }
        ));
    }
}

#[test]
fn a_new_email_stays_until_someone_is_done_with_it() {
    let mut inbox = Inbox::default();
    let mail = || sheets::Mail {
        words: "Can we meet on Friday?".into(),
        ..Default::default()
    };
    inbox.sheet = Some(sheets::Sheet::Compose(mail()));
    // Someone looks up the address in another app.
    inbox.away();
    let open = inbox.sheet.as_ref().and_then(sheets::Sheet::mail);
    assert_eq!(open.unwrap().words, mail().words);
    // Another page puts it away.
    inbox.close();
    assert!(inbox.sheet.is_none());
    assert_eq!(inbox.mail.as_ref().unwrap().words, mail().words);
    assert!(inbox.has_input());
    // Nobody keeps an empty one.
    inbox.sheet = Some(sheets::Sheet::Compose(Default::default()));
    inbox.close();
    assert!(inbox.mail.is_none());
}

/// The page below it is fine, and the frame fails at the first word of the
/// sheet, because the letters for it are gone.
#[test]
fn a_new_email_is_still_open_after_a_frame_that_failed() {
    let mut screen = Screen::new();
    let mail = || sheets::Mail {
        accounts: vec!["Work".into()],
        words: "Can we meet on Friday?".into(),
        ..Default::default()
    };
    for sheet in [
        sheets::Sheet::Compose(mail()),
        sheets::Sheet::Sending(mail()),
    ] {
        screen.inbox.sheet = Some(sheet);
        screen.only_sheet = true;
        screen.ctx.set_fonts(egui::FontDefinitions::default());
        let drawn = catch_unwind(AssertUnwindSafe(|| screen.frame(Vec::new())));
        assert!(drawn.is_err());
        let _ = screen.ctx.end_pass();
        let open = screen.inbox.sheet.as_ref().and_then(sheets::Sheet::mail);
        assert_eq!(open.map(|mail| mail.words.clone()), Some(mail().words));
        // The next frame shows it again.
        theme::register_fonts(&screen.ctx);
        screen.only_sheet = false;
        screen.rest();
        let open = screen.inbox.sheet.as_ref().and_then(sheets::Sheet::mail);
        assert_eq!(open.map(|mail| mail.words.clone()), Some(mail().words));
    }
}

#[test]
fn losing_the_access_closes_the_message_and_its_review() {
    let mut screen = Screen::new();
    write_a_reply(&mut screen, "Thursday works.");
    screen.press("Review reply");
    screen.rest();
    assert!(matches!(screen.inbox.sheet, Some(sheets::Sheet::Review)));
    // The computer stops allowing conversations and keeps sharing the update.
    screen.data.items[0].access = None;
    screen.data.agents.clear();
    screen.rest();
    assert!(screen.inbox.sheet.is_none());
    assert!(screen.inbox.selected().is_none());
    assert!(!screen.sees("Thursday works."));
    assert!(screen.sees("Review dates"));
}

/// The next request with a command for the computer of the message.
fn next_request(screen: &mut Screen, mut effect: Option<Effect>) -> DeviceInboxRequest {
    for _ in 0..6 {
        if let Some(Effect::Message(_, request)) = effect {
            return request;
        }
        effect = screen.frame(Vec::new());
    }
    panic!("nothing was asked");
}

#[test]
fn a_mark_can_be_taken_back_from_its_notice() {
    let mut screen = Screen::new();
    let read = screen.open();
    screen.inbox.receive("desktop", read, answer()).unwrap();
    screen.rest();
    let effect = screen.press("Mark handled");
    let mut marked = next_request(&mut screen, effect);
    if matches!(marked.command, InboxCommand::Seen) {
        screen.inbox.receive("desktop", marked, answer()).unwrap();
        marked = next_request(&mut screen, None);
    }
    assert!(matches!(
        marked.command,
        InboxCommand::SetHandled { handled: true, .. }
    ));
    screen.inbox.receive("desktop", marked, answer()).unwrap();
    screen.rest();
    assert!(screen.sees("Marked as handled"));
    // The report from before the mark has a version that the computer refuses.
    assert!(screen.press("Undo").is_none() && screen.rest().is_none());
    let item = &mut screen.data.items[0];
    item.handled = true;
    let access = item.access.as_mut().unwrap();
    access.target.update.as_mut().unwrap().version += 1;
    let access = access.clone();
    // The conversation is read again, and then the mark goes back.
    let read = next_request(&mut screen, None);
    assert!(matches!(read.command, InboxCommand::Read));
    assert_eq!(read.access, access);
    screen.inbox.receive("desktop", read, answer()).unwrap();
    let back = next_request(&mut screen, None);
    assert!(matches!(
        back.command,
        InboxCommand::SetHandled { handled: false, .. }
    ));
}

/// INB-02: the next check finds the same conversation again.
#[test]
fn a_new_check_keeps_the_message_open_with_the_words_that_wait() {
    let mut screen = Screen::new();
    screen.data.items[0].id = Some("letter".into());
    let read = screen.open();
    let before = read.access.clone();
    screen.inbox.receive("desktop", read, answer()).unwrap();
    screen.rest();
    let paper = screen.inbox.paper().expect("the reply");
    paper.open = true;
    paper.reply = "Thursday works.".into();
    paper.typed();
    let access = screen.data.items[0].access.as_mut().unwrap();
    let update = access.target.update.as_mut().unwrap();
    (update.checked_at, update.published_run) = (20, Some(10));
    let after = access.clone();
    let read = next_request(&mut screen, None);
    assert!(matches!(read.command, InboxCommand::Read));
    assert!(read.access == after && after != before);
    assert_eq!(screen.inbox.paper().unwrap().reply, "Thursday works.");
    screen.inbox.receive("desktop", read, answer()).unwrap();
    std::thread::sleep(RESTS + Duration::from_millis(100));
    let write = next_request(&mut screen, None);
    assert_eq!(write.access, after);
    assert!(
        matches!(&write.command, InboxCommand::Write { version: 0, text } if text == "Thursday works.")
    );

    // Another permission never shows the words again.
    screen.data.items[0].access.as_mut().unwrap().grant = "later".into();
    screen.rest();
    assert!(!screen.inbox.reading() && screen.inbox.selected().is_none());
    screen.open();
    assert_eq!(screen.inbox.paper().unwrap().reply, "");
}

#[test]
fn a_reply_without_an_answer_goes_out_again_and_a_locked_one_never() {
    let mut paper = Paper {
        version: Some(0),
        reply: "Thursday works.".into(),
        ..Paper::default()
    };
    paper.typed();
    let lost = |paper: &mut Paper| paper.out = Instant::now().checked_sub(5 * RESTS);
    let writes = |next: Option<InboxCommand>, at: u64| matches!(next, Some(InboxCommand::Write { version, .. }) if version == at);
    let looks = |next: Option<InboxCommand>| matches!(next, Some(InboxCommand::Read));
    assert!(paper.next(true).is_none());
    assert!(writes(paper.next(false), 0));
    assert!(paper.next(false).is_none());
    for at in 1..=TRIES / 2 {
        // Its computer says first whether the text is there.
        lost(&mut paper);
        assert!(looks(paper.next(false)));
        paper.answered(&discussion());
        assert_eq!(writes(paper.next(false), 0), at < TRIES / 2);
    }
    assert!(paper.unsaved() && paper.gives_up() && !paper.gives_up());

    // It is there, and someone wrote on meanwhile.
    paper.typed();
    assert!(writes(paper.next(false), 0));
    paper.reply += " Thanks!";
    paper.typed();
    assert!(looks(paper.next(false)));
    paper.answered(&with_reply("Thursday works.", 3));
    assert!(paper.other.is_none());
    assert!(writes(paper.next(false), 3));

    let mut screen = Screen::new();
    let read = screen.open();
    let mut view = discussion();
    view.note.as_mut().unwrap().locked = true;
    let view = DeviceInboxResult::Discussion(view);
    screen.inbox.receive("desktop", read, view).unwrap();
    screen.rest();
    assert!(screen.sees("The draft on Work has text that stays there. Change it there."));
    let key = screen.inbox.open.clone().unwrap();
    screen.inbox.paper().unwrap().reply = "Thursday works.".into();
    screen.inbox.save(&key);
    assert!(!screen.inbox.waits() && screen.rest().is_none());
}

#[test]
fn a_mark_goes_out_after_the_reply_to_its_message() {
    let mut screen = replied("Thursday works.");
    let effect = screen.press("Mark handled");
    let write = next_request(&mut screen, effect);
    assert_eq!(written(&write), Some(("Thursday works.", 0)));
    screen.ready = false;
    assert!(screen.rest().is_none());
    screen.ready = true;
    screen.answers(write, with_reply("Thursday works.", 1));
    let mark = next_request(&mut screen, None);
    assert!(matches!(
        mark.command,
        InboxCommand::SetHandled { handled: true, .. }
    ));
    screen.answers(mark, with_reply("Thursday works.", 1));
    assert!(!screen.inbox.waits() && screen.inbox.unsaved().is_empty());
    screen.rest();
    assert!(screen.sees("Marked as handled"));
}

#[test]
fn a_reply_goes_out_while_another_message_is_open() {
    let mut screen = replied("Thursday works.");
    let mut item = screen.data.items[0].clone();
    let first = item.access.clone().unwrap();
    let access = item.access.as_mut().unwrap();
    access.target.update.as_mut().unwrap().index = 1;
    let next = access.clone();
    screen.data.items.push(item);
    screen.inbox.open_letter("desktop", &next);
    let read = next_request(&mut screen, None);
    assert!(matches!(read.command, InboxCommand::Read));
    assert_eq!(read.access, next);
    screen.inbox.receive("desktop", read, answer()).unwrap();
    let write = next_request(&mut screen, None);
    assert_eq!(write.access, first);
    assert_eq!(written(&write), Some(("Thursday works.", 0)));
    let saved = DeviceInboxResult::Discussion(with_reply("Thursday works.", 1));
    screen.inbox.receive("desktop", write, saved).unwrap();
    assert!(!screen.inbox.waits() && screen.inbox.unsaved().is_empty());
    // The open message has nothing of that.
    screen.rest();
    assert_eq!(screen.inbox.paper().unwrap().reply, "");
}

#[test]
fn a_reply_that_its_computer_refused_shows_both_texts_with_its_message() {
    let mut screen = replied("Thursday works.");
    let effect = screen.press("Back to list");
    let write = next_request(&mut screen, effect);
    assert_eq!(written(&write), Some(("Thursday works.", 0)));
    // The report is read again, because its version may be another one now.
    let refused = DeviceInboxResult::Unavailable;
    assert_eq!(screen.inbox.receive("desktop", write, refused), Ok(true));
    assert!(screen.rest().is_none());
    for paper in screen.inbox.papers.values_mut() {
        paper.out = Instant::now().checked_sub(5 * RESTS);
    }
    let look = next_request(&mut screen, None);
    assert!(matches!(look.command, InboxCommand::Read));
    let theirs = || DeviceInboxResult::Discussion(with_reply("Friday is better.", 5));
    screen.inbox.receive("desktop", look, theirs()).unwrap();
    assert!(!screen.inbox.waits() && screen.rest().is_none());

    let read = screen.open();
    screen.inbox.receive("desktop", read, theirs()).unwrap();
    screen.rest();
    assert!(screen.sees("Another device changed this draft."));
    assert_eq!(screen.inbox.paper().unwrap().reply, "Thursday works.");
    let effect = screen.press("Keep mine");
    let write = next_request(&mut screen, effect);
    assert_eq!(written(&write), Some(("Thursday works.", 5)));
}

/// The Inbox after the next start of the app, which reads the vault.
fn restarted(inbox: &Inbox) -> Inbox {
    let scope = Default::default();
    let mut saved = Drafts::capture(scope, &Default::default(), &[], &[]).unwrap();
    saved.letters = inbox.unsaved();
    let saved = serde_json::to_string(&saved).unwrap();
    let saved: Drafts = serde_json::from_str(&saved).unwrap();
    let devices = [("desktop".to_owned(), "Work".to_owned())];
    let kept = saved.restore(&devices);
    Inbox::restore(kept.letters, |host| host == "desktop")
}

#[test]
fn a_reply_survives_a_stop_of_the_app_until_its_computer_has_it() {
    let mut before = replied("Thursday works.");
    assert!(before.inbox.changed() && !before.inbox.changed());
    let mut screen = Screen::new();
    screen.inbox = restarted(&before.inbox);
    let write = next_request(&mut screen, None);
    assert_eq!(written(&write), Some(("Thursday works.", 0)));
    let saved = DeviceInboxResult::Discussion(with_reply("Thursday works.", 1));
    screen.inbox.receive("desktop", write, saved).unwrap();
    // The vault loses it now.
    assert!(screen.inbox.changed() && screen.inbox.unsaved().is_empty());

    // Someone still has to choose between two texts.
    let paper = before.inbox.paper().unwrap();
    paper.follow(&with_reply("Friday is better.", 5));
    let inbox = restarted(&before.inbox);
    assert!(!inbox.waits());
    let kept = inbox.unsaved();
    let paper = kept.values().next().unwrap();
    assert_eq!(paper.reply, "Thursday works.");
    assert_eq!(paper.other.as_deref(), Some("Friday is better."));
}

#[test]
fn a_reply_too_long_for_the_vault_leaves_room_for_the_others() {
    let mut inbox = Inbox::default();
    for (at, reply) in [(1, "Thursday works.".to_owned()), (2, "x".repeat(ROOM))] {
        let paper = Paper {
            reply,
            at,
            ..Paper::default()
        };
        inbox.papers.insert(format!("desktop/{at}"), paper);
    }
    assert_eq!(inbox.unsaved().len(), 1);
    // The newest one comes first.
    assert_eq!(inbox.unsaved()["desktop/2"].at, 2);
    inbox.papers.get_mut("desktop/2").unwrap().reply.push('x');
    assert_eq!(inbox.unsaved()["desktop/1"].reply, "Thursday works.");
}

#[test]
fn only_the_computer_that_leaves_takes_its_replies_along() {
    for (left, stays) in [
        ("desktop", "Friday is fine."),
        ("server", "Thursday works."),
    ] {
        let mut screen = replied("Thursday works.");
        let access = screen.data.items[0].access.as_ref().unwrap();
        let paper = Paper {
            reply: "Friday is fine.".into(),
            ..Paper::default()
        };
        let key = data::exact("server", access);
        screen.inbox.papers.insert(key, paper);
        assert!(screen.inbox.keep(|host| host != left));
        let kept = screen.inbox.unsaved();
        let kept: Vec<_> = kept.values().map(|paper| paper.reply.as_str()).collect();
        assert_eq!(kept, [stays]);
        assert_eq!(screen.inbox.reading(), left == "server");
        assert!(!screen.inbox.keep(|host| host != left));
    }
}
