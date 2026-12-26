//! The dialogs that say which agent reaches an account.
use crate::{Shot, Studio, desk, phone};
use eframe::egui::Id;
use togle_native_terminal::{
    pages::route::*,
    ui::{AgentMark, Symbol},
    view,
};

/// The agents of the sample workspace, by their profile.
pub fn agent(profile: &str) -> Agent {
    let (id, name, host) = match profile {
        "work-codex" => ("codex", "Codex", "Studio PC"),
        "personal-claude" => ("claude", "Claude Code", "Studio PC"),
        "work-claude" => ("claude", "Claude Code", "VEGA"),
        _ => ("codex", "Codex", "VEGA"),
    };
    Agent {
        mark: AgentMark::of(id, name),
        name: name.into(),
        host: host.into(),
    }
}

pub fn route(profile: &str, service: &str, tool: &str) -> Route {
    let access = match service {
        "Calendar" => "Read, create and edit",
        "Slack" => "Read and reply",
        "Jira" => "Read and comment",
        _ if profile == "work-codex-remote" => "Read only",
        _ => "Read and send",
    };
    Route {
        agent: Some(agent(profile)),
        service: service.into(),
        tool: tool.into(),
        access: access.into(),
        issue: None,
    }
}

struct Sample {
    account: &'static str,
    profile: &'static str,
    service: &'static str,
    tool: &'static str,
    issue: Option<Issue>,
}

const MAIL: Sample = Sample {
    account: "Work",
    profile: "work-codex",
    service: "Email",
    tool: "Outlook Mail",
    issue: None,
};

fn calendar(issue: Issue) -> Sample {
    Sample {
        profile: "work-claude",
        service: "Calendar",
        tool: "Outlook Calendar",
        issue: Some(issue),
        ..MAIL
    }
}

impl Sample {
    fn way(&self, profile: &str) -> Route {
        let issue = self.issue.clone().filter(|_| profile == "work-claude");
        Route {
            issue,
            ..route(profile, self.service, self.tool)
        }
    }

    fn profiles(&self) -> &'static [&'static str] {
        match (self.account, self.service) {
            ("Personal", _) => &["personal-claude"],
            (_, "Email") => &["work-codex", "work-claude", "work-codex-remote"],
            _ => &["work-codex", "work-claude"],
        }
    }

    fn page(&self) -> AgentRoute {
        let route = self.way(self.profile);
        let actions: &[&str] = match self.service {
            "Calendar" => &["read", "create", "update"],
            "Slack" => &["read", "post"],
            "Email" if self.profile == "work-codex-remote" => &["read"],
            _ => &["read", "send"],
        };
        let agents = self.profiles().iter().map(|profile| {
            let way = self.way(profile);
            match way.issue {
                Some(_) => format!("{} · {}", way.label(), way.standing()),
                None if way.access == "Read only" => format!("{} · Read only", way.label()),
                None => way.label(),
            }
        });
        let mut words = "Geni asks this agent on its computer. You review each action.".to_owned();
        if ["Email", "Calendar"].contains(&self.service) {
            words += " Changing this agent pauses scheduled briefings.";
        }
        AgentRoute {
            title: format!("{} · {} agent", self.account, self.service),
            address: address(self.account).into(),
            agents: agents.collect(),
            chosen: self.profiles().iter().position(|one| *one == self.profile),
            facts: route.facts(self.profile, actions),
            route,
            tools: Vec::new(),
            notes: vec![(Symbol::Shield, words)],
            unassign: true,
            saved: self.profile == "work-codex"
                || self.service == "Calendar"
                || self.account == "Personal",
            question: None,
        }
    }
}

pub fn address(account: &str) -> &'static str {
    match account {
        "Personal" => "alex.m@example.net",
        _ => "alex@northstar.example",
    }
}

pub fn draw(studio: &Studio) {
    let asked = |briefing| {
        Some(format!(
            "Remove this source from both previews{briefing}? The agent, its MCP connection and your tasks stay in place."
        ))
    };
    let slack = || Sample {
        service: "Slack",
        tool: "Slack",
        ..MAIL
    };
    let with = |page: AgentRoute, question| AgentRoute { question, ..page };
    let brief = " and pause its briefing";
    let pages = [
        (desk("route"), MAIL.page()),
        (desk("route-remove"), with(MAIL.page(), asked(brief))),
        (
            desk("route-other"),
            Sample {
                profile: "work-claude",
                ..MAIL
            }
            .page(),
        ),
        (
            desk("route-reader"),
            Sample {
                profile: "work-codex-remote",
                ..MAIL
            }
            .page(),
        ),
        (
            desk("route-one"),
            Sample {
                account: "Personal",
                profile: "personal-claude",
                tool: "Gmail",
                ..MAIL
            }
            .page(),
        ),
        (desk("route-slack"), slack().page()),
        (desk("route-slack-remove"), with(slack().page(), asked(""))),
        (desk("route-expired"), calendar(Issue::Expired).page()),
        (desk("route-missing"), calendar(Issue::Missing).page()),
        (desk("route-offline"), calendar(Issue::Offline).page()),
        (phone("phone-route"), MAIL.page()),
        (phone("phone-route-remove"), with(MAIL.page(), asked(brief))),
    ];
    for (shot, page) in pages {
        let app = shot.size[0];
        show(studio, shot, |p| agent_route(p, &page, app));
    }
    // The same dialog from the controls of the account's agent, where the
    // sample calls the computers by other names.
    for (name, profile) in [
        ("desk-acc-connection", "work-codex"),
        ("desk-acc-connection-other", "work-claude"),
    ] {
        let page = AgentRoute {
            agents: vec![
                "Codex · My computer".into(),
                "Claude Code · Remote PC".into(),
            ],
            chosen: Some(usize::from(profile == "work-claude")),
            ..Sample { profile, ..MAIL }.page()
        };
        show(studio, desk(name), |p| agent_route(p, &page, 1440.));
    }
    let repair = |issue, opened| {
        let sample = calendar(issue);
        let route = sample.way(sample.profile);
        let account = format!("{} · {}", sample.account, address(sample.account));
        RepairAgent::new(route, account, true, opened)
    };
    // The design has no computers, so this step speaks of a simulation.
    let preview = RepairAgent {
        heading: "Agent setup preview".into(),
        text: "In Claude Code on VEGA, enable Outlook Calendar MCP for this profile and verify the address above. Return here to check its tools.".into(),
        note: "This simulation assumes setup succeeded when you recheck. No credentials are requested.".into(),
        ..repair(Issue::Missing, true)
    };
    let pages = [
        (desk("repair-expired"), repair(Issue::Expired, false)),
        (desk("repair-missing"), repair(Issue::Missing, false)),
        (desk("repair-open"), preview),
    ];
    for (shot, page) in pages {
        let app = shot.size[0];
        show(studio, shot, |p| repair_agent(p, &page, app));
    }
}

/// Shows one dialog alone.
pub fn show<'a, A: 'a>(
    studio: &Studio,
    shot: Shot,
    page: impl Fn(&'static togle_native_terminal::theme::Palette) -> view::Dialog<'a, A>,
) {
    let narrow = shot.phone || shot.size[0] < 740.;
    studio.shot(shot, |ctx| {
        let p = togle_native_terminal::theme::palette(&ctx.style().visuals);
        view::dialog(ctx, Id::new("dialog"), narrow, page(p));
    });
}
