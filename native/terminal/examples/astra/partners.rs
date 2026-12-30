//! Message history and progress sharing, with agents on two computers.
use super::{Studio, desk, sized};
use togle_native_terminal::pages::partners::{Panel, Selection, show};
use togle_session::{
    Provider,
    collab::{Hold, Letter, Partner, Party, Receipt, Right, View},
    team::Key,
};

pub fn draw(studio: &Studio) {
    let checks = Party {
        key: Key {
            host: Some("test-machine".into()),
            session: 1,
        },
        title: "Release checks".into(),
        provider: Provider::Codex,
        computer: "Server".into(),
    };
    let here = Party {
        key: Key::here(1),
        title: "Friday release".into(),
        provider: Provider::Claude,
        computer: "My computer".into(),
    };
    let row = Partner {
        party: checks.clone(),
        project: "api-server".into(),
        account: None,
        may: Some(Right::Read),
        lets: None,
        by_lead: false,
        pending: false,
    };
    let mut view = View {
        setup: Default::default(),
        session: 1,
        tools: true,
        no_tools: false,
        automatic: None,
        attached: false,
        mailbox: Default::default(),
        leads: false,
        read_only: false,
        partners: vec![row],
        others: Vec::new(),
        more: false,
        waiting: Default::default(),
        letters: vec![Letter {
            id: "m-0123456789abcdef".into(),
            from: here.clone(),
            to: checks.clone(),
            text: "Please check the export on staging and tell me which revision you tested."
                .into(),
            at: 1_798_104_000_000,
            answers: None,
            step: 1,
            since: 0,
            only_receipt: false,
            receipt: Receipt::Received,
        }],
    };
    for (shot, edit, lead) in [
        (desk("desk-agent-messages"), false, false),
        (desk("desk-progress-sharing"), true, false),
        (sized("narrow-progress-sharing", [390., 844.]), true, false),
        (desk("desk-held-message"), false, true),
    ] {
        view.leads = lead;
        view.partners[0].by_lead = lead;
        if lead {
            view.letters[0].receipt = Receipt::Held { why: Hold::Review };
        }
        let mut selection = Selection::default();
        selection.session = edit.then(|| checks.key.clone());
        studio.shot(shot, |ctx| {
            show(
                ctx,
                view.session,
                Panel {
                    title: &here.title,
                    view: Some(&view),
                    selection: &mut selection,
                    busy: false,
                    problem: None,
                },
            );
        });
    }
}
