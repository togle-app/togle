use super::*;

#[test]
fn setup_starts_as_an_editable_prompt_and_preserves_hidden_drafts() {
    let mut draft = super::super::PromptDraft::default();
    for (page, service) in [
        (Page::Inbox, Service::Email),
        (Page::Meetings, Service::Calendar),
    ] {
        assert!(prefill(&mut draft, page));
        assert_eq!(
            togle_session::geni_workspace::commands::service_setup(&draft.text),
            Some(service)
        );
        draft.text.clear();
    }
    draft.text = "My open question".into();
    assert!(!prefill(&mut draft, Page::Inbox));
    assert_eq!(draft.text, "My open question");
    draft.connection_changed();
    assert!(!prefill(&mut draft, Page::Meetings));
    assert!(draft.needs_review() && draft.text.is_empty());
}
#[test]
fn a_check_link_preserves_the_service_and_host_and_never_replaces_a_draft() {
    let mut draft = super::super::PromptDraft::default();
    let question = Suggestion::manage(Service::Calendar, Some("Lab server")).unwrap();
    assert!(prefill(&mut draft, question));
    assert_eq!(draft.text, "Manage my Calendar checks on Lab server");
    assert!(!prefill(
        &mut draft,
        Suggestion::manage(Service::Email, None).unwrap()
    ));
    assert_eq!(draft.text, "Manage my Calendar checks on Lab server");
    for name in [
        "VPS",
        "This computer",
        "Work on Lab",
        "x\ny",
        "Work every day",
        "",
    ] {
        assert!(
            Suggestion::manage(Service::Email, Some(name)).is_none(),
            "{name}"
        );
    }
}

/// SRC-11: the question names the account and the computer that Geni opens.
#[test]
fn a_status_question_names_the_account_and_its_computer() {
    let mut draft = super::super::PromptDraft::default();
    let question = Suggestion::review(Service::Email, "Work", "Studio PC").unwrap();
    assert!(prefill(&mut draft, question));
    assert_eq!(draft.text, "Review Work Email checks on Studio PC");
    let secret = format!("ghp_{}", "a1B2".repeat(9));
    for (account, host) in [("", "Studio PC"), ("Work", ""), ("Work", secret.as_str())] {
        assert!(Suggestion::review(Service::Email, account, host).is_none());
    }
}

fn report(query: &Query, ready: bool, state: State) -> Response {
    let other = query.host.id == "vps";
    Response::Options(Report {
        service: query.request.service,
        issued: 7,
        folder: "Work".into(),
        timezone: "UTC".into(),
        reading: false,
        choices: vec![Candidate {
            name: "Reports".into(),
            key: if other { "a" } else { "b" }.repeat(64),
            offer: if other { "c" } else { "d" }.repeat(64),
            remaining: Some(59),
            ready,
            state,
            checks: None,
            job: None,
            github: None,
        }],
        reserve: 20,
        tools: Some(vec!["search_threads".into()]),
        cli: None,
    })
}
impl Panel {
    fn submit(&mut self, pick: Pick, offer: &str, change: Change, now: Instant) -> Option<Query> {
        self.review(pick, offer, change, now)?;
        self.send_review(now)
    }
}

fn hosts() -> Vec<Host> {
    vec![
        Host::local("Work"),
        Host {
            id: "vps".into(),
            name: "Cloud".into(),
            server: true,
            scope: "one".into(),
        },
    ]
}
fn connected(server_ready: bool, local: State, prompt: &str) -> Panel {
    let mut panel = Panel::default();
    panel.open(Service::Email, prompt);
    panel.roster(hosts());
    let now = Instant::now();
    for _ in 0..2 {
        let Some(query) = panel.next(now, "") else {
            break;
        };
        let response = if query.host.server {
            report(&query, server_ready, State::Available)
        } else {
            report(&query, true, local)
        };
        panel.receive(&query, Some(response));
    }
    assert!(panel.next(now, "").is_none());
    panel
}

#[test]
fn back_returns_to_the_open_service_only_from_its_nested_guide() {
    let mut panel = connected(true, State::Paused, "Set up Inbox and Meetings");
    panel.selection = panel.recommend(Instant::now(), "");
    let first = panel.selection.clone().unwrap();
    panel.guide = true;
    panel.go_back();
    assert!(panel.shown() && !panel.guide_open());
    assert_eq!(panel.selection, Some(first));
    panel.go_back();
    assert!(!panel.shown() && panel.selection.is_none());
    panel.guide();
    panel.go_back();
    assert!(!panel.shown());
}

#[test]
fn retry_a_cold_server_probe_once_without_changing_a_review() {
    let at = Instant::now();
    for connected in [false, true] {
        let mut panel = Panel::default();
        panel.open(Service::Calendar, "Set up my calendar");
        panel.roster(hosts());
        let probe = panel.next(at, "").unwrap();
        assert_eq!(probe.host.id, "vps");
        panel.receive(&probe, None);
        assert!(panel.recommend(at, "").is_none());
        let retry = panel.next(at, "").unwrap();
        assert_eq!(retry.host, probe.host);
        assert!(retry.request.confirm.is_none());
        panel.receive(
            &retry,
            connected.then(|| report(&retry, true, State::Available)),
        );
        let pc = panel.next(at, "").unwrap();
        assert!(pc.host.id.is_empty());
        panel.receive(&pc, Some(report(&pc, true, State::Available)));
        assert!(panel.next(at, "").is_none());
        assert_eq!(
            panel.recommend(at, "").unwrap().id,
            if connected { "vps" } else { "" }
        );
    }
}

#[test]
fn a_named_service_only_contacts_that_host_until_the_picker_is_explicitly_widened() {
    let mut panel = Panel::default();
    let now = Instant::now();
    panel.open(Service::Email, "Set up email and calendar on Cloud");
    panel.roster(hosts());
    let target = panel.next(now, "").unwrap();
    assert_eq!(target.host.id, "vps");
    panel.receive(&target, Some(report(&target, true, State::Available)));
    assert!(!panel.checking_hosts(""));
    assert!(panel.next(now, "").is_none());
    panel.selection = panel.recommend(now, "");
    assert_eq!(panel.selection.as_ref().unwrap().id, "vps");
    panel.roster(vec![Host::local("Work")]);
    assert!(panel.selection.is_none() && !panel.checking_hosts(""));
    assert!(panel.next(now, "").is_none());
    panel.show_all();
    let computer = panel.next(now, "").unwrap();
    assert_eq!(computer.host.id, "");
    panel.receive(&computer, Some(Response::Denied));
    panel.choose_service(Service::Calendar);
    assert!(panel.next(now, "").is_none());
    panel.open(Service::Email, "Set up email on this computer");
    panel.roster(hosts());
    assert_eq!(panel.next(now, "vps").unwrap().host.id, "vps");
}
#[test]
fn preference_follows_available_hosts_and_keeps_existing_assignments() {
    for (server, desktop, prompt, best) in [
        (true, State::Available, "/email-agent", Some("vps")),
        (false, State::Available, "/email-agent", Some("")),
        (true, State::Scheduled, "/email-agent", Some("")),
        (
            true,
            State::Available,
            "Set up email on this computer",
            Some(""),
        ),
        (true, State::Available, "Set up email on Cloud", Some("vps")),
        (
            true,
            State::Available,
            "Check email on Cloud daily",
            Some("vps"),
        ),
        (
            true,
            State::Available,
            "Check email on this computer on weekdays",
            Some(""),
        ),
        (false, State::Available, "Set up email on my VPS", None),
        (true, State::Available, "Set up email on Other", None),
    ] {
        let panel = connected(server, desktop, prompt);
        assert_eq!(
            panel
                .recommend(Instant::now(), "")
                .as_ref()
                .map(|p| p.id.as_str()),
            best
        );
    }
}
#[test]
fn one_question_can_open_two_independent_permission_and_schedule_reviews() {
    let mut panel = connected(true, State::Available, "Set up email and meetings on Cloud");
    assert_eq!(panel.plan, vec![Service::Email, Service::Calendar]);
    let now = Instant::now();
    let selected = panel.recommend(now, "").unwrap();
    panel.selection = Some(selected.clone());
    panel.choose_service(Service::Jira);
    assert_eq!(panel.service, Some(Service::Email));
    panel
        .review(selected, &"c".repeat(64), Change::Schedule, now)
        .unwrap();
    panel.choose_service(Service::Calendar);
    assert_eq!(panel.service, Some(Service::Email));
    let first = panel.send_review(now).unwrap();
    panel.choose_service(Service::Calendar);
    assert_eq!(panel.service, Some(Service::Email));
    panel.receive(&first, Some(Response::Accepted(Change::Schedule)));
    panel.choose_service(Service::Calendar);
    assert!(panel.selection.is_none() && panel.completed.is_none());
    assert!(panel.recommend(now, "").is_none());
    assert!(panel.sources.values().all(|s| s.report.is_none()));
    assert_eq!(panel.preferred.as_ref().unwrap().label(), "Cloud");
    let second = panel.next(now, "").unwrap();
    assert_eq!(second.request, Request::review(Service::Calendar));
    panel.receive(&first, Some(Response::Accepted(Change::Schedule)));
    assert!(panel.waiting());
    panel.receive(&second, Some(Response::Denied));
    assert!(panel.next(now, "").is_none());
    assert!(panel.sources[""].report.is_none());
    assert!(panel.recommend(now, "").is_none());
    assert!(panel.next(now, "").is_none());
    panel.choose_service(Service::Email);
    let back = panel.next(now, "").unwrap();
    assert_eq!(back.request, Request::review(Service::Email));
}

#[test]
fn a_review_never_relocates_or_retries_a_check() {
    let mut panel = connected(true, State::Available, "/email-agent");
    let now = Instant::now();
    let pick = panel.recommend(now, "").unwrap();
    panel.selection = Some(pick.clone());
    assert!(
        panel
            .submit(pick.clone(), &"d".repeat(64), Change::Schedule, now)
            .is_none()
    );
    let query = panel
        .submit(pick.clone(), &"c".repeat(64), Change::Schedule, now)
        .unwrap();
    assert!(panel.writing() && panel.next(now, "").is_none());
    let mut wrong = query.clone();
    wrong.host.id = "other".into();
    panel.receive(&wrong, Some(Response::Accepted(Change::Schedule)));
    assert!(panel.writing());
    panel.failed();
    assert!(!panel.writing());
    assert!(panel.status.as_ref().unwrap().contains("Couldn’t confirm"));
    let next = panel.next(now + Duration::from_secs(25), "").unwrap();
    assert!(next.request.confirm.is_none());
    panel.receive(&next, Some(report(&next, true, State::Available)));
    let mut replacement = hosts();
    replacement[1].scope = "two".into();
    panel.roster(replacement);
    assert!(panel.selection.is_none() && panel.choosing);
    assert!(
        panel
            .submit(pick, &"c".repeat(64), Change::Schedule, now)
            .is_none()
    );
}
#[test]
fn refreshing_the_selected_host_clears_stale_success_text() {
    let mut panel = connected(true, State::Available, "/email-agent");
    let now = Instant::now();
    let pick = panel.recommend(now, "").unwrap();
    panel.selection = Some(pick.clone());
    let query = panel
        .submit(pick.clone(), &"c".repeat(64), Change::Schedule, now)
        .unwrap();
    panel.receive(&query, Some(Response::Accepted(Change::Schedule)));
    let next = panel.next(now, "").unwrap();
    panel.receive(&next, Some(report(&next, true, State::Scheduled)));
    assert_eq!(panel.confirmation(now), Some("First check complete."));
    let received = panel.sources["vps"].at.unwrap();
    assert!(
        panel
            .confirmation(received + TTL - Duration::from_millis(1))
            .is_some()
    );
    assert!(panel.confirmation(received + TTL).is_none());
    panel.sources.get_mut("vps").unwrap().at = None;
    let next = panel.next(now, "").unwrap();
    panel.receive(&next, Some(Response::Denied));
    assert!(panel.completed.is_none() && panel.confirmation(now).is_none());
    assert!(panel.option(&pick, now).is_none());
    assert!(
        panel
            .submit(pick, &"c".repeat(64), Change::Pause, now)
            .is_none()
    );
}
#[test]
fn a_tap_during_refresh_keeps_only_the_original_approval() {
    for condition in [
        "ready",
        "grant lost",
        "changed worker",
        "busy",
        "closed",
        "expired",
    ] {
        let mut panel = connected(true, State::Available, "/email-agent");
        let now = Instant::now();
        let pick = panel.recommend(now, "").unwrap();
        panel.selection = Some(pick.clone());
        let time = now + Duration::from_secs(16);
        let refresh = panel.next(time, "").unwrap();
        panel
            .review(pick.clone(), &"c".repeat(64), Change::Schedule, time)
            .unwrap();
        assert!(panel.writing() && panel.send_review(time).is_none());
        assert!(
            panel
                .review(pick, &"c".repeat(64), Change::Schedule, time)
                .is_none()
        );
        let mut answer = report(&refresh, condition != "busy", State::Available);
        if let Response::Options(report) = &mut answer {
            report.issued += 1;
            report.choices[0].offer = "9".repeat(64);
            if condition == "changed worker" {
                report.choices[0].key = "3".repeat(64);
            }
        }
        if condition == "grant lost" {
            answer = Response::Denied;
        }
        if condition == "closed" {
            panel.close();
        }
        panel.receive(&refresh, Some(answer));
        let after = if condition == "expired" {
            time + Duration::from_secs(8)
        } else {
            time
        };
        let send = panel.send_review(after);
        if condition == "ready" {
            let query = send.unwrap();
            let original = query.request.confirm.as_ref().unwrap();
            assert_eq!(original.issued, 7);
            assert_eq!(original.offer, "c".repeat(64));
            panel.receive(&query, None);
        } else {
            assert!(send.is_none(), "{condition}");
        }
        assert!(!panel.writing() && panel.send_review(after).is_none());
    }
}

#[test]
fn no_stale_or_renamed_selection_can_accept_a_tap() {
    let mut panel = connected(true, State::Available, "/email-agent");
    let now = Instant::now();
    let pick = panel.recommend(now, "").unwrap();
    panel.selection = Some(pick.clone());
    assert!(
        panel
            .submit(pick.clone(), &"c".repeat(64), Change::Schedule, now + TTL)
            .is_none()
    );
    panel.close();
    assert!(
        panel
            .submit(pick, &"c".repeat(64), Change::Schedule, now)
            .is_none()
    );
}

#[test]
fn the_guide_never_asks_for_a_command_from_the_source_code() {
    use crate::ui::probe::Probe;
    for density in [Density::Desktop, Density::Touch] {
        let mut panel = Panel::default();
        panel.guide();
        panel.roster(hosts());
        let mut probe = Probe::new(density);
        probe.show(|ui| {
            panel.show(ui, density, "", true, true);
        });
        assert!(probe.says("VPS in this group · Cloud"));
        for command in ["npm", "dev:", "--host", "SSH alias"] {
            assert!(!probe.says(command), "{density:?} {command}");
        }
        // Only the computer installs something on a server.
        let desktop = density == Density::Desktop;
        assert_eq!(probe.says("install.sh"), desktop);
        assert_eq!(probe.offers("Copy command"), desktop);
        let computer = "Open Togle on the managing computer and ask Geni there";
        assert_eq!(probe.says(computer), !desktop);
    }
}

const APP: &str = "northstar/storefront";

/// This computer offers its GitHub CLI beside the MCP connection.
fn github(cli: GithubCli, own: State, change: impl Fn(&mut Report)) -> Panel {
    let mut panel = Panel::default();
    panel.open(Service::Github, "Set up GitHub checks on this computer");
    panel.roster(vec![Host::local("Work")]);
    let query = panel.next(Instant::now(), "").unwrap();
    let Response::Options(mut answer) = report(&query, true, own) else {
        unreachable!()
    };
    answer.cli = Some(cli);
    answer.tools = Some(vec!["get_me".into(), "issue_read".into()]);
    if cli == GithubCli::Ready {
        let mut choice = answer.choices[0].clone();
        choice.name = Candidate::through_github(&choice.name, APP);
        choice.key = "e".repeat(64);
        choice.offer = "f".repeat(64);
        choice.state = State::Available;
        choice.github = Some(APP.into());
        answer.choices.push(choice);
    }
    change(&mut answer);
    assert!(answer.valid());
    panel.receive(&query, Some(Response::Options(answer)));
    panel
}

/// Someone sees both sources and takes one of them. Only a check that exists
/// opens by itself, with the source that it has.
#[test]
fn nothing_chooses_github_cli_for_someone() {
    let now = Instant::now();
    let picked = |panel: &Panel| panel.recommend(now, "").map(|pick| pick.worker);
    let own = Some("b".repeat(64));
    let same = |_: &mut Report| {};
    assert_eq!(
        picked(&github(GithubCli::Ready, State::Available, same)),
        None
    );
    assert_eq!(
        picked(&github(GithubCli::Looking, State::Available, same)),
        None
    );
    assert_eq!(
        picked(&github(GithubCli::Missing, State::Available, same)),
        own
    );
    assert_eq!(
        picked(&github(GithubCli::Ready, State::NeedsAccess, same)),
        own
    );
    let looking = github(GithubCli::Looking, State::Available, same);
    assert!(looking.sources[""].due(now + Duration::from_secs(2)));
}

/// What the agent gets stands there before the first press on "Check".
#[test]
fn a_review_says_what_the_agent_gets() {
    use crate::ui::probe::Probe;
    use togle_session::{github::ABOUT, reading::promise};
    let limited = promise(togle_session::Provider::Codex);
    let seen = |density, mut panel: Panel, worker: &str| {
        if !worker.is_empty() {
            panel.selection = Some(Pick {
                id: String::new(),
                worker: worker.repeat(64),
            });
        }
        let mut probe = Probe::new(density);
        probe.show(|ui| {
            panel.show(ui, density, "", true, false);
        });
        probe
    };
    let same = |_: &mut Report| {};
    for density in [Density::Desktop, Density::Touch] {
        let make = || github(GithubCli::Ready, State::Available, same);
        let list = seen(density, make(), "");
        assert!(list.offers("Reports, GitHub CLI, northstar/storefront"));
        assert!(list.offers("Reports, MCP connection"));

        let mcp = seen(density, make(), "b");
        assert!(mcp.says(limited) && mcp.says("GitHub tools: get_me, issue_read"));
        assert!(!mcp.says(ABOUT));

        let cli = seen(density, make(), "e");
        assert!(cli.says("GitHub CLI on this computer · northstar/storefront"));
        assert!(cli.says(ABOUT) && !cli.says("GitHub tools:") && !cli.says(limited));

        let out = github(GithubCli::SignedOut, State::Available, same);
        let out = seen(density, out, "b");
        assert!(out.says("Run “gh auth login” there."));

        // A host from before the limits is not described as limited.
        let older = |report: &mut Report| {
            (report.tools, report.cli) = (None, None);
            report.choices.truncate(1);
        };
        let older = seen(
            density,
            github(GithubCli::Ready, State::Available, older),
            "b",
        );
        assert!(older.says("Togle on this computer is older and doesn’t limit the agent."));
        assert!(!older.says(limited));
    }
}
