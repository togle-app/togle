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
        leads: false,
        read_only: false,
        partners: vec![],
        others: vec![other()],
        more: false,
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
fn choosing_a_session_grants_nothing_and_each_button_changes_one_direction() {
    for density in [Density::Desktop, Density::Touch] {
        let mut screen = Probe::new(density);
        let mut page = Form::default();
        let mut view = initial();
        let remote = other().party;
        let key = remote.key.clone();
        let me = Key::here(view.session);
        let mut act = |label: &str| page.act(&mut screen, &view, Some(label));
        assert_eq!(act("Add session"), [Press::Add]);
        assert_eq!(
            act(&format!("Choose · {}", remote.place())),
            [Press::Select(key.clone())]
        );
        assert_eq!(
            act("This session · Read progress"),
            [Press::Request(Request::Allow {
                from: me.clone(),
                to: key.clone(),
                right: Some(Right::Read),
            })]
        );
        assert_eq!(
            act("Other session · Read and send"),
            [Press::Request(Request::Allow {
                from: key.clone(),
                to: me.clone(),
                right: Some(Right::Send),
            })]
        );
        let mut chosen = view.others.remove(0);
        chosen.may = Some(Right::Read);
        chosen.pending = true;
        view.partners.push(chosen);
        let revoke = page.act(&mut screen, &view, Some("This session · No access"));
        assert!(screen.says("Waiting for the other computer"));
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
fn linked_sessions_keep_geni_permissions_and_read_only_never_offers_to_send() {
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
    assert!(screen.offers("Manage linked sessions"));
    assert!(!screen.offers("Add session"));
    page.selection.session = Some(other().party.key);
    page.act(&mut screen, &view, None);
    assert!(screen.says("Managed in the Geni session"));
    assert!(!screen.offers("This session · No access"));
    assert!(!screen.offers("Other session · Read and send"));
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
    let events = page.act(&mut screen, &view, Some("Other session · No access"));
    assert_eq!(
        events,
        [Press::Request(Request::Allow {
            from,
            to: Key::here(view.session),
            right: None
        })]
    );
    assert!(!screen.offers("This session · No access"));
    view.leads = false;
    page.act(&mut screen, &view, None);
    assert!(screen.offers("This session · No access"));
    assert!(!screen.offers("Other session · No access"));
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
    assert!(!screen.offers("Send once"));
    assert!(screen.offers("Dismiss"));
    view.letters[0].receipt = Receipt::Received;
    page.act(&mut screen, &view, None);
    assert!(screen.says("Received"));
    assert!(!screen.offers("Dismiss"));
    assert!(!screen.offers("Send once"));
}

#[test]
fn a_person_sees_the_account_before_two_sessions_work_together() {
    let mut screen = Probe::new(Density::Desktop);
    let mut page = Form::default();
    let view = initial();
    page.act(&mut screen, &view, Some("Add session"));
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
    assert!(
        screen.says("Let sessions work together"),
        "The switch is off."
    );
    view.no_tools = true;
    page.selection.session = Some(Key::here(99));
    page.act(&mut screen, &view, None);
    assert!(screen.says("can’t use Togle’s session tools"));
    assert!(screen.says("no longer available"));
    assert!(!screen.offers("This session · Read and send"));
}

#[test]
fn every_page_is_reachable_and_back_clears_the_search() {
    let mut screen = Probe::new(Density::Touch);
    let mut page = Form::default();
    let mut view = initial();
    view.more = true;
    page.act(&mut screen, &view, Some("Add session"));
    assert_eq!(page.act(&mut screen, &view, Some("Next")), [Press::Next]);
    assert_eq!(page.selection.browse().unwrap().page, 1);
    view.more = false;
    assert_eq!(
        page.act(&mut screen, &view, Some("Previous")),
        [Press::Previous]
    );
    assert_eq!(page.selection.browse().unwrap().page, 0);
    page.selection.filter = "Review".into();
    assert_eq!(page.act(&mut screen, &view, Some("Back")), [Press::Back]);
    assert_eq!(page.selection.browse(), None);
    assert!(page.selection.filter.is_empty());
}
