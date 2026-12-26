//! What the made-up host says about Geni and the first setup, and steps through it.
mod steps;

use super::sample::{Work, reply};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use togle_session::{geni_manage, whole::Unseen};

/// What this host keeps between two requests.
#[derive(Default)]
pub struct State {
    /// Nobody set anything up on this computer.
    pub fresh: bool,
    /// The switch of Geni on this computer, when a walk turns it off.
    off: Option<bool>,
    /// The host can't read what someone chose about Geni.
    unread: bool,
    asked: BTreeMap<u64, Question>,
    /// The turns of the main conversation, and of those about an item.
    turns: BTreeMap<String, Vec<Value>>,
    /// The turns of the main conversation that come only when someone asks.
    pub older: Vec<Value>,
    /// The profile that Geni uses instead of the first one, and what the
    /// others talked about.
    profile: Option<String>,
    others: BTreeMap<String, BTreeMap<String, Vec<Value>>>,
    /// The list of the conversations about items.
    rows: Vec<Value>,
    changes: u64,
    preferences: Vec<Value>,
    /// A goal that someone saved before Tasks planned them.
    pub goal: Option<String>,
    /// Alerts that were on the screen.
    seen: Vec<String>,
    /// The agents that someone added by their command.
    programs: Vec<Value>,
    /// The account whose models someone asked for last.
    listed: Option<Value>,
}

struct Question {
    text: String,
    topic: Value,
    polls: u32,
}

/// The main conversation has no topic.
fn key(topic: &Value) -> String {
    topic["id"].as_str().unwrap_or_default().to_owned()
}

fn target(session: u64) -> Value {
    json!({"session": session, "version": "1"})
}

fn session(id: u64, title: &str, agent: &str, state: &str) -> Value {
    json!({
        "target": target(id), "title": title, "project": "storefront", "agent": agent,
        "state": state, "can_send": true,
    })
}

/// A message to an agent that waits for a person.
fn message() -> Value {
    json!({
        "ticket": "5".repeat(32), "title": "Message Storefront", "button": "Review message",
        "geni": "Studio PC", "runs_on": "Studio PC",
        "facts": [{"label": "Session", "value": "Storefront"}, {"label": "Account", "value": "Work"}],
        "words": {
            "label": "Message", "value": "Run the export tests for Tokyo again.",
            "hint": "What should the agent do?", "limit": 2000,
        },
        "sessions": [session(11, "Storefront", "codex", "idle")],
        "confirm": "Send message", "cancel": "Keep it as it is",
    })
}

/// A command that does not fit into a review.
fn cleanup() -> Value {
    let folder = "/fixture/storefront";
    json!({
        "ticket": "6".repeat(32), "title": "Decide in the session", "button": "Review request",
        "geni": "Studio PC", "runs_on": "Studio PC",
        "facts": [{"label": "Folder", "value": folder}],
        "quote": "npm run clean && npm run build && npm run export -- --city Tokyo…",
        "caution": format!("It deletes files or folders for good. {}", Unseen::Long.words()),
        "sessions": [session(11, "Storefront", "codex", "waiting")],
        "open": true, "confirm": "Refuse",
        "again": {"wish": "decide", "target": target(11), "request": "2", "allow": false},
    })
}

fn answer_to(text: &str) -> (&'static str, Value) {
    let text = text.to_lowercase();
    if text.contains("cleanup") {
        let work = json!({"reviews": [cleanup()]});
        return (
            "The command is too long for a review. You can read it in the session or refuse it.",
            work,
        );
    }
    if text.contains("storefront") {
        let work = json!({
            "sources": [session(11, "Storefront", "codex", "idle")],
            "reviews": [message()],
            "replies": ["Show the changed files"],
        });
        return (
            "The export fix is ready. I can ask the agent to run the Tokyo tests once more.",
            work,
        );
    }
    let words = if text.contains("draft") {
        "Maya wants to know today.\n\n> Hi Maya, the release checks are still running. I’ll send you an update before your call."
    } else if text.contains("agenda") || text.contains("design review") {
        "Ask Sofia which headline she prefers, then agree on the welcome screen for the demo."
    } else {
        "Maya needs a release update before her 3 PM customer call."
    };
    (words, Value::Null)
}

impl State {
    fn revision(&self) -> String {
        format!("r{}", self.changes)
    }

    fn profile(&self) -> &str {
        self.profile.as_deref().unwrap_or("codex-work")
    }

    /// Another profile answers, with a conversation of its own.
    fn choose(&mut self, profile: &str) {
        let before = self.profile().to_owned();
        let turns = std::mem::take(&mut self.turns);
        self.others.insert(before, turns);
        self.turns = self.others.remove(profile).unwrap_or_default();
        self.profile = Some(profile.to_owned());
        self.changes += 1;
    }

    /// The accounts, with the models of one when someone asks for them.
    fn connections(&mut self, command: &Value) -> Option<Value> {
        let row = |id: &str, name: &str| {
            json!({
                "source": {"kind": "profile", "id": id}, "name": name, "service": null,
                "local": false, "state": "connected", "default": self.profile() == id,
            })
        };
        let rows = [row("codex-work", "Work"), row("codex-personal", "Personal")];
        let used = rows.iter().find(|row| row["default"] == true)?;
        let planning = json!({
            "job": "planning", "source": used["source"], "name": used["name"],
            "model": "GPT-5.4", "usable": true, "follows": false,
        });
        let mut view = json!({
            "at": self.revision(), "routes": [planning], "rows": rows,
        });
        if command["op"] == "models" {
            self.listed = Some(command["source"].clone());
        }
        // The host keeps the list with the accounts until another one is read.
        if let Some(source) = &self.listed {
            view["models"] = json!({
                "source": source, "loading": false,
                "rows": [{"id": "GPT-5.4", "label": "GPT-5.4"}],
            });
        }
        reply("geni_connections", view)
    }

    fn view(&self, topic: &Value, known: &Value) -> Value {
        let at = self.revision();
        let mut view = json!({"at": at});
        if known.as_str() != Some(&at) {
            view["turns"] = json!(self.turns.get(&key(topic)).cloned().unwrap_or_default());
        }
        view["earlier"] = json!(topic.is_null() && !self.older.is_empty());
        view
    }

    fn ask(&mut self, prompt: &Value) -> Option<Value> {
        let ticket = self.asked.len() as u64 + 1;
        let question = Question {
            text: prompt["text"].as_str()?.to_owned(),
            topic: prompt["thread"]["topic"].clone(),
            polls: 0,
        };
        self.asked.insert(ticket, question);
        reply("geni_ticket", json!(ticket))
    }

    /// An answer takes a moment. One about everything takes forever.
    fn collect(&mut self, now: i64, ticket: u64) -> Option<Value> {
        let question = self.asked.get_mut(&ticket)?;
        question.polls += 1;
        if question.polls < 12 || question.text.contains("everything") {
            return Some(json!({"result": "geni_pending"}));
        }
        let (text, topic) = (question.text.clone(), question.topic.clone());
        let (words, work) = answer_to(&text);
        self.changes += 1;
        let at = now as u64 * 1000 + self.changes;
        let id = format!("turn-{}", self.changes);
        self.turns.entry(key(&topic)).or_default().push(json!({
            "id": id, "at": at, "question": text, "answer": words, "model": "GPT-5.4",
        }));
        if !topic.is_null() {
            let row = self.row(&topic);
            row["at"] = json!(at);
            row["last"] = json!(text);
            row["turns"] = json!(row["turns"].as_u64().unwrap_or(0) + 1);
        }
        let mut answer = json!({"text": words, "screen": null});
        if !work.is_null() {
            answer["work"] = work;
        }
        let receipt = json!({"id": id, "at": at, "revision": self.revision()});
        reply("geni_saved", json!({"answer": answer, "receipt": receipt}))
    }

    fn row(&mut self, topic: &Value) -> &mut Value {
        let place = self
            .rows
            .iter()
            .position(|row| row["topic"]["id"] == topic["id"]);
        let row = match place {
            Some(place) => self.rows.remove(place),
            None => json!({"topic": topic, "at": 0, "turns": 0, "notes": []}),
        };
        self.rows.insert(0, row);
        &mut self.rows[0]
    }

    fn threads(&mut self, now: i64, command: &Value) -> Option<Value> {
        let topic = &command["topic"];
        match command["action"].as_str()? {
            "open" => {
                let view = self.view(topic, &command["known"]);
                return reply("geni_threads", json!({"kind": "turns", "view": view}));
            }
            "clear" => {
                self.changes += 1;
                self.turns.remove(&key(topic));
                let view = self.view(topic, &Value::Null);
                return reply("geni_threads", json!({"kind": "turns", "view": view}));
            }
            "pin" => {
                self.changes += 1;
                self.row(topic)["pinned"] = command["pinned"].clone();
            }
            "note" => {
                self.changes += 1;
                let note = json!({"at": now * 1000, "text": command["text"]});
                self.row(topic)["notes"].as_array_mut()?.push(note);
            }
            _ => {}
        }
        let at = self.revision();
        let mut list = json!({"kind": "list", "at": at});
        if command["known"].as_str() != Some(&at) {
            list["rows"] = json!(self.rows);
        }
        reply("geni_threads", list)
    }

    fn work(&mut self, now: i64, request: &Value) -> Option<Value> {
        let answer = match request["op"].as_str()? {
            "watch" => json!({
                "result": "progress",
                "progress": {"stage": "sessions", "text": "The export fix"},
            }),
            "overview" => json!({"result": "overview", "overview": self.overview(now)}),
            "read" => {
                let read = request["insights"].as_array()?;
                let names = read.iter().filter_map(Value::as_str);
                self.seen.extend(names.map(str::to_owned));
                json!({"result": "overview", "overview": self.overview(now)})
            }
            "apply" => json!({"result": "done", "text": "Sent to Storefront."}),
            "discard" => json!({"result": "done", "text": ""}),
            "prepare" => json!({"result": "review", "review": message()}),
            _ => return None,
        };
        reply("geni_work", answer)
    }

    fn overview(&self, now: i64) -> Value {
        let alert = |id: &str, kind: &str, title: &str, detail: &str, action: &str| {
            json!({
                "id": id, "kind": kind, "priority": 2, "title": title, "detail": detail,
                "action": action, "unread": !self.seen.iter().any(|seen| seen == id),
            })
        };
        let mut question = alert(
            "ask-12",
            "waiting",
            "Welcome screen",
            "First-time visitors or returning users?",
            "Answer",
        );
        question["sources"] = json!([session(12, "Welcome screen", "claude", "waiting")]);
        let mut capacity = alert(
            "low-1",
            "capacity",
            "Codex · Work",
            "12% of the weekly allowance is left.",
            "Usage",
        );
        capacity["show"] = json!({"action": "open", "place": "usage"});
        json!({
            "host": "Studio PC", "headline": "2 things need you", "caption": "Checked just now",
            "insights": [question, capacity],
            "runs": [{"title": "Release checks", "detail": "VEGA · Codex"}],
            "activity": [{
                "at": now * 1000 - 600_000, "label": "Message sent",
                "detail": "Storefront · Run the export tests",
            }],
        })
    }
}

/// Comes before the answers that all areas share.
pub fn answer(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    let now = work.now;
    let state = &mut work.geni;
    match name {
        "geni_manage" if state.unread => {
            let mut view = geni_manage::View::default();
            view.control.enabled = false;
            view.control.unread = Some("Togle could not read the saved settings of Geni, so Geni is off and nothing starts by itself. If Try again does not help, turn Geni on and choose the rest again. Togle keeps the old file.".into());
            reply("geni_manage", serde_json::to_value(view).ok()?)
        }
        // Only a walk that turns Geni off answers for the switch.
        "geni_manage" if state.off.is_some() => {
            if action["command"]["op"] == "enable" {
                state.off = Some(action["command"]["on"] != true);
            }
            let mut view = geni_manage::View::default();
            view.control.enabled = state.off != Some(true);
            reply("geni_manage", serde_json::to_value(view).ok()?)
        }
        "save_agent_program" => {
            let text = |key: &str| action[key].as_str().unwrap_or_default().to_owned();
            state.programs.push(json!({
                "id": "term-sample", "name": text("name"), "command": text("command"),
                "added": true, "installed": true,
            }));
            reply("agent_directory", json!({"programs": state.programs}))
        }
        "agent_directory" if !state.programs.is_empty() => {
            reply("agent_directory", json!({"programs": state.programs}))
        }
        "geni_connection" if state.fresh => reply(
            "geni_connection",
            json!({"available": true, "memory": true, "history": true, "model": null}),
        ),
        "geni_connection" => reply(
            "geni_connection",
            json!({
                "available": true, "memory": true, "history": true, "model": null,
                "chat_model": {"id": "GPT-5.4"}, "profile": state.profile(),
                "assistant": {"name": "Geni", "at": "1"},
                "context": format!("tour-{}", state.profile()),
            }),
        ),
        "geni_connections" => {
            let command = &action["command"];
            if command["op"] == "use" {
                state.choose(command["source"]["id"].as_str()?);
            }
            state.connections(command)
        }
        "scheduled_jobs" if state.fresh => reply(
            "scheduled_jobs",
            json!({
                "jobs": [], "calendar_disconnect": true, "schedule_removal": true,
                "agent_removal": true, "today": "2026-09-15", "timezone": "Europe/Berlin",
            }),
        ),
        "geni_history" => {
            let command = &action["command"];
            if command["action"] == "clear" {
                state.changes += 1;
                state.turns.remove("");
                state.older.clear();
            }
            let mut view = state.view(&Value::Null, &command["known"]);
            if command["action"] == "earlier" {
                (view["turns"], view["earlier"]) = (json!(state.older), json!(false));
            }
            reply("geni_history", view)
        }
        "geni_threads" => state.threads(now, &action["command"]),
        "ask_geni_workspace" => state.ask(&action["prompt"]),
        "geni_answer" => state.collect(now, action["ticket"].as_u64()?),
        "geni_cancel" => Some(json!({"result": "ok"})),
        "geni_work" => state.work(now, &action["request"]),
        "geni_goal" => {
            if action["command"]["op"] == "clear" {
                state.goal = None;
            }
            let linked = state.goal.iter().map(|_| target(11));
            let linked: Vec<_> = linked.collect();
            reply(
                "geni_goal",
                json!({"result": "view", "view": {
                    "at": format!("goal-{}", linked.len()), "title": state.goal,
                    "linked": linked, "missing": 0, "can_plan": true,
                    "sessions": [
                        session(11, "Storefront", "codex", "idle"),
                        session(12, "Welcome screen", "claude", "idle"),
                    ],
                }}),
            )
        }
        "geni_skills" => reply(
            "geni_skills",
            json!({"view": "catalog", "skills": [{
                "at": {"id": "s1", "version": 1}, "key": "release", "name": "Release summary",
                "needs_input": false, "summary": "Summarize the release",
            }]}),
        ),
        "geni_memory" => {
            let command = &action["command"];
            if command["op"] == "preference" {
                let id = format!("p{}", state.preferences.len() + 1);
                state.preferences.push(json!({
                    "id": id, "area": command["area"], "text": command["text"],
                }));
            }
            reply(
                "geni_memory",
                json!({
                    "at": format!("m{}", state.preferences.len()), "enabled": true,
                    "notes": state.preferences, "habits": [],
                }),
            )
        }
        _ => None,
    }
}

/// Nobody knows whether someone turned Geni off, so it stays off and says why.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_says_that_the_settings_of_geni_cannot_be_read() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    tour.host.work.lock().unwrap().geni.unread = true;
    tour.rest(1.);
    tour.window.geni.open = true;
    tour.see("Geni is off because Togle could not read its saved settings.");
    tour.picture("geni-unread");
    tour.press("Geni settings");
    tour.see("nothing starts by itself");
    tour.picture("geni-settings-unread");
    {
        let mut work = tour.host.work.lock().unwrap();
        work.geni.unread = false;
        work.geni.off = Some(false);
    }
    tour.press("Try again");
    tour.see("Also controls availability on linked phones.");
    assert_eq!(tour.count("nothing starts by itself"), 0);
}

/// CHT-04. A Geni that is turned off says so in place of the conversation and
/// comes back when someone turns it on.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_opens_a_geni_that_is_turned_off() {
    let Some(mut tour) = super::Tour::begin() else {
        return;
    };
    tour.host.work.lock().unwrap().geni.off = Some(true);
    tour.rest(1.);
    tour.window.geni.open = true;
    tour.see("Geni is turned off on this computer.");
    tour.picture("geni-off");
    tour.press("Geni settings");
    tour.see("Geni on this desktop");
    tour.press("Geni on this desktop");
    tour.press("Close dialog");
    tour.rest(4.);
    tour.window.geni.open = true;
    tour.rest(1.);
    tour.picture("geni-on-again");
    assert_eq!(tour.count("turned off on this computer"), 0);
}
