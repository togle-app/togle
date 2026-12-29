use super::*;
use crate::ui::{Density, probe::Probe};
use egui::Ui;
use togle_session::{
    Provider,
    collab::{Hold, Party},
};

fn other() -> Partner {
    Partner {
        party: Party {
            key: Key {
                host: Some("paired".into()),
                session: 7,
            },
            title: "Review".into(),
            provider: Provider::Codex,
            computer: "Laptop".into(),
        },
        project: "web".into(),
        account: Some("Personal".into()),
        may: None,
        lets: None,
        by_lead: false,
        pending: false,
    }
}

fn initial() -> View {
    View {
        session: 7,
        tools: true,
        no_tools: false,
        setup: Default::default(),
        automatic: None,
        attached: false,
        mailbox: Default::default(),
        leads: false,
        read_only: false,
        partners: vec![],
        others: vec![other()],
        more: false,
        waiting: Default::default(),
        letters: vec![],
    }
}

fn held() -> Letter {
    Letter {
        id: "m-1234567890abcdef".into(),
        from: Party {
            key: Key::here(7),
            title: "Implement".into(),
            provider: Provider::Claude,
            computer: "Desktop".into(),
        },
        to: other().party,
        text: "Check the export before publishing.".into(),
        at: 1_800_878_400_000,
        answers: None,
        step: 1,
        since: 0,
        only_receipt: false,
        receipt: Receipt::Held { why: Hold::Review },
    }
}

#[derive(Default)]
struct Form {
    selection: Selection,
    busy: bool,
}

impl Form {
    fn act(&mut self, screen: &mut Probe, view: &View, click: Option<&str>) -> Vec<Press> {
        let mut events = Vec::new();
        let mut draw = |ui: &mut Ui| {
            events.extend(show(
                ui.ctx(),
                view.session,
                Panel {
                    title: "Implement",
                    view: Some(view),
                    selection: &mut self.selection,
                    busy: self.busy,
                    problem: None,
                },
            ));
        };
        screen.show(&mut draw);
        if let Some(label) = click {
            screen.press(label, draw);
        }
        for event in &events {
            self.selection.choose(event.clone());
        }
        events
    }
}

#[test]
fn teams_open_from_an_ordinary_or_geni_session_without_sending() {
    for leads in [false, true] {
        let mut screen = Probe::new(Density::Desktop);
        let mut view = initial();
        view.leads = leads;
        let mut page = Form::default();
        assert_eq!(page.act(&mut screen, &view, Some("Teams")), [Press::Teams]);
        assert!(page.act(&mut screen, &view, None).is_empty());
        assert!(page.selection.teams);
        page.selection.choose(Press::Back);
        assert!(!page.selection.teams);
    }
}

#[test]
fn sharing_progress_is_optional_and_each_button_changes_one_direction() {
    for density in [Density::Desktop, Density::Touch] {
        let mut screen = Probe::new(density);
        let mut page = Form::default();
        let mut view = initial();
        let remote = other().party;
        let key = remote.key.clone();
        let me = Key::here(view.session);
        let mut act = |label: &str| page.act(&mut screen, &view, Some(label));
        assert_eq!(act("Progress sharing"), [Press::Sharing]);
        assert_eq!(
            act(&format!("Choose · {}", remote.place())),
            [Press::Select(key.clone())]
        );
        assert_eq!(
            act("Review → Implement · Share progress"),
            [Press::Request(Request::Allow {
                from: me.clone(),
                to: key.clone(),
                right: Some(Right::Read),
            })]
        );
        assert_eq!(
            act("Implement → Review · Share progress"),
            [Press::Request(Request::Allow {
                from: key.clone(),
                to: me.clone(),
                right: Some(Right::Read),
            })]
        );
        let mut chosen = view.others.remove(0);
        chosen.may = Some(Right::Read);
        chosen.pending = true;
        view.partners.push(chosen);
        let revoke = page.act(&mut screen, &view, Some("Review → Implement · Private"));
        assert!(screen.says("Waiting for the other computer"));
        assert!(screen.says("still message each other"));
        assert!(!screen.says("Read and send"));
        assert_eq!(
            revoke,
            [Press::Request(Request::Allow {
                from: me,
                to: key,
                right: None
            })]
        );
    }
}

#[test]
fn linked_progress_and_worker_policy_stay_out_of_message_history() {
    let mut screen = Probe::new(Density::Touch);
    let mut page = Form::default();
    let mut view = initial();
    view.leads = true;
    view.read_only = true;
    let partner = Partner {
        may: Some(Right::Read),
        by_lead: true,
        ..view.others.remove(0)
    };
    view.partners.push(partner);
    page.act(&mut screen, &view, None);
    assert!(screen.says("No agent messages yet"));
    assert!(!screen.says("Messages are paused"));
    assert!(!screen.offers("Manage linked sessions"));
    page.act(&mut screen, &view, Some("Progress sharing"));
    page.act(&mut screen, &view, None);
    assert!(screen.offers("Manage linked sessions"));
    assert!(!screen.offers("Add session"));
    page.selection.session = Some(other().party.key);
    page.act(&mut screen, &view, None);
    assert!(screen.says("Managed in the Geni session"));
    assert!(!screen.offers("Review → Implement · Private"));
    assert!(screen.offers("Implement → Review · Share progress"));
}

#[test]
fn matching_names_never_reverse_the_direction_of_progress_sharing() {
    let mut screen = Probe::new(Density::Touch);
    let mut page = Form::default();
    let mut view = initial();
    view.others[0].party.title = "Implement".into();
    let reader = view.others[0].party.key.clone();
    page.selection.session = Some(reader.clone());
    let viewed = page.act(
        &mut screen,
        &view,
        Some("This session → Implement · Laptop · Share progress"),
    );
    assert_eq!(
        viewed,
        [Press::Request(Request::Allow {
            from: reader,
            to: Key::here(view.session),
            right: Some(Right::Read),
        })]
    );
    assert!(screen.offers("Implement · Laptop → This session · Share progress"));
}

#[test]
fn a_geni_link_cannot_hide_an_independent_reverse_grant() {
    let mut view = initial();
    let mut screen = Probe::new(Density::Desktop);
    let mut page = Form::default();
    view.leads = true;
    let other = Partner {
        by_lead: true,
        may: Some(Right::Read),
        lets: Some(Right::Send),
        ..view.others.remove(0)
    };
    let from = other.party.key.clone();
    view.partners.push(other);
    page.selection.session = Some(from.clone());
    let events = page.act(&mut screen, &view, Some("Implement → Review · Private"));
    assert_eq!(
        events,
        [Press::Request(Request::Allow {
            from,
            to: Key::here(view.session),
            right: None
        })]
    );
    assert!(!screen.offers("Review → Implement · Private"));
    assert!(!screen.says("Read and send"));
    view.leads = false;
    page.act(&mut screen, &view, None);
    assert!(screen.offers("Review → Implement · Private"));
    assert!(!screen.offers("Implement → Review · Private"));
}

#[test]
fn only_a_held_message_has_controls_and_review_names_the_exact_message() {
    let mut view = initial();
    let mut screen = Probe::new(Density::Desktop);
    let mut page = Form::default();
    view.letters = vec![held()];
    for (name, send) in [("Dismiss", false), ("Send once", true)] {
        let events = page.act(&mut screen, &view, Some(name));
        assert!(screen.says("Implement → Review"));
        assert!(screen.says("Check the export"));
        assert_eq!(
            events,
            [Press::Request(Request::Decide {
                message: held().id,
                send
            })]
        );
    }
    view.read_only = true;
    page.act(&mut screen, &view, None);
    assert!(screen.offers("Send once"));
    assert!(screen.offers("Dismiss"));
    view.letters[0].receipt = Receipt::Received;
    page.act(&mut screen, &view, None);
    assert!(screen.says("Received"));
    assert!(!screen.offers("Dismiss"));
    assert!(!screen.offers("Send once"));
}

#[test]
fn a_person_sees_the_account_before_sharing_progress() {
    let mut screen = Probe::new(Density::Desktop);
    let mut page = Form::default();
    let view = initial();
    page.act(&mut screen, &view, Some("Progress sharing"));
    page.act(&mut screen, &view, None);
    assert!(screen.says("Codex · Personal · Laptop · web"));
}

#[test]
fn a_missing_agent_or_missing_tools_never_suggests_installing_mcp() {
    let mut view = initial();
    let mut screen = Probe::new(Density::Touch);
    let mut page = Form::default();
    view.tools = false;
    page.act(&mut screen, &view, None);
    assert!(screen.says("reopen the agent"));
    assert!(screen.says("Agent messaging"));
    view.no_tools = true;
    page.act(&mut screen, &view, None);
    assert!(screen.says("can’t use Togle’s messaging tools"));
    page.selection.session = Some(Key::here(99));
    page.act(&mut screen, &view, None);
    assert!(screen.says("no longer available"));
    assert!(!screen.offers("Review → Implement · Share progress"));
}

#[test]
fn every_page_is_reachable_and_back_clears_the_search() {
    let mut screen = Probe::new(Density::Touch);
    let mut page = Form::default();
    let mut view = initial();
    view.more = true;
    page.act(&mut screen, &view, Some("Progress sharing"));
    assert_eq!(page.act(&mut screen, &view, Some("Next")), [Press::Next]);
    assert_eq!(page.selection.browse().unwrap().page, 1);
    view.more = false;
    assert_eq!(
        page.act(&mut screen, &view, Some("Previous")),
        [Press::Previous]
    );
    assert_eq!(page.selection.browse().unwrap().page, 0);
    page.selection.filter = "Review".into();
    let remote = other().party;
    page.act(
        &mut screen,
        &view,
        Some(&format!("Choose · {}", remote.place())),
    );
    assert_eq!(page.act(&mut screen, &view, Some("Back")), [Press::Back]);
    assert_eq!(page.selection.filter, "Review");
    assert_eq!(page.act(&mut screen, &view, Some("Back")), [Press::Back]);
    assert_eq!(page.selection.browse(), None);
    assert!(page.selection.filter.is_empty());
}

#[test]
fn the_history_shows_delivery_reasons_without_a_setup_step() {
    for density in [Density::Touch, Density::Desktop] {
        let mut screen = Probe::new(density);
        let mut page = Form::default();
        let mut view = initial();
        view.read_only = true;
        let mut message = held();
        message.receipt = Receipt::Waiting;
        view.waiting.insert(
            message.id.clone(),
            "Waiting for the draft to be sent or cleared.".into(),
        );
        view.letters.push(message);
        assert!(page.act(&mut screen, &view, None).is_empty());
        assert!(screen.says("Agent messages"));
        assert!(screen.says("Implement → Review"));
        assert!(screen.says("Check the export before publishing."));
        assert!(screen.says("Waiting for the draft"));
        assert!(screen.offers("Progress sharing"));
        assert!(!screen.offers("Send once"));
        assert!(!screen.offers("Add session"));
        assert!(!screen.says("Read and send"));
        view.letters[0].receipt = Receipt::Received;
        page.act(&mut screen, &view, None);
        assert!(screen.says("Received"));
        assert!(!screen.says("Waiting for the draft"));
        view.letters[0].receipt = Receipt::Unknown;
        page.act(&mut screen, &view, None);
        assert!(screen.says("Delivery is unconfirmed"));
        assert!(!screen.offers("Send once"));
    }
}
