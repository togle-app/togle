use super::*;
use egui::{
    CentralPanel, Context, Event, OutputCommand, RawInput,
    accesskit::{Action, ActionRequest, NodeId},
};

const NOW: u64 = 1_790_000_000_000;

struct Node {
    id: NodeId,
    words: String,
    about: String,
    works: bool,
    top: f64,
}

struct Drawn {
    press: Option<String>,
    nodes: Vec<Node>,
    commands: Vec<OutputCommand>,
}

impl Drawn {
    fn find(&self, words: &str) -> Option<&Node> {
        self.nodes.iter().find(|node| node.words == words)
    }

    fn has(&self, words: &str) -> bool {
        self.find(words).is_some()
    }
}

struct Page {
    ctx: Context,
    roster: Roster,
    width: f32,
}

impl Page {
    fn new(width: f32) -> Self {
        let ctx = Context::default();
        crate::theme::apply(&ctx);
        ctx.enable_accesskit();
        Self {
            ctx,
            roster: Roster::default(),
            width,
        }
    }

    fn pass(&mut self, devices: &[RosterDevice<'_>], events: Vec<Event>) -> Drawn {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(self.width, 3000.))),
            events,
            ..Default::default()
        };
        let mut press = None;
        let mut bounds = Rect::NOTHING;
        let output = self.ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                let shown = self.roster.show(ui, devices, "dev", NOW);
                press = shown.map(|press| format!("{press:?}")).or(press.take());
                bounds = ui.min_rect();
            });
        });
        assert!(bounds.width() <= self.width + 0.5, "{bounds:?}");
        let update = output.platform_output.accesskit_update.unwrap();
        let nodes = update.nodes.into_iter().filter_map(|(id, node)| {
            Some(Node {
                id,
                words: node.label().or(node.value())?.to_owned(),
                about: node.description().unwrap_or_default().to_owned(),
                works: !node.is_disabled(),
                top: node.bounds().map_or(0., |place| place.y0),
            })
        });
        let mut nodes: Vec<_> = nodes.collect();
        // Their own order says nothing about the page.
        nodes.sort_by(|a, b| a.top.total_cmp(&b.top));
        Drawn {
            press,
            nodes,
            commands: output.platform_output.commands,
        }
    }

    fn draw(&mut self, devices: &[RosterDevice<'_>]) -> Drawn {
        self.pass(devices, Vec::new());
        self.pass(devices, Vec::new())
    }

    fn press(&mut self, devices: &[RosterDevice<'_>], words: &str) -> Drawn {
        let shown = self.draw(devices);
        let target = shown.find(words);
        let target = target.unwrap_or_else(|| panic!("{words} is missing")).id;
        let request = ActionRequest {
            target,
            action: Action::Click,
            data: None,
        };
        self.pass(devices, vec![Event::AccessKitActionRequest(request)])
    }
}

fn row<'a>(key: &'a str, title: &'a str, folder: &'a str, status: SessionStatus) -> RosterRow<'a> {
    RosterRow {
        key,
        title,
        account: Some("Work"),
        provider: Some(Provider::Claude),
        program: "Claude Code",
        folder,
        elsewhere: false,
        updated: NOW - 60_000,
        status,
        says: None,
        chat: true,
        terminal: true,
        opening: false,
    }
}

fn device<'a>(id: &'a str, link: DeviceLink, rows: Vec<RosterRow<'a>>) -> RosterDevice<'a> {
    RosterDevice {
        id,
        name: if id == "vps" { "Studio VPS" } else { "Laptop" },
        server: id == "vps",
        link,
        rows,
        starts: false,
        history: None,
        usage: UsageReading::Private,
    }
}

#[test]
fn a_tap_prefers_the_terminal_and_the_conversation_keeps_its_own_button() {
    let mut rows = vec![
        row("1", "Release notes", "~/work", SessionStatus::Working),
        row("2", "Read only", "~/work", SessionStatus::Idle),
        row("3", "Private", "~/work", SessionStatus::Idle),
    ];
    rows[1].terminal = false;
    (rows[2].chat, rows[2].terminal) = (false, false);
    let devices = [device("vps", DeviceLink::Online, rows)];
    for width in [320., 412., 1000.] {
        let mut page = Page::new(width);
        let name = "Release notes on Studio VPS · Working";
        let open = page.press(&devices, name);
        let expected = |key: &str, chat: bool| {
            Some(format!(
                "Open {{ device: \"vps\", key: \"{key}\", chat: {chat} }}"
            ))
        };
        assert_eq!(open.press, expected("1", false), "{width}");
        let read = page.press(&devices, "View conversation");
        assert_eq!(read.press, expected("1", true));
        assert_eq!(read.find("View conversation").unwrap().about, name);
        let open = page.press(&devices, "Read only on Studio VPS · Idle");
        assert_eq!(open.press, expected("2", true));
        let shown = page.draw(&devices);
        assert!(!shown.find("Private on Studio VPS · Idle").unwrap().works);
        let about = &shown.find(name).unwrap().about;
        assert!(
            about.starts_with("Work · Claude Code · ~/work · Working · Updated "),
            "{about}"
        );
    }
}

#[test]
fn a_session_in_someones_own_terminal_names_it_and_keeps_its_state() {
    let mut own = row("1", "Release notes", "~/work", SessionStatus::Working);
    (own.elsewhere, own.terminal) = (true, false);
    let devices = [device("vps", DeviceLink::Online, vec![own])];
    let mut page = Page::new(412.);
    let shown = page.draw(&devices);
    let name = "Release notes on Studio VPS · Working";
    let about = &shown.find(name).unwrap().about;
    let place = "Work · Claude Code · ~/work · terminal · Working";
    assert!(about.starts_with(place), "{about}");
    let open = page.press(&devices, name).press.unwrap();
    assert!(open.contains("chat: true"), "{open}");
}

#[test]
fn an_offline_device_shows_its_last_sessions_and_no_current_state() {
    let rows = || {
        let mut asks = row("1", "Release notes", "~/work", SessionStatus::Waiting);
        asks.says = Some("Question for you".into());
        vec![asks]
    };
    let mut page = Page::new(412.);
    let online = [device("vps", DeviceLink::Online, rows())];
    assert_eq!(counts(&online, NOW), [1, 1, 0, 1]);
    let about = |page: &mut Page, devices: &[RosterDevice<'_>], name: &str| {
        page.draw(devices).find(name).unwrap().about.clone()
    };
    let name = "Release notes on Studio VPS · Waiting for you";
    assert!(about(&mut page, &online, name).contains("Question for you"));

    let offline = [device("vps", DeviceLink::Offline, rows())];
    // Old news still counts as recent, and never as an agent that waits.
    assert_eq!(counts(&offline, NOW), [1, 0, 0, 1]);
    assert_eq!(roster_summary(&offline), "1 paired device");
    let shown = page.draw(&offline);
    assert!(shown.has("Offline · Server"));
    let about = &shown
        .find("Release notes on Studio VPS · Offline")
        .unwrap()
        .about;
    assert!(about.contains("Offline") && !about.contains("Question for you"));

    // Before the device answered, nobody knows how the session stands.
    let connecting = [device("vps", DeviceLink::Connecting, rows())];
    let shown = page.draw(&connecting);
    assert!(shown.has("Connecting… · Server"));
    let about = &shown
        .find("Release notes on Studio VPS · Offline")
        .unwrap()
        .about;
    assert!(!about.contains("Offline"), "{about}");
}

#[test]
fn a_card_says_why_it_has_no_sessions_and_leads_to_the_version_that_it_needs() {
    let mut page = Page::new(360.);
    for (link, words) in [
        (DeviceLink::Online, "No recent sessions shared."),
        (DeviceLink::Connecting, "Loading shared sessions…"),
        (
            DeviceLink::Offline,
            "Shared sessions appear when this device is online.",
        ),
        (
            DeviceLink::Update,
            "Sync Togle Dev to this server from your build checkout to reconnect.",
        ),
    ] {
        let devices = [device("vps", link, Vec::new())];
        let shown = page.draw(&devices);
        assert!(shown.has(words), "{words}");
        assert_eq!(shown.has("Dev sync guide"), link == DeviceLink::Update);
    }
    let devices = [device("vps", DeviceLink::Update, Vec::new())];
    assert!(page.draw(&devices).has("Update required · Server"));
    let opened = page.press(&devices, "Dev sync guide").commands;
    assert!(
        matches!(&opened[..], [OutputCommand::OpenUrl(open)] if open.url.contains("development.md"))
    );
    let closed = page.press(&devices, "Collapse sessions on Studio VPS");
    assert!(closed.has("Expand sessions on Studio VPS") || !closed.nodes.is_empty());
    assert!(!page.draw(&devices).has("Dev sync guide"));
}

#[test]
fn several_folders_fold_apart_and_a_waiting_agent_comes_first() {
    let rows = vec![
        row("1", "Alpha", "~/one", SessionStatus::Idle),
        row("2", "Beta", "~/two", SessionStatus::Waiting),
        row("3", "Gamma", "~/one", SessionStatus::Working),
    ];
    let mut devices = [device("vps", DeviceLink::Online, rows)];
    devices[0].starts = true;
    let mut page = Page::new(412.);
    let shown = page.draw(&devices);
    let order = |shown: &Drawn| {
        let titles = shown.nodes.iter().filter_map(|node| {
            let (title, rest) = node.words.split_once(' ')?;
            rest.starts_with("on Studio").then(|| title.to_owned())
        });
        titles.collect::<Vec<_>>()
    };
    assert_eq!(order(&shown), ["Beta", "Alpha", "Gamma"]);
    page.press(&devices, "Collapse ~/one on Studio VPS");
    let shown = page.draw(&devices);
    assert_eq!(order(&shown), ["Beta"]);
    assert!(shown.has("Expand ~/one on Studio VPS"));
    let start = page.press(&devices, "New session on this device");
    assert_eq!(start.press.as_deref(), Some("Start(\"vps\")"));
}

#[test]
fn session_pages_are_reachable_after_an_empty_search_and_on_small_screens() {
    use togle_session::SessionPage;
    for width in [320., 412., 842.] {
        let mut devices = [device(
            "pc",
            DeviceLink::Online,
            vec![row("1", "Today", "Work", SessionStatus::Idle)],
        )];
        let mut page = Page::new(width);
        page.roster.query = "winter".into();
        assert!(!page.draw(&devices).has("Show older sessions"));
        devices[0].history = Some(SessionPage {
            page: 0,
            more: true,
        });
        let drawn = page.draw(&devices);
        assert!(drawn.has("No matching sessions"));
        assert_eq!(
            page.press(&devices, "Show older sessions").press.as_deref(),
            Some("History(\"pc\", 1)")
        );
        devices[0]
            .rows
            .push(row("7", "Winter coat", "Work", SessionStatus::Idle));
        devices[0].history = Some(SessionPage {
            page: 2,
            more: true,
        });
        let drawn = page.draw(&devices);
        assert!(drawn.has("Winter coat on Laptop · Idle"));
        assert_eq!(
            page.press(&devices, "Older").press.as_deref(),
            Some("History(\"pc\", 3)")
        );
        assert_eq!(
            page.press(&devices, "Newer").press.as_deref(),
            Some("History(\"pc\", 1)")
        );
        assert_eq!(
            page.press(&devices, "Recent only").press.as_deref(),
            Some("History(\"pc\", 0)")
        );
        devices[0].link = DeviceLink::Offline;
        assert!(!page.draw(&devices).has("Recent only"));
    }
}

#[test]
fn search_and_filters_say_when_nothing_fits_and_lead_back() {
    let rows = vec![row("1", "Release notes", "~/work", SessionStatus::Idle)];
    let devices = [
        device("vps", DeviceLink::Online, rows),
        device("pc", DeviceLink::Online, Vec::new()),
    ];
    let mut page = Page::new(412.);
    assert_eq!(roster_summary(&devices), "1 session · 2 devices online");
    let shown = page.draw(&devices);
    for words in ["All agents", "Waiting 0", "Working 0", "Recent 1"] {
        assert!(shown.has(words), "{words}");
    }
    page.press(&devices, "Waiting 0");
    assert_eq!(page.roster.filter, SessionFilter::Waiting);
    let shown = page.draw(&devices);
    assert!(shown.has("No agents waiting") && !shown.has("Online · Server"));
    page.press(&devices, "Show all agents");
    assert_eq!(page.roster.filter, SessionFilter::All);
    page.roster.query = "NOTES".into();
    let shown = page.draw(&devices);
    assert!(shown.has("Release notes on Studio VPS · Idle"));
    assert!(!shown.has("Online · Computer"));
    page.roster.query = "nothing like that".into();
    assert!(page.draw(&devices).has("No matching sessions"));
    page.press(&devices, "Clear search");
    assert!(page.roster.query.is_empty());
}

#[test]
fn priority_puts_the_agents_of_every_device_under_their_state() {
    let wait = row("1", "Alpha", "~/one", SessionStatus::Waiting);
    let failed = row("1", "Beta", "~/one", SessionStatus::Failed);
    let old = row("2", "Gamma", "~/one", SessionStatus::Working);
    let devices = [
        device("vps", DeviceLink::Online, vec![wait, failed]),
        device("pc", DeviceLink::Offline, vec![old]),
    ];
    let mut page = Page::new(412.);
    page.press(&devices, "By priority");
    let shown = page.draw(&devices);
    for words in [
        "WAITING FOR YOU · 1",
        "NEEDS ATTENTION · 1",
        "OFFLINE · 1",
        "By device",
    ] {
        assert!(shown.has(words), "{words}");
    }
    assert!(!shown.has("WORKING · 1") && !shown.has("Offline · Computer"));
    let about = &shown.find("Gamma on Laptop · Offline").unwrap().about;
    assert!(about.contains("Claude Code · Laptop · ~/one") || about.contains("~/one"));
}

#[test]
fn usage_reads_as_recorded_and_can_be_asked_for_again() {
    let report = |tokens, limits| togle_session::AgentUsage {
        checked_at: 1,
        profiles: vec![togle_session::ProfileUsage {
            provider: Provider::Codex,
            name: "Team".into(),
            weekly_tokens: Some(tokens),
            partial: false,
            limits,
            session_costs: Vec::new(),
        }],
        ..Default::default()
    };
    let limit = togle_session::LimitWindow {
        used_percent: 82,
        duration_mins: Some(300),
        resets_at: Some(NOW / 1000 + 3600),
    };
    let week = togle_session::LimitWindow {
        used_percent: 7,
        duration_mins: Some(10_080),
        resets_at: Some(NOW / 1000 + 125 * 3600),
    };
    let first = report(12_345, vec![week, limit]);
    let second = report(655, Vec::new());
    let mut devices = [
        device("vps", DeviceLink::Online, Vec::new()),
        device("pc", DeviceLink::Online, Vec::new()),
    ];
    devices[0].usage = UsageReading::Report(&first);
    devices[1].usage = UsageReading::Report(&second);
    for width in [300., 412.] {
        let mut page = Page::new(width);
        assert!(!page.draw(&devices).has("All devices"));
        page.press(&devices, "Agent usage");
        let shown = page.draw(&devices);
        assert!(shown.has("13,000 tokens"));
        // Both limits with their own time, before a press.
        let name = "Codex · Team account limits on Studio VPS";
        let about = &shown.find(name).unwrap().about;
        assert_eq!(
            about,
            "12.3K tokens · Last 7 days · 5-hour 82% used · Resets in 1h 0m · \
             Weekly 7% used · Resets in 5d 5h"
        );
        page.press(&devices, name);
        let shown = page.draw(&devices);
        assert!(shown.has("12,345 tokens · Last 7 days"));
        page.press(&devices, "By agent");
        assert!(page.draw(&devices).has("2 devices"));
        let mut offline = [
            device("vps", DeviceLink::Offline, Vec::new()),
            device("pc", DeviceLink::Online, Vec::new()),
        ];
        offline[0].usage = UsageReading::Offline;
        offline[1].usage = UsageReading::Unavailable;
        let words = "Usage is unavailable while this device is offline.";
        assert!(page.draw(&offline).has(words));
        let again = page.press(&offline, "Retry usage on Laptop");
        assert_eq!(again.press.as_deref(), Some("Usage(\"pc\")"));
    }
}
