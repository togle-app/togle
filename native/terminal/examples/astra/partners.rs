//! Message history and progress sharing, with agents on two computers.
use super::{Studio, desk, sized};
use togle_native_terminal::pages::partners::{Panel, Selection, show};
use togle_session::{
    Provider,
    collab::{Hold, Letter, Partner, Party, Receipt, Right, View},
    team::Key,
};

pub fn draw(studio: &Studio) {
    rooms(studio);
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

fn rooms(studio: &Studio) {
    use togle_native_terminal::pages::partners::TeamRooms;
    use togle_session::teams::{Candidate, Channel, Goal, Member, Setup, Stage, Team};
    let mut data = Setup::default();
    let mut team = Team {
        id: "release".into(),
        revision: 1,
        name: "Friday release".into(),
        members: vec![],
    };
    for (id, title, role, level) in [
        (1, "Product", "Lead", 0),
        (2, "Storefront", "Engineer", 1),
        (3, "Release checks", "Reviewer", 1),
    ] {
        data.candidates.push(Candidate {
            address: None,
            session: id,
            title: title.to_owned(),
            account: Some("Work".into()),
            provider: if id == 1 {
                Provider::Claude
            } else {
                Provider::Codex
            },
            running: true,
            enabled: true,
            tools: true,
            attached: true,
        });
        team.members.push(Member {
            session: id,
            role: role.into(),
            level,
            prompt: format!("You are the {role} for this team."),
            ..Member::default()
        });
    }
    data.teams.push(team.clone());
    let mut second = team.clone();
    second.id = "mobile".into();
    second.name = "Mobile".into();
    second.members.pop();
    data.teams.push(second);
    for (i,(text,answer)) in [
        ("Can I tell Maya that the export is fixed?",Some("The local tests passed. Staging still shows the previous build, so I’d wait for the new run.")),
        ("Ask Release checks to try the latest build and tell me what changed.",Some("The new run passed in Tokyo and Berlin. New York still shows yesterday’s date.")),
        ("Have Storefront look at New York.",None),
    ].into_iter().enumerate(){
        data.goals.insert(0,Goal{sent_at:None,channel:Channel::Room,id:format!("message-{i}"),team:team.id.clone(),
            revision:1, text:text.into(),stage:if answer.is_some(){Stage::Finished}else{Stage::Confirmed},
            summary:answer.map(str::to_owned),activity:vec![]});
    }
    for (name, size, empty) in [
        ("desk-team-chat", [1120., 725.], false),
        ("narrow-team-chat", [365., 640.], false),
        ("small-team-chat", [320., 420.], false),
        ("saved-team-chat", [950., 618.], true),
    ] {
        let mut preview = data.clone();
        if empty {
            preview.goals.clear();
        }
        let mut rooms = TeamRooms::default();
        rooms.refreshed(&preview, false, !empty);
        studio.shot(sized(name, size), |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    rooms.show(ui, &preview, false, None);
                });
        });
    }
}
