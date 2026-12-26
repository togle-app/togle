//! What the model reads before its first word, and what comes back with its
//! answer. Every fact is short, has no secrets and names its computer.
use super::{
    Host, Need, Question, Row, Step, agents, inbox, log::last_words, meetings, registry, schedules,
    sessions, tasks, told, topics,
};
use crate::{
    credentials::{contains_secret, redacted},
    geni::work::{NO_ANSWER, Opening, prompt},
};
use anyhow::{Result, bail};
use regex::{Captures, Regex};
use serde_json::{Map, Value, json};
use std::{sync::LazyLock, time::Duration};
use togle_session::{
    geni_work::{Detail, Outcome, SOURCE_LIMIT, Show},
    goals::{GoalState, GoalTarget},
};

/// A report of another computer that is not older says what happens now.
const RECENT: Duration = Duration::from_secs(10);
/// Characters of the first facts.
const FACTS: usize = 28_000;
/// Sessions whose last messages belong to the first facts.
const EVIDENCE: usize = 8;
/// Sessions, characters of each excerpt. The next pair is for busy people.
const SIZES: [(usize, usize); 4] = [(26, 500), (18, 320), (12, 200), (6, 100)];

impl Host {
    /// The sessions of every computer that the viewer may see.
    pub(super) fn gather(&mut self, question: &mut Question) -> Result<Step<()>> {
        #[cfg(feature = "reach-setup")]
        {
            let settled = self.look_again(question, RECENT);
            // Both answers travel at the same time.
            let staffed = !topics::staffing(&question.words) || self.find_crew(question);
            if !(settled && staffed) {
                return Ok(Step::Wait);
            }
            let phone = question.viewer.phone();
            question.missing = self.geni_work.fleet.missing(phone);
        }
        #[cfg(not(feature = "reach-setup"))]
        if topics::staffing(&question.words) {
            let _ = RECENT;
            self.find_crew(question);
        }
        question.rows = self.work_rows(&question.viewer, question.rights)?;
        let audience = question
            .viewer
            .audience(question.rights.allow(Need::Terminal));
        if let Some((title, members)) = self.geni.goal_brief(&audience) {
            question.goal = Some(title);
            question.members = members;
        }
        if question.topic.evidence() {
            let mut chosen = topics::scope(&question.words, &question.rows);
            // The goal comes first when someone asks about everything.
            if chosen.len() == question.rows.len() {
                chosen.sort_by_key(|index| {
                    let target = question.rows[*index].target();
                    !question.members.iter().any(|member| member.same(target))
                });
            }
            chosen.truncate(EVIDENCE);
            question.chosen = chosen;
        }
        Ok(Step::Done(()))
    }

    /// The last messages of the sessions that the question is about.
    pub(super) fn excerpts(&mut self, question: &mut Question) -> Result<Step<()>> {
        let mut open = false;
        for index in question.chosen.clone() {
            let target = question.rows[index].target().clone();
            if question.detail(&target).is_some()
                || question.unread.iter().any(|unread| unread.same(&target))
            {
                continue;
            }
            match self.read_session(question, &target, None) {
                Ok(Step::Done(detail)) => question.keep(detail),
                Ok(Step::Settle(id)) => return Ok(Step::Settle(id)),
                Ok(Step::Wait) => open = true,
                // The rest of the evidence still helps.
                Err(_) => question.unread.push(target),
            }
        }
        Ok(if open && !question.late {
            Step::Wait
        } else {
            Step::Done(())
        })
    }

    pub(super) fn opening(&mut self, question: &mut Question) -> Result<Opening> {
        Ok(Opening {
            guidance: guidance(question),
            facts: self.facts(question)?,
            tools: registry::tools(question),
            change: question.topic.change,
        })
    }

    fn facts(&mut self, question: &mut Question) -> Result<String> {
        let common = self.common(question)?;
        let baseline: Vec<_> = question
            .chosen
            .iter()
            .map(|index| {
                let target = question.rows[*index].target();
                self.book().ok().and_then(|book| book.seen(target).cloned())
            })
            .collect();
        let mut text = String::new();
        for (most, excerpt) in SIZES {
            let mut facts = common.clone();
            // Named sessions are always in the list, wherever they stand.
            let mut listed: Vec<_> = (0..question.rows.len().min(most)).collect();
            for index in &question.chosen {
                if !listed.contains(index) {
                    listed.push(*index);
                }
            }
            let lines: Vec<_> = listed.iter().map(|index| question.index(*index)).collect();
            facts.insert("sessions".into(), json!(lines));
            let evidence: Vec<_> = question
                .chosen
                .iter()
                .zip(&baseline)
                .map(|(index, seen)| {
                    let row = &question.rows[*index];
                    let detail = question.detail(row.target());
                    let mut entry = json!({"session": format!("S{}", index + 1),
                        "latest": latest(row, detail, excerpt)});
                    if let Some(request) = asked(detail, excerpt) {
                        entry["lastInstruction"] = json!(request);
                    }
                    if let Some(open) = row.marks.open.first() {
                        entry["waitsWith"] = json!(redacted(&open.text, excerpt));
                    }
                    if let Some(seen) = seen {
                        entry["previous"] = json!({"when": sessions::ago(seen.at),
                            "status": seen.state.label(), "said": redacted(&seen.text, excerpt)});
                    }
                    entry
                })
                .collect();
            if !evidence.is_empty() {
                facts.insert("evidence".into(), json!(evidence));
            }
            text = Value::Object(facts).to_string();
            if text.chars().count() <= FACTS {
                break;
            }
        }
        Ok(text)
    }

    /// Everything except the sessions. Only what this viewer may see.
    fn common(&mut self, question: &mut Question) -> Result<Map<String, Value>> {
        let now = crate::workspace::now();
        let zone = self.workspace.scheduled_jobs(now).timezone;
        let here = crate::computer::label();
        let mut hosts = vec![here.as_str()];
        for row in &question.rows {
            if !hosts.contains(&row.host.as_str()) {
                hosts.push(&row.host);
            }
        }
        let project = question.folder.file_name().and_then(|name| name.to_str());
        let mut facts = Map::new();
        let mut put = |name: &str, value: Value| {
            let empty = value.is_null()
                || value.as_array().is_some_and(Vec::is_empty)
                || value.as_object().is_some_and(Map::is_empty);
            if !empty {
                facts.insert(name.into(), value);
            }
        };
        put(
            "assistant",
            json!({"name": question.name, "runsOn": here.as_str()}),
        );
        put("now", json!(schedules::clock(now, &zone)));
        put("weekday", json!(schedules::weekday(now, &zone)));
        put("timeZone", json!(zone));
        let phone = question.viewer.phone().is_some();
        put("askedFrom", json!(if phone { "phone" } else { "desktop" }));
        put("project", json!(project.map(|name| redacted(name, 80))));
        put("sessionCount", json!(question.rows.len()));
        put("computers", json!(hosts));
        put("notAnswering", json!(question.missing));
        #[cfg(feature = "reach-setup")]
        {
            let refused = self.geni_work.fleet.refused(question.viewer.phone());
            put("notSharingAgents", json!(refused));
        }
        put("goal", json!(question.goal));
        if question.staffed {
            put("workers", json!(agents::roster(question)));
            put("reservePercent", json!(self.control.reserve()));
        }
        if question.rights.allow(Need::Tasks) {
            let open: Vec<_> = tasks::sorted(self.tasks_for(question))
                .into_iter()
                .filter(|task| !task.done)
                .take(12)
                .map(|task| tasks::line(question, &task))
                .collect();
            put("openToDos", json!(open));
            let jobs: Vec<_> = self
                .jobs_for(question)
                .iter()
                .take(8)
                .map(schedules::line)
                .collect();
            put("scheduledJobs", json!(jobs));
        }
        if question.rights.allow(Need::Inbox) {
            let found = self.inbox_items(question);
            inbox::remember(question, &found);
            let urgent = found.iter().enumerate();
            let now = crate::workspace::now();
            let urgent = urgent.filter(|(_, row)| row.item.is_open(now) && row.item.urgent);
            let list: Vec<_> = urgent
                .take(5)
                .map(|(index, row)| inbox::line(index, row))
                .collect();
            put("urgentInbox", json!(list));
        }
        if question.rights.allow(Need::Calendar) {
            self.find_events(question);
            let next = question.events.iter().enumerate();
            let next = next.filter(|(_, event)| event.start.is_some_and(|start| start > now));
            let list: Vec<_> = next
                .take(3)
                .map(|(index, event)| meetings::line(self, index, event))
                .collect();
            put("nextMeetings", json!(list));
        }
        let alerts: Vec<_> = self
            .insights(question)?
            .into_iter()
            .take(5)
            .map(|insight| json!({"title": insight.title, "detail": insight.detail}))
            .collect();
        put("alerts", json!(alerts));
        Ok(facts)
    }

    /// The words to show, the sessions behind them and the reviews that wait.
    pub(super) fn finish_question(
        &mut self,
        question: &mut Question,
        text: &str,
    ) -> Result<(String, Outcome)> {
        let mut text = without_ids(text, question);
        if contains_secret(&text) {
            return Err(told(
                "The answer contained a credential, so Togle did not show it. Ask again without it.",
            ));
        }
        let mut reviews = Vec::new();
        for draft in std::mem::take(&mut question.drafts) {
            reviews.push(self.hold(question, draft)?);
        }
        let show = match question.show.take() {
            // Only the host knows the number of the review.
            Some(Show::Review { .. }) => match reviews.as_slice() {
                [review] => Some(Show::Review {
                    ticket: review.ticket.clone(),
                }),
                _ => None,
            },
            show => show,
        };
        if text.trim().is_empty() {
            text = match (&show, reviews.is_empty()) {
                _ if !question.replies.is_empty() => {
                    "Several sessions match. Which one do you want to open?".into()
                }
                (_, false) => "Review the suggested action.".into(),
                (Some(Show::Open { place, .. }), _) => format!("Here’s {}.", place.label()),
                (Some(Show::Back), _) => "Back to the previous view.".into(),
                (Some(_), _) => "Here’s the next step in Togle.".into(),
                (None, _) => bail!(NO_ANSWER),
            };
        }
        let sources = self.sources(question, &text);
        let outcome = Outcome {
            sources,
            reviews,
            replies: std::mem::take(&mut question.replies),
            show,
            missing: question.missing.clone(),
        };
        Ok((text, outcome))
    }

    /// The sessions that the answer rests on, the ones that it names first.
    /// The next comparison starts from what they say now.
    fn sources(
        &mut self,
        question: &Question,
        text: &str,
    ) -> Vec<togle_session::goals::GoalSession> {
        let read = |target: &GoalTarget| question.detail(target).is_some();
        let mut rows: Vec<&Row> = question
            .sources
            .iter()
            .filter_map(|target| question.position(target))
            .chain(question.chosen.iter().copied())
            .map(|index| &question.rows[index])
            .collect();
        let mut seen = std::collections::BTreeSet::new();
        rows.retain(|row| seen.insert(row.target().key()));
        let text = text.to_lowercase();
        rows.sort_by_key(|row| {
            let named = text.contains(&row.session.title.to_lowercase());
            (!named, !read(row.target()))
        });
        rows.truncate(SOURCE_LIMIT);
        let seen: Vec<_> = rows
            .iter()
            .map(|row| {
                let words = question.detail(row.target()).and_then(last_words);
                ((*row).clone(), words)
            })
            .collect();
        let sources = rows.into_iter().map(|row| row.session.clone()).collect();
        self.remember_rows(&seen);
        sources
    }
}

/// What the agent said last, or why there is nothing to read.
fn latest(row: &Row, detail: Option<&Detail>, most: usize) -> String {
    let Some(detail) = detail else {
        return "The latest reply is unavailable.".into();
    };
    if row.session.state == GoalState::Terminal && detail.messages.is_empty() {
        return "Terminal session · status only.".into();
    }
    match detail.messages.last() {
        None => "No shared reply yet.".into(),
        Some(line) if line.user => "No update since the last instruction.".into(),
        Some(line) => redacted(&line.text, most),
    }
}

fn asked(detail: Option<&Detail>, most: usize) -> Option<String> {
    let lines = &detail?.messages;
    let line = lines.iter().rev().find(|line| line.user)?;
    Some(redacted(&line.text, most / 2))
}

/// A model names sessions by their titles. When it adds an ID in brackets,
/// the ID goes. "S3" alone can be the storage service, so it stays.
fn without_ids(text: &str, question: &Question) -> String {
    static LIST: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"[ \t]*[\[(][SWTJMIQPHL]\d{1,3}(?:\s*,\s*[SWTJMIQPHL]\d{1,3})*[\])]")
            .expect("a valid pattern")
    });
    static NAMED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\b(?:[Ss]ession|[Aa]gent)\s+(S\d{1,3})\b").expect("a valid pattern")
    });
    let text = LIST.replace_all(text, "");
    let text = NAMED.replace_all(&text, |found: &Captures<'_>| {
        match question.row(&found[1]) {
            Ok(row) => format!("“{}”", row.session.title),
            Err(_) => found[0].to_owned(),
        }
    });
    text.trim().to_owned()
}

const INTERFACE: &str = "Togle is your interface. Use togle_ui freely to guide setup in the current app. Inspect the available destinations, show the relevant control, and give one clear next step. You can prefill a new form, or use review to display a single proposed change. Navigation takes effect with your answer. Never invent a screen or imply that opening a form submits it.";
const TASKS: &str = "Use the existing To-do list for priorities. When relevant, read todo_list to find blocked work, verify results and suggest the next unassigned item. Do not duplicate queued or linked work. A reply or idle session is not proof of completion. Use togle_ui with checks for reviewing tasks and hourly or daily checks. Only selected items can be delegated.";
const GOAL: &str = "The saved goal is context for prioritizing work. Only goalMember sessions are assigned to it. The current request takes precedence. A goal never grants permission.";
const ANALYSIS: &str = "Compare current evidence with the last saved update when available. Never assume what the user has seen. If there is no baseline, make that clear. Identify the highest-impact blocker or next action, cite the specific agent and device, and explain what can wait. Do not message workers for updates.";
const FOLLOW_UP: &str = "Answer both parts. For the requested change, prepare a review using the tools or state exactly what information is missing.";
const DEFAULT: &str = "Use tools for current evidence when needed. Never infer access from a name. A user asking for a change should get one specific review, not instructions to repeat the same work.";
const TOOLS: &str = "Session evidence may be partial. Use sessions_list with query to find other sessions. If a tool is missing, use geni_find with specific English keywords to discover more actions. Use the provided review tools for proposed actions. Use IDs exactly from the evidence. A reply to a request needs its request ID.";
const COMPUTERS: &str = "The facts name the computer that runs each agent. Name it when you describe an agent or propose a change. Sessions marked as saved, stopped or open elsewhere can be read, but they take no messages. Offer to open them. For scheduled work prefer a worker with vps true.";

fn guidance(question: &Question) -> String {
    let mut lines = vec![format!(
        "Geni has these bundled skills. Use geni_skill for the relevant instructions when guiding setup. Continue in chat. Use existing Togle controls for accounts and To-do for scheduled jobs. Do not claim a setup or run succeeded without a confirmed result.\n{}",
        prompt::skill_index()
    )];
    lines.push(INTERFACE.into());
    if question.rights.allow(Need::Tasks) {
        lines.push(TASKS.into());
    }
    if question.goal.is_some() {
        lines.push(GOAL.into());
    }
    let topic = question.topic;
    lines.push(if topic.analysis { ANALYSIS } else { DEFAULT }.into());
    if topic.follow_up {
        lines.push(FOLLOW_UP.into());
    }
    lines.push(TOOLS.into());
    lines.push(COMPUTERS.into());
    if question.viewer.phone().is_some() {
        lines.push(
            "The user asks from a phone. Setup of the computer happens on the computer.".into(),
        );
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::super::{
        question::{Rights, Viewer},
        tests::row,
    };
    use super::*;
    use std::path::Path;
    use togle_session::geni_work::Line;

    fn question() -> Question {
        let mut question = Question::new(Viewer::Window(1), "context", Path::new("."), "Updates");
        question.rights = Rights::ALL;
        question.rows = vec![
            row(1, "Menu export", "DESK", GoalState::Idle),
            row(2, "Fix login", "VEGA", GoalState::Working),
        ];
        question
    }

    #[test]
    fn an_answer_shows_titles_instead_of_ids() {
        let question = question();
        for (said, shown) in [
            ("Menu export is ready [S1].", "Menu export is ready."),
            ("Two agents work (S1, S2).", "Two agents work."),
            ("Open session S2 first.", "Open “Fix login” first."),
            ("Upload the build to S3.", "Upload the build to S3."),
            ("Session S9 is unknown.", "Session S9 is unknown."),
        ] {
            assert_eq!(without_ids(said, &question), shown);
        }
    }

    #[test]
    fn a_session_without_a_reply_says_why() {
        let question = question();
        let row = &question.rows[0];
        let mut detail = Detail {
            session: row.session.clone(),
            host: "DESK".into(),
            updated_at: 1,
            marks: row.marks.clone(),
            messages: Vec::new(),
            earlier: None,
            queue: Vec::new(),
            context: None,
        };
        assert_eq!(latest(row, None, 200), "The latest reply is unavailable.");
        assert_eq!(latest(row, Some(&detail), 200), "No shared reply yet.");
        let line = |user, text: &str| Line {
            user,
            text: text.into(),
            sender: None,
        };
        detail.messages.push(line(true, "Add a test"));
        let words = latest(row, Some(&detail), 200);
        assert_eq!(words, "No update since the last instruction.");
        assert_eq!(asked(Some(&detail), 200).unwrap(), "Add a test");
        detail.messages.push(line(false, "The test passes."));
        assert_eq!(latest(row, Some(&detail), 200), "The test passes.");
    }

    #[test]
    fn guidance_follows_the_question_and_the_rights() {
        let mut question = question();
        question.goal = Some("Ship the menu".into());
        let text = guidance(&question);
        assert!(text.contains(GOAL) && text.contains(TASKS) && text.contains("/email-agent"));
        question.rights = Rights::of([(Need::Chat, true)]);
        assert!(!guidance(&question).contains(TASKS));
    }
}
