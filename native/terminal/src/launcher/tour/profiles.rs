//! The agent profiles of the made-up computer: which ones the launchers offer,
//! and which one Geni answers with.
use super::{Page, Tour, geni, sample::Work, sample::reply};
use crate::geni::Thing;
use eframe::egui::pos2;
use serde_json::{Value, json};

/// What this host keeps between two requests. Every other tour gets the
/// profiles that all areas share.
#[derive(Default)]
pub struct State {
    /// The profiles as provider and name. Empty leaves the shared ones.
    all: Vec<(&'static str, &'static str)>,
    hidden: Vec<String>,
    /// What new work of an account starts with, by the names of the jobs.
    defaults: Vec<String>,
    /// The profile that Geni answers with, by its id.
    geni: String,
    /// What the other profile of Geni keeps.
    apart: geni::State,
    /// Another agent took over the work e-mail, and how far it is.
    source: Option<Source>,
}

struct Source {
    profile: Value,
    version: u64,
    checked: bool,
}

/// The jobs that read the work e-mail and the personal one.
const EMAIL: u64 = 21;
const PERSONAL: u64 = 25;

impl State {
    fn rows(&self, hidden: bool) -> Vec<Value> {
        let rows = self.all.iter().map(|(provider, name)| {
            let id = format!("{provider}-{}", name.to_lowercase());
            json!({"provider": provider, "id": id, "name": name})
        });
        rows.filter(|row| self.hides(row["id"].as_str().unwrap()) == hidden)
            .collect()
    }

    fn hides(&self, id: &str) -> bool {
        self.hidden.iter().any(|hidden| hidden == id)
    }

    fn setup(&self) -> Option<Value> {
        let agents = [("codex", "/fixture/codex"), ("claude", "/fixture/claude")];
        let agents = agents.map(|(one, path)| json!({"provider": one, "executable": path}));
        let rows = (self.rows(false), self.rows(true));
        reply(
            "local_setup",
            json!({
                "agents": agents, "profiles": rows.0, "hidden": rows.1,
                "can_delete_profiles": true,
                "defaults": self.defaults,
            }),
        )
    }

    /// The Codex profiles, as the AI accounts of Geni.
    fn accounts(&self) -> Option<Value> {
        let own = self.all.iter().filter(|(provider, _)| *provider == "codex");
        let rows = own.map(|(_, name)| {
            let id = format!("codex-{}", name.to_lowercase());
            json!({
                "source": {"kind": "profile", "id": id}, "name": name, "local": false,
                "state": "connected", "default": id == self.geni, "spaces": [],
            })
        });
        reply(
            "geni_connections",
            json!({"at": self.geni, "rows": rows.collect::<Vec<_>>(), "routes": []}),
        )
    }
}

/// The work e-mail and the agent that reads it. A new one starts without
/// reports and conversations, as on a real host.
fn email(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    let source = &mut work.profiles.source;
    match name {
        "save_scheduled_job" if action["id"] == EMAIL => {
            let version = action["version"].as_u64()? + 1;
            *source = Some(Source {
                profile: action["schedule"]["profile"].clone(),
                version,
                checked: false,
            });
            work.geni = geni::State::default();
            let row = json!({
                "id": EMAIL, "version": version, "enabled": false, "next_at": null,
                "schedule": action["schedule"], "latest": null,
            });
            reply("scheduled_job", row)
        }
        "run_scheduled_job" if action["id"] == EMAIL => {
            source.as_mut()?.checked = true;
            let run = json!({
                "id": 900, "at": work.now, "state": "finished", "session": null, "notice": null,
            });
            reply("job_run", run)
        }
        "scheduled_jobs" => {
            let source = source.as_ref()?;
            let (profile, version) = (source.profile.clone(), source.version);
            let mut all = work.jobs();
            for row in all["jobs"].as_array_mut()? {
                if row["id"] == EMAIL {
                    row["schedule"]["profile"] = profile.clone();
                    row["version"] = json!(version);
                } else if row["id"] == PERSONAL {
                    // One agent reads the e-mail of one account only.
                    row["schedule"]["profile"] = json!("codex-personal");
                }
            }
            reply("scheduled_jobs", all)
        }
        "service_reports" if action["job"] == EMAIL && !source.as_ref()?.checked => {
            reply("service_reports", json!([]))
        }
        _ => None,
    }
}

/// Comes before the answers that all areas share.
pub fn answer(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    if work.profiles.all.is_empty() {
        return None;
    }
    if let Some(reply) = email(work, name, action) {
        return Some(reply);
    }
    let state = &mut work.profiles;
    match name {
        "local_setup" => state.setup(),
        "delete_profile" => {
            let id = action["profile"]["id"].as_str()?;
            assert!(state.hides(id));
            state
                .all
                .retain(|(provider, name)| format!("{provider}-{}", name.to_lowercase()) != id);
            state.setup()
        }
        "choose_profile" => {
            let id = action["id"].as_str()?.to_owned();
            state.hidden.retain(|hidden| *hidden != id);
            if action["choice"] == "hide" {
                state.hidden.push(id);
            } else if action["choice"] == "first" {
                // Every tour chooses for Work only.
                state.defaults = vec![match action["provider"].as_str()? {
                    "codex" => id,
                    provider => format!("{provider}:{id}"),
                }];
            }
            state.setup()
        }
        "geni_connection" => reply(
            "geni_connection",
            json!({
                "available": true, "memory": true, "history": true, "model": null,
                "chat_model": {"id": "GPT-5.4"}, "profile": state.geni, "context": state.geni,
                "unavailable": state.hides(&state.geni),
            }),
        ),
        "geni_connections" => {
            let command = &action["command"];
            if command["op"] == "use" {
                command["source"]["id"]
                    .as_str()?
                    .clone_into(&mut state.geni);
                // Each profile has a history of its own.
                std::mem::swap(&mut state.apart, &mut work.geni);
            }
            state.accounts()
        }
        _ => None,
    }
}

/// A window with these profiles.
fn began(all: &[(&'static str, &'static str)]) -> Option<Tour> {
    let tour = Tour::begin()?;
    let mut work = tour.host.work.lock().unwrap();
    work.profiles.all = all.to_vec();
    work.profiles.geni = "codex-work".into();
    drop(work);
    Some(tour)
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_permanently_deletes_a_removed_profile() {
    let Some(mut tour) = began(&[("codex", "Roman"), ("codex", "Work"), ("claude", "Default")])
    else {
        return;
    };
    tour.window.reload_setup();
    tour.until("local profiles ready", |tour| {
        tour.window.setup.can_delete_profiles
    });
    tour.open(Page::AiConnection);
    tour.press("Agent profiles");
    tour.press("Remove Codex · Roman");
    tour.press("Delete permanently Codex · Roman");
    tour.see("Permanently delete Codex · Roman?");
    tour.picture("profile-delete-review");
    tour.press("Keep Codex · Roman");
    assert!(tour.host.asked("delete_profile").is_empty());
    tour.press("Delete permanently Codex · Roman");
    tour.press("Confirm deletion of Codex · Roman");
    tour.until("profile gone", |tour| tour.count("Roman") == 0);
    assert_eq!(tour.host.asked("delete_profile").len(), 1);
    tour.see("Work");
}

/// CHT-05. Geni waits for the CLI profile that someone hid. Another profile
/// starts with an empty conversation, and the first one goes on where it
/// was.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_waits_for_a_hidden_cli_profile() {
    let all = [("codex", "Work"), ("codex", "Personal"), ("claude", "Work")];
    let Some(mut tour) = began(&all) else {
        return;
    };
    tour.rest(1.);
    tour.window.geni.open = true;
    tour.window.geni.ask("Which release is next?".into());
    tour.see("Which release is next?");
    tour.rest(4.);
    let asked = tour.host.asked("ask_geni_workspace").len();
    assert_eq!(asked, 1);
    tour.window.geni.keep_words("Tell Maya about the date");
    tour.open(Page::AiConnection);
    tour.press("Agent profiles");
    tour.press("Remove Codex · Work");
    tour.press("Close dialog");
    tour.see("The selected CLI is unavailable. Choose a profile in Geni settings.");
    assert_eq!(tour.count("Which release is next?"), 0);
    tour.picture("geni-cli-hidden");
    // A question from another page waits as well.
    tour.window.geni.ask("What is waiting for me?".into());
    tour.rest(1.);
    assert_eq!(tour.host.asked("ask_geni_workspace").len(), asked);

    tour.press("Geni settings");
    tour.see("Normal Geni CLI");
    tour.see("Unavailable");
    tour.picture("geni-cli-pick");
    tour.press("Normal Geni CLI");
    tour.press("Codex · Personal");
    tour.press("Close dialog");
    // The unsent words wait for a decision before another profile gets them.
    tour.press("Review draft");
    tour.see("Tell Maya about the date");
    assert_eq!(tour.count("The selected CLI is unavailable"), 0);
    assert_eq!(tour.count("Which release is next?"), 0);
    tour.picture("geni-cli-other");
    assert_eq!(tour.host.asked("ask_geni_workspace").len(), asked);

    tour.open(Page::AiConnection);
    tour.press("Agent profiles");
    tour.press("Restore Codex · Work");
    tour.press("Ask Geni");
    tour.press("Normal Geni CLI");
    tour.press("Codex · Work");
    tour.press("Close dialog");
    tour.press("Review draft");
    tour.press("Use draft here");
    tour.see("Tell Maya about the date");
    tour.see("Which release is next?");
    tour.picture("geni-cli-back");
    assert_eq!(tour.host.asked("ask_geni_workspace").len(), asked);
}

/// SET-06. A new session of Work starts with the chosen default. Personal and
/// the sessions that run keep theirs.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_starts_new_sessions_with_the_default_of_the_account() {
    let all = [
        ("codex", "Work"),
        ("codex", "Personal"),
        ("codex", "Studio"),
        ("claude", "Work"),
        ("claude", "Personal"),
    ];
    let Some(mut tour) = began(&all) else {
        return;
    };
    tour.until("one session of Codex with Work", |tour| {
        tour.count("Storefront, Linked task, Codex, Work") == 1
    });
    tour.press("New session");
    tour.see("Codex · Work");
    tour.press("Cancel");

    tour.open(Page::AiConnection);
    tour.press("Agent profiles");
    tour.see("Default Work profile: Codex · Work");
    tour.picture("profiles-accounts");
    tour.press("Default Work profile");
    tour.press("Claude Code · Work");
    tour.see("Default Work profile: Claude Code · Work");
    tour.see("Default Personal profile: Codex · Personal");
    tour.picture("profiles-default");
    let asked = tour.host.asked("choose_profile");
    assert_eq!(asked.len(), 1, "{asked:?}");
    tour.scroll(4000.);
    tour.picture("profiles-others");
    tour.press("Add agent profile");
    tour.picture("profiles-add");
    tour.press("Cancel");
    tour.press("Close dialog");
    tour.press("New session");
    tour.see("Claude Code · Work");
    tour.picture("profiles-new-session");
    assert_eq!(tour.count("Storefront, Linked task, Codex, Work"), 1);
}

impl Tour {
    /// The panel with the conversation about the letter that Maya sent.
    fn ask_about_letter(&mut self, words: &str) {
        self.open(Page::Inbox);
        self.see("Can we ship on Friday?");
        let letter = |tour: &Self| {
            let mut letters = tour.window.inbox.your_turn().into_iter();
            letters.find(|row| row.title.starts_with("Can we"))
        };
        self.until("the letter waits for an answer", |tour| {
            letter(tour).is_some()
        });
        let thing = Thing::Letter(letter(self).unwrap().key.clone());
        self.window.geni.ask_about(thing, words);
        self.see(words);
    }

    /// Gives the work e-mail to another agent.
    fn change_agent(&mut self, name: &str) {
        self.open(Page::AiConnection);
        self.press("Connected tools");
        self.see("One agent can handle every tool in an account.");
        self.until("the tools of the accounts", |tour| {
            tour.count("Work Email agent") + tour.count("Individual tools") > 0
        });
        if self.count("Work Email agent") == 0 {
            // Work is the first account, and both have this line.
            let nodes = self.nodes.iter().map(|(_, node)| node);
            let lines = nodes.filter(|node| node.label() == Some("Individual tools"));
            let bounds = lines.filter_map(|node| node.bounds());
            let first = bounds
                .min_by(|a, b| a.y0.total_cmp(&b.y0))
                .expect("the line");
            let scale = f64::from(self.ctx.pixels_per_point()) * 2.;
            let middle = [first.x0 + first.x1, first.y0 + first.y1];
            let [x, y] = middle.map(|both| (both / scale) as f32);
            self.click(pos2(x, y));
        }
        self.press("Work Email agent");
        self.press("Email agent: ");
        self.press(name);
        self.see("Another agent starts fresh.");
        self.picture("source-agent");
        let saved = self.host.asked("save_scheduled_job").len();
        self.press("Use this agent");
        self.until("the source has another agent", |tour| {
            tour.host.asked("save_scheduled_job").len() > saved
                && tour.count("Another agent starts fresh.") == 0
        });
        self.press("Close dialog");
        self.until("the dialog is closed", |tour| {
            tour.count("Close dialog") == 0
        });
    }

    fn sessions_of_geni(&mut self) {
        let ctx = self.ctx.clone();
        self.window.browse_leads(&ctx);
        self.see("Search Geni sessions");
    }
}

/// MCP-05. Another agent of a source starts with an empty conversation, and
/// the pin of the one before it goes. The first agent gets nothing back.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_starts_another_agent_without_the_old_conversation() {
    let question = "What does Maya need by Friday?";
    let all = [("codex", "Work"), ("codex", "Personal"), ("claude", "Work")];
    let Some(mut tour) = began(&all) else {
        return;
    };
    tour.host.work.lock().unwrap().profiles.source = Some(Source {
        profile: json!("codex-work"),
        version: 1,
        checked: true,
    });
    tour.rest(1.5);
    tour.ask_about_letter(question);
    tour.see("before her 3 PM customer call.");
    tour.press("Pin conversation");
    tour.see("Unpin conversation");
    tour.sessions_of_geni();
    tour.see("Pinned");
    tour.picture("source-pinned");

    tour.change_agent("Claude Code · ");
    tour.sessions_of_geni();
    tour.until("no pin", |tour| tour.count("Pinned") == 0);
    tour.picture("source-no-pin");
    tour.press("Ask Geni here");
    tour.see("Pin conversation");
    tour.until("an empty conversation", |tour| tour.count(question) == 0);
    tour.picture("source-new-agent");
    tour.ask_about_letter("Draft a reply to her");
    tour.see("I’ll send you an update before your call.");

    // The first agent comes back, and finds neither conversation.
    tour.change_agent("Codex · Work");
    tour.press("Ask Geni here");
    tour.see("Pin conversation");
    tour.until("an empty conversation", |tour| {
        tour.count(question) + tour.count("Draft a reply to her") == 0
    });
    tour.picture("source-first-agent-again");
    println!("not answered: {:?}", tour.host.unknown());
}
