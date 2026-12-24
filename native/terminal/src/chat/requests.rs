//! What the agent asks through Togle: questions, and approvals of commands
//! and changes.
use super::{DESKTOP, Pressed};
use eframe::egui::{Key, Ui};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_native_terminal::ui::{
    answer::answer_field,
    page::Field,
    request::{Asker, Decision, Offered, RequestCard},
};
use togle_session::{Action, ChatRequest, Prompt, Provider, Question};

/// How long the buttons wait for the agent after someone pressed one. A
/// request that still stands there then can be answered again.
const WAITS: Duration = Duration::from_secs(4);
/// The longest answer that fits into one field.
const LONGEST: usize = 4_000;

/// The request that a person came for, in one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reveal {
    Nothing,
    Scroll(u64),
    /// Someone answered it in the meantime.
    Expired,
}

struct Selected {
    id: u64,
    reveal: bool,
}

/// What someone pressed on a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    Decide(Decision),
    /// One of the answers that the agent listed.
    Listed(usize),
    /// The answers that someone chose or wrote.
    Reply,
}

struct Sent {
    request: u64,
    press: Press,
    at: Instant,
}

#[derive(Default)]
pub(super) struct Requests {
    answers: BTreeMap<(u64, String), String>,
    selected: Option<Selected>,
    sent: Option<Sent>,
}

/// The requests of one agent, and where their answers go.
#[derive(Clone, Copy)]
pub(super) struct Asked<'a> {
    pub session: u64,
    pub agent: Provider,
    pub pending: &'a [ChatRequest],
    pub reveal: Reveal,
}

/// Blocking questions take over the reply box. An asynchronous question
/// owns a field on its card while the person can still steer the turn.
pub(super) fn question(pending: &[ChatRequest]) -> Option<(u64, &[Question])> {
    pending.iter().find_map(|request| match &request.prompt {
        Prompt::Questions { questions } if asynchronous(questions) => None,
        Prompt::Questions { questions } => Some((request.id, questions.as_slice())),
        Prompt::Command { .. } => None,
    })
}

fn asynchronous(questions: &[Question]) -> bool {
    matches!(questions, [one] if one.free && !one.secret && !one.plan
        && togle_session::codex_questions::is_async(&one.id))
}

impl Requests {
    pub fn review(&mut self, id: u64) {
        self.selected = Some(Selected { id, reveal: true });
    }

    /// Whether an answer is written and not sent.
    pub fn answering(&self) -> bool {
        self.answers.values().any(|answer| !answer.is_empty())
    }

    pub fn forget_empty(&mut self) {
        self.answers.retain(|_, answer| !answer.is_empty());
    }

    #[cfg(test)]
    pub fn write(&mut self, request: u64, question: &str, answer: &str) {
        self.answers
            .insert((request, question.into()), answer.into());
    }

    #[cfg(test)]
    pub fn written(&self, request: u64, question: &str) -> Option<&str> {
        self.answer(request, question)
    }

    fn answer(&self, request: u64, question: &str) -> Option<&str> {
        let answer = self.answers.get(&(request, question.to_owned()));
        answer
            .map(String::as_str)
            .filter(|words| !words.trim().is_empty())
    }

    /// Drops the answers to requests that are gone.
    pub fn keep(&mut self, pending: &[ChatRequest]) {
        let open = |id: u64| pending.iter().any(|request| request.id == id);
        self.answers.retain(|(id, _), _| open(*id));
        if self.sent.as_ref().is_some_and(|sent| !open(sent.request)) {
            self.sent = None;
        }
    }

    /// The agent did not get the answer. Its card takes another one.
    pub fn refused(&mut self) {
        self.sent = None;
    }

    pub fn reveal(&mut self, pending: &[ChatRequest]) -> Reveal {
        let Some(selected) = &mut self.selected else {
            return Reveal::Nothing;
        };
        let now = std::mem::take(&mut selected.reveal);
        let id = selected.id;
        if pending.iter().any(|request| request.id == id) {
            return if now {
                Reveal::Scroll(id)
            } else {
                Reveal::Nothing
            };
        }
        self.selected = None;
        if now {
            Reveal::Expired
        } else {
            Reveal::Nothing
        }
    }

    /// The answers to `request` when someone sends `words` from the reply box.
    /// They answer every question that has no answer on the card. If each has
    /// one, they follow the last, so nothing that someone wrote gets lost.
    pub fn answered_by(
        &mut self,
        pending: &[ChatRequest],
        request: u64,
        words: &str,
    ) -> Option<Vec<(String, String)>> {
        let (_, questions) = question(pending).filter(|(id, _)| *id == request)?;
        let words = words.trim();
        let mut rows: Vec<_> = questions
            .iter()
            .map(|question| {
                let written = self.answer(request, &question.id);
                (question.id.clone(), written.unwrap_or(words).to_owned())
            })
            .collect();
        let open = |question: &Question| self.answer(request, &question.id).is_none();
        if !questions.iter().any(open)
            && let Some((_, last)) = rows.last_mut()
        {
            *last = format!("{last}\n{words}");
        }
        self.press(request, Press::Reply);
        Some(rows)
    }

    fn press(&mut self, request: u64, press: Press) {
        let at = Instant::now();
        self.sent = Some(Sent { request, press, at });
    }

    fn pressed(&self, request: u64) -> Option<Press> {
        let sent = self.sent.as_ref()?;
        (sent.request == request && sent.at.elapsed() < WAITS).then_some(sent.press)
    }

    pub fn show(&mut self, ui: &mut Ui, asked: Asked<'_>, pressed: &mut Pressed) {
        for request in asked.pending {
            // A press on a listed answer belongs to this exact question.
            let item = match &request.prompt {
                Prompt::Questions { questions } => questions.first().map(|one| &one.id),
                Prompt::Command { .. } => None,
            };
            ui.push_id(("pending-request", request.id, item), |ui| {
                match &request.prompt {
                    Prompt::Questions { questions } => {
                        self.questions(ui, asked, request.id, questions, pressed);
                    }
                    Prompt::Command { .. } => self.approval(ui, asked, request, pressed),
                }
            });
        }
    }

    fn questions(
        &mut self,
        ui: &mut Ui,
        asked: Asked<'_>,
        request: u64,
        questions: &[Question],
        pressed: &mut Pressed,
    ) {
        let session = asked.session;
        let sent = self.pressed(request);
        let card = RequestCard {
            asker: Asker::Here,
            name: "The agent asks you",
            title: "Asks",
            reveal: asked.reveal == Reveal::Scroll(request),
            ..RequestCard::default()
        };
        // Only a blocking question takes over the ordinary reply box.
        if let [only] = questions
            && !only.secret
        {
            let listed = match sent {
                Some(Press::Listed(index)) => Some(index),
                _ => None,
            };
            let mut typed = None;
            let index = card.show(ui, |ui| {
                card.question(ui, &only.text, only.plan);
                let chosen = card.answers(ui, &only.options, listed, sent.is_none());
                if asynchronous(questions) {
                    let draft = self.answers.entry((request, only.id.clone())).or_default();
                    if answer_field(ui, DESKTOP, draft, sent.is_none()) {
                        typed = Some(draft.trim().to_owned());
                    }
                }
                chosen
            });
            if let Some(index) = index {
                self.press(request, Press::Listed(index));
                pressed.act(Action::CodexAnswer {
                    session,
                    request,
                    answers: vec![(only.id.clone(), only.options[index].clone())],
                });
            } else if let Some(text) = typed {
                self.press(request, Press::Reply);
                pressed.act(Action::CodexAnswer {
                    session,
                    request,
                    answers: vec![(only.id.clone(), text)],
                });
            }
            return;
        }
        let sends = card.show(ui, |ui| {
            let mut entered = false;
            for question in questions {
                let answer = self
                    .answers
                    .entry((request, question.id.clone()))
                    .or_default();
                ui.push_id(&question.id, |ui| {
                    entered |= one_of_several(ui, &card, question, answer, sent.is_none());
                });
            }
            let ready = questions
                .iter()
                .all(|question| self.answer(request, &question.id).is_some());
            card.send(ui, sent.is_some(), ready) || entered && ready && sent.is_none()
        });
        if sends {
            let answers = questions.iter().map(|question| {
                let answer = self.answer(request, &question.id).unwrap_or_default();
                (question.id.clone(), answer.to_owned())
            });
            pressed.act(Action::CodexAnswer {
                session,
                request,
                answers: answers.collect(),
            });
            self.press(request, Press::Reply);
        }
    }

    fn approval(
        &mut self,
        ui: &mut Ui,
        asked: Asked<'_>,
        request: &ChatRequest,
        pressed: &mut Pressed,
    ) {
        let Prompt::Command {
            command,
            folder,
            approve,
            deny,
            details,
        } = &request.prompt
        else {
            return;
        };
        // Claude Code tells Togle what it wants. The others ask on their
        // screen, where the same words stand.
        let screen = asked.agent != Provider::Claude;
        let edit = !details.files.is_empty();
        let card = RequestCard {
            asker: if screen { Asker::Screen } else { Asker::Here },
            name: if edit {
                "The agent wants to change files"
            } else {
                "The agent wants to run a command"
            },
            title: match (edit, screen) {
                (true, _) => "Wants to change",
                (false, true) => "Approval needed",
                (false, false) => "Wants to run",
            },
            folder,
            reason: details.reason.as_deref().unwrap_or_default(),
            danger: details.danger.as_deref(),
            reveal: asked.reveal == Reveal::Scroll(request.id),
            ..RequestCard::default()
        };
        let sent = match self.pressed(request.id) {
            Some(Press::Decide(decision)) => Some(decision),
            _ => None,
        };
        let offered = Offered {
            approve: *approve,
            deny: *deny,
            always: details.always.as_deref(),
        };
        let decision = card.show(ui, |ui| {
            if edit {
                card.files(ui, &details.files);
            } else {
                card.command(ui, command);
            }
            card.decide(ui, offered, sent, true)
        });
        if let Some(decision) = decision {
            self.press(request.id, Press::Decide(decision));
            pressed.act(Action::CodexDecide {
                session: asked.session,
                request: request.id,
                allow: decision != Decision::Deny,
                always: decision == Decision::Always,
            });
        }
    }
}

/// One question of a card that goes out as a whole. Returns whether someone
/// pressed Enter in its field.
fn one_of_several(
    ui: &mut Ui,
    card: &RequestCard<'_>,
    question: &Question,
    answer: &mut String,
    enabled: bool,
) -> bool {
    card.question(ui, &question.text, question.plan);
    if let Some(index) = card.options(ui, &question.options, answer, enabled) {
        answer.clone_from(&question.options[index]);
    }
    if !question.free {
        return false;
    }
    let hint = if question.options.is_empty() {
        "Your answer"
    } else {
        "Choose above or type an answer"
    };
    let mut field = Field::line(&question.text, hint, LONGEST).bare();
    if question.secret {
        field = field.secret();
    }
    let field = ui.add_enabled_ui(enabled, |ui| field.show(ui, DESKTOP, answer));
    field.inner.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter))
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{self, accesskit};
    use togle_session::RequestDetails;

    /// The cards of one session in a window.
    struct Desk {
        ctx: egui::Context,
        requests: Requests,
        agent: Provider,
        pending: Vec<ChatRequest>,
    }

    struct Seen {
        nodes: Vec<(accesskit::NodeId, accesskit::Node)>,
        act: Option<Action>,
    }

    impl Seen {
        fn find(&self, name: &str) -> Option<&(accesskit::NodeId, accesskit::Node)> {
            let mut nodes = self.nodes.iter();
            nodes.find(|(_, node)| node.label().or(node.value()) == Some(name))
        }

        fn has(&self, name: &str) -> bool {
            self.find(name).is_some()
        }

        fn takes(&self, name: &str) -> bool {
            let found = self.find(name).unwrap_or_else(|| panic!("no {name}"));
            !found.1.is_disabled()
        }
    }

    impl Desk {
        fn new(agent: Provider, prompt: Prompt) -> Self {
            let ctx = egui::Context::default();
            togle_native_terminal::theme::apply_desktop(&ctx);
            ctx.enable_accesskit();
            let mut desk = Self {
                ctx,
                requests: Requests::default(),
                agent,
                pending: vec![ChatRequest { id: 7, prompt }],
            };
            desk.look();
            desk
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> Seen {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut pressed = Pressed::default();
            let asked = Asked {
                session: 3,
                agent: self.agent,
                pending: &self.pending,
                reveal: Reveal::Nothing,
            };
            let requests = &mut self.requests;
            let output = self.ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .show(ctx, |ui| requests.show(ui, asked, &mut pressed));
            });
            let act = pressed.request.map(|request| match request {
                super::super::Request::Act(action) => *action,
                _ => panic!("a card only acts"),
            });
            let update = output.platform_output.accesskit_update.unwrap();
            Seen {
                nodes: update.nodes,
                act,
            }
        }

        fn look(&mut self) -> Seen {
            self.frame(Vec::new())
        }

        fn press(&mut self, name: &str) -> Option<Action> {
            let seen = self.look();
            let (target, _) = seen.find(name).unwrap_or_else(|| panic!("no {name}"));
            let request = accesskit::ActionRequest {
                target: *target,
                action: accesskit::Action::Click,
                data: None,
            };
            self.frame(vec![egui::Event::AccessKitActionRequest(request)])
                .act
        }
    }

    fn command(details: RequestDetails) -> Prompt {
        Prompt::Command {
            command: "cargo test --workspace".into(),
            folder: "/projects/export".into(),
            approve: true,
            deny: true,
            details,
        }
    }

    fn question(id: &str, options: &[&str], secret: bool) -> Question {
        Question {
            id: id.into(),
            text: format!("Question {id}"),
            options: options.iter().map(|&option| option.into()).collect(),
            free: true,
            secret,
            plan: false,
        }
    }

    #[test]
    fn asynchronous_codex_questions_allow_steering_and_only_send_from_their_own_card() {
        let item = r#"["request_user_input_async","call_name",0]"#;
        let prompt = Prompt::Questions {
            questions: vec![question(item, &["Use the default"], false)],
        };
        let mut desk = Desk::new(Provider::Codex, prompt);
        assert!(super::question(&desk.pending).is_none());
        assert!(
            desk.requests
                .answered_by(&desk.pending, 7, "Steer")
                .is_none()
        );
        assert!(!desk.look().takes("Send answer"));
        desk.requests.write(7, item, "Use staging");
        assert!(desk.look().act.is_none());
        let sent = desk.press("Send answer");
        let Some(Action::CodexAnswer {
            session,
            request,
            answers,
        }) = sent
        else {
            panic!("expected a request-scoped answer");
        };
        assert_eq!((session, request), (3, 7));
        assert_eq!(answers, [(item.to_owned(), "Use staging".to_owned())]);
        assert!(!desk.look().takes("Send answer"));
    }

    #[test]
    fn each_button_of_an_approval_tells_the_host_what_was_decided() {
        let always = "Always allow cargo test:* in this project";
        for agent in [Provider::Claude, Provider::Codex, Provider::Hermes] {
            for (label, waits, allows, forever) in [
                ("Approve once", "Approving…", true, false),
                ("Deny", "Denying…", false, false),
                (always, "Allowing…", true, true),
            ] {
                let mut desk = Desk::new(
                    agent,
                    command(RequestDetails {
                        always: Some(always.into()),
                        ..Default::default()
                    }),
                );
                let screen = agent != Provider::Claude;
                let seen = desk.look();
                assert_eq!(seen.has("Approval needed"), screen);
                assert_eq!(seen.has("Wants to run"), !screen);
                assert_eq!(seen.has("/projects/export"), screen);
                let Some(Action::CodexDecide {
                    session: 3,
                    request: 7,
                    allow,
                    always: keeps,
                }) = desk.press(label)
                else {
                    panic!("{label} did nothing");
                };
                assert_eq!((allow, keeps), (allows, forever), "{label}");
                // One answer is on its way. A second one would hit the next
                // prompt of the agent.
                assert!(!desk.look().takes(waits));
                assert!(desk.press(waits).is_none());
                // The agent did not take it.
                let sent = desk.requests.sent.as_mut().unwrap();
                sent.at = sent.at.checked_sub(WAITS).unwrap();
                assert!(desk.look().takes(label));
                desk.press(label);
                desk.requests.refused();
                assert!(desk.look().takes(label));
            }
        }
    }

    #[test]
    fn a_change_names_its_files_and_a_dangerous_command_is_never_for_always() {
        let mut desk = Desk::new(
            Provider::Claude,
            command(RequestDetails {
                files: vec!["src/names.rs".into(), "src/export.rs".into()],
                ..Default::default()
            }),
        );
        let seen = desk.look();
        assert!(seen.has("Wants to change") && seen.has("src/export.rs"));
        assert!(!seen.has("cargo test --workspace"));
        let mut desk = Desk::new(
            Provider::Codex,
            command(RequestDetails {
                danger: Some("It deletes files".into()),
                always: Some("Always".into()),
                reason: Some("The old build is in the way".into()),
                ..Default::default()
            }),
        );
        let seen = desk.look();
        assert!(seen.has("Dangerous") && seen.has("The old build is in the way"));
        assert!(!seen.has("Always"));
    }

    #[test]
    fn a_listed_answer_goes_out_at_once() {
        let only = question("0", &["Keep it", "Rename it"], false);
        let prompt = Prompt::Questions {
            questions: vec![only],
        };
        let mut desk = Desk::new(Provider::Claude, prompt);
        assert!(!desk.look().has("Reply"));
        let Some(Action::CodexAnswer {
            session: 3,
            request: 7,
            answers,
        }) = desk.press("Rename it")
        else {
            panic!("nothing went out");
        };
        assert_eq!(answers, [("0".to_owned(), "Rename it".to_owned())]);
        let seen = desk.look();
        assert!(!seen.takes("Keep it") && !seen.takes("Rename it"));
        // The next question of the agent takes an answer at once.
        desk.pending[0].id = 8;
        desk.requests.keep(&desk.pending);
        assert!(desk.look().takes("Keep it"));
    }

    #[test]
    fn several_questions_go_out_together_when_each_has_an_answer() {
        let prompt = Prompt::Questions {
            questions: vec![
                question("0", &["Keep it", "Rename it"], false),
                question("1", &[], false),
            ],
        };
        let mut desk = Desk::new(Provider::Claude, prompt);
        assert!(!desk.look().takes("Reply"));
        assert!(desk.press("Rename it").is_none());
        assert_eq!(desk.requests.written(7, "0"), Some("Rename it"));
        assert!(!desk.look().takes("Reply"));
        desk.requests.write(7, "1", "In May");
        let Some(Action::CodexAnswer { answers, .. }) = desk.press("Reply") else {
            panic!("nothing went out");
        };
        let given = |id: &str, words: &str| (id.to_owned(), words.to_owned());
        assert_eq!(answers, [given("0", "Rename it"), given("1", "In May")]);
        assert!(!desk.look().takes("Sending…"));
    }

    #[test]
    fn a_secret_has_a_field_that_hides_it() {
        let prompt = Prompt::Questions {
            questions: vec![question("0", &[], true)],
        };
        let mut desk = Desk::new(Provider::Claude, prompt);
        desk.requests.write(7, "0", "fixture-word");
        let seen = desk.look();
        assert!(seen.has("Reply") && !seen.has("fixture-word"));
    }

    #[test]
    fn words_from_the_reply_box_answer_what_is_still_open() {
        let mut requests = Requests::default();
        let questions = vec![
            question("0", &["Keep it"], false),
            question("1", &[], false),
        ];
        let pending = [
            ChatRequest {
                id: 6,
                prompt: command(RequestDetails::default()),
            },
            ChatRequest {
                id: 7,
                prompt: Prompt::Questions { questions },
            },
        ];
        assert_eq!(super::question(&pending).unwrap().0, 7);
        assert!(super::question(&pending[..1]).is_none());
        let rows = |answers: Option<Vec<(String, String)>>| {
            let answers = answers.expect("answers").into_iter();
            answers.map(|(_, words)| words).collect::<Vec<_>>()
        };
        assert_eq!(
            rows(requests.answered_by(&pending, 7, " As you like ")),
            ["As you like", "As you like"]
        );
        requests.write(7, "0", "Keep it");
        assert_eq!(
            rows(requests.answered_by(&pending, 7, "In May")),
            ["Keep it", "In May"]
        );
        requests.write(7, "1", "In June");
        assert_eq!(
            rows(requests.answered_by(&pending, 7, "or in July")),
            ["Keep it", "In June\nor in July"]
        );
        // The agent went on in the meantime. The words stay in the box.
        assert!(requests.answered_by(&pending[..1], 7, "In May").is_none());
    }
}
