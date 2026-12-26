use super::*;
use togle_native_terminal::pages::today::heard::Wants;
use togle_session::{Question, RequestDetails, whole::Unseen};

fn here() -> Place {
    Place::Local(4)
}

fn there() -> Place {
    Place::paired("server", 9)
}

fn question(text: &str, options: &[&str]) -> Question {
    Question {
        id: "pick".into(),
        text: text.into(),
        options: options.iter().map(|&option| option.into()).collect(),
        free: true,
        secret: false,
        plan: false,
    }
}

fn questions(questions: Vec<Question>) -> (Heard, Option<Way>) {
    let prompt = Prompt::Questions { questions };
    local_request(&ChatRequest { id: 7, prompt })
}

fn sends(place: &Place, (heard, way): &(Heard, Option<Way>), said: Said) -> Option<Action> {
    action(place, heard.ask.as_ref()?, way.as_ref()?, said)
}

#[test]
fn a_question_with_choices_is_answered_right_here() {
    let asked = questions(vec![question(
        "**Which** screen goes in?",
        &["New", "Current"],
    )]);
    assert_eq!(asked.0.text, "Which screen goes in?");
    let ask = asked.0.ask.as_ref().unwrap();
    assert_eq!(
        ask.wants,
        Wants::Choice(vec!["New".into(), "Current".into()])
    );
    let Some(Action::CodexAnswer {
        session: 4,
        request: 7,
        answers,
    }) = sends(&here(), &asked, Said::Choice(1))
    else {
        panic!("the second choice was not sent");
    };
    assert_eq!(answers, [("pick".to_owned(), "Current".to_owned())]);
    assert!(sends(&here(), &asked, Said::Choice(2)).is_none());
    assert!(sends(&here(), &asked, Said::Approve).is_none());
    // The way of one computer never takes the answer of another one.
    assert!(sends(&there(), &asked, Said::Choice(1)).is_none());
}

#[test]
fn a_question_that_needs_a_field_opens_the_agent() {
    let secret = Question {
        secret: true,
        ..question("What is the code?", &["a", "b"])
    };
    let several = vec![question("One?", &["a"]), question("Two?", &["b"])];
    for (asked, text) in [
        (questions(vec![secret]), "What is the code?"),
        (
            questions(vec![question("What is its name?", &[])]),
            "What is its name?",
        ),
        (questions(several), "One?"),
        (questions(Vec::new()), ""),
    ] {
        assert_eq!(asked.0.text, text);
        assert_eq!(asked.0.ask.as_ref().unwrap().wants, Wants::Window);
        for said in [Said::Choice(0), Said::Approve, Said::Deny] {
            assert!(sends(&here(), &asked, said).is_none());
        }
    }
}

fn command(command: &str, approve: bool, deny: bool, details: RequestDetails) -> Prompt {
    Prompt::Command {
        command: command.into(),
        folder: "/fixture".into(),
        approve,
        deny,
        details,
    }
}

/// Today never says yes to a command that it can't show whole. The session of
/// the agent does.
#[test]
fn a_command_that_does_not_show_whole_is_only_refused_from_here() {
    let plain = RequestDetails::default;
    let only_there = RequestDetails {
        here_only: true,
        ..plain()
    };
    let hides = RequestDetails {
        files: vec!["src/a\u{202e}.rs".into()],
        ..plain()
    };
    for (runs, details, why) in [
        ("rm a\u{202e}txt.exe", plain(), Unseen::Hidden),
        ("export KEY=••••", plain(), Unseen::Private),
        (&*"x".repeat(whole::COMMAND + 1), plain(), Unseen::Long),
        // It fits elsewhere and not into the few lines of this page.
        (&*"x".repeat(500), plain(), Unseen::Long),
        ("NewTool\n{}", only_there, Unseen::Here),
        ("", hides, Unseen::Hidden),
    ] {
        let prompt = command(runs, true, true, details);
        let asked = local_request(&ChatRequest { id: 8, prompt });
        assert!(asked.0.text.ends_with(why.words()), "{}", asked.0.text);
        assert!(!asked.0.text.contains("xxx"));
        assert_eq!(asked.0.ask.as_ref().unwrap().wants, Wants::Refusal);
        assert!(sends(&here(), &asked, Said::Approve).is_none());
        assert!(matches!(
            sends(&here(), &asked, Said::Deny),
            Some(Action::CodexDecide {
                session: 4,
                request: 8,
                allow: false,
                always: false,
                mark: None,
            })
        ));
    }
}

/// The other computer keeps the command and says why.
#[test]
fn a_command_that_stays_on_its_computer_is_refused_from_here() {
    let token = "t".repeat(43);
    let chat: PairedChat = serde_json::from_value(serde_json::json!({
        "messages": [], "pending": [], "receipts": [], "can_send": true,
        "refusal": {"request": "r1", "why": "hidden", "token": token}
    }))
    .unwrap();
    let asked = paired(&chat);
    assert!(asked.0.text.contains(Unseen::Hidden.words()));
    assert!(sends(&there(), &asked, Said::Approve).is_none());
    let Some(Action::StartDeviceChatAction {
        request:
            PairedChatAction::Decide {
                request,
                approval,
                allow: false,
            },
        ..
    }) = sends(&there(), &asked, Said::Deny)
    else {
        panic!("the refusal was not sent");
    };
    assert_eq!((request.as_str(), &*approval.0), ("r1", &*token));

    // An earlier version there may still send such a command.
    let old = paired_request(&PairedChatRequest {
        id: "r2".into(),
        prompt: PairedChatPrompt::Command {
            command: "rm a\u{200b}".into(),
            folder: "/fixture".into(),
            approval: SecretText(token),
            danger: None,
            connector: None,
            note: None,
        },
    });
    assert!(sends(&there(), &old, Said::Approve).is_none());
    assert!(sends(&there(), &old, Said::Deny).is_some());
}

#[test]
fn an_agent_gets_only_the_answers_that_it_takes() {
    let request = |approve, deny| {
        let prompt = command("npm test", approve, deny, RequestDetails::default());
        local_request(&ChatRequest { id: 8, prompt })
    };
    let both = request(true, true);
    assert_eq!(both.0.text, "In /fixture it wants to run\nnpm test");
    let allowed = sends(&here(), &both, Said::Approve);
    assert!(matches!(
        allowed,
        Some(Action::CodexDecide {
            session: 4,
            request: 8,
            allow: true,
            always: false,
            mark: None,
        })
    ));
    let refused = sends(&here(), &both, Said::Deny);
    assert!(matches!(
        refused,
        Some(Action::CodexDecide {
            allow: false,
            always: false,
            ..
        })
    ));
    // Its own window has what it takes.
    let only_no = request(false, true);
    assert!(sends(&here(), &only_no, Said::Approve).is_none());
    assert!(sends(&here(), &only_no, Said::Deny).is_some());
    for asked in [request(true, false), request(false, false)] {
        assert_eq!(asked.0.ask.as_ref().unwrap().wants, Wants::Window);
        assert!(sends(&here(), &asked, Said::Approve).is_none());
        assert!(sends(&here(), &asked, Said::Deny).is_none());
    }
}

/// The words of the page and its answer belong to one request, so a yes can't
/// reach another one with the same number.
#[test]
fn a_decision_names_the_command_that_the_page_showed() {
    let details = RequestDetails {
        note: Some("Runs in the background.".into()),
        mark: Some("ab".into()),
        ..RequestDetails::default()
    };
    let prompt = command("npm start", true, true, details);
    let asked = local_request(&ChatRequest { id: 8, prompt });
    let words = "Runs in the background.\nIn /fixture it wants to run\nnpm start";
    assert_eq!(asked.0.text, words);
    for said in [Said::Approve, Said::Deny] {
        let Some(Action::CodexDecide { mark, .. }) = sends(&here(), &asked, said) else {
            panic!("the decision was not sent");
        };
        assert_eq!(mark.as_deref(), Some("ab"));
    }
}

#[test]
fn an_answer_to_a_paired_computer_has_its_approval() {
    let ask = |prompt| {
        paired_request(&PairedChatRequest {
            id: "r1".into(),
            prompt,
        })
    };
    let question = |answer| {
        ask(PairedChatPrompt::Question {
            question: "Which one?".into(),
            choices: vec!["A".into(), "B".into()],
            answer,
        })
    };
    let choice = question(None);
    let Some(Action::StartDeviceChatAction {
        device,
        task,
        request,
    }) = sends(&there(), &choice, Said::Choice(1))
    else {
        panic!("the choice was not sent");
    };
    assert_eq!((device.as_str(), task.as_str()), ("server", "9"));
    assert!(matches!(request, PairedChatAction::Choice { request, index: 1 } if request == "r1"));
    assert!(sends(&there(), &choice, Said::Choice(2)).is_none());
    // A proof that has another form is no proof.
    let choice = question(Some(SecretText("proof".into())));
    let sent = sends(&there(), &choice, Said::Choice(1));
    assert!(matches!(
        sent,
        Some(Action::StartDeviceChatAction {
            request: PairedChatAction::Choice { index: 1, .. },
            ..
        })
    ));

    let edit = ask(PairedChatPrompt::Edit {
        files: vec!["a.rs".into()],
        folder: "/fixture".into(),
        approval: SecretText("proof".into()),
        danger: None,
    });
    assert_eq!(edit.0.text, "In /fixture it wants to change a.rs.");
    let Some(Action::StartDeviceChatAction {
        request:
            PairedChatAction::Decide {
                request,
                approval,
                allow,
            },
        ..
    }) = sends(&there(), &edit, Said::Deny)
    else {
        panic!("the decision was not sent");
    };
    assert_eq!(
        (request.as_str(), approval.0.as_str(), allow),
        ("r1", "proof", false)
    );

    let open = ask(PairedChatPrompt::Question {
        question: "Anything else?".into(),
        choices: Vec::new(),
        answer: None,
    });
    assert_eq!(open.0.ask.unwrap().wants, Wants::Window);
}

#[test]
fn a_computer_that_gives_a_proof_gets_the_words_of_the_answer() {
    let token = "a".repeat(43);
    let asked = paired_request(&PairedChatRequest {
        id: "12".into(),
        prompt: PairedChatPrompt::Question {
            question: "Which one?".into(),
            choices: vec!["A".into(), "B".into()],
            answer: Some(SecretText(token.clone())),
        },
    });
    let Some(Action::StartDeviceChatAction {
        request: PairedChatAction::Answer(answer),
        ..
    }) = sends(&there(), &asked, Said::Choice(1))
    else {
        panic!("the answer was not sent");
    };
    assert_eq!((&*answer.request, &*answer.text), ("12", "B"));
    assert_eq!(answer.token.0, token);
}

fn asks(request: &str) -> (Heard, Option<Way>) {
    let ask = Some(Ask {
        request: request.into(),
        wants: Wants::Decision,
    });
    let heard = Heard {
        ask,
        ..Default::default()
    };
    (heard, Some(Way::Paired(None)))
}

#[test]
fn an_answered_request_stays_away_until_the_agent_asks_again() {
    let mut listener = Listener::default();
    listener.take(there(), asks("r1"));
    assert!(!listener.answered(&there()));
    let sent = |at, ticket| {
        Some(Sent {
            place: there(),
            request: "r1".into(),
            at,
            ticket,
        })
    };
    listener.sent = sent(Instant::now(), None);
    assert!(listener.answered(&there()) && !listener.answered(&here()));
    // Its last words show between two questions, and that is no question.
    listener.take(there(), (Heard::default(), None));
    assert!(listener.answered(&there()));
    listener.take(there(), asks("r2"));
    assert!(!listener.answered(&there()));

    listener.take(there(), asks("r1"));
    let before = Instant::now().checked_sub(SETTLES).unwrap();
    listener.sent = sent(before, None);
    assert!(!listener.answered(&there()));
    // The other computer still has to confirm this one.
    listener.sent = sent(before, Some(3));
    assert!(listener.answered(&there()));
}

#[test]
fn a_failed_answer_stays_beside_its_question() {
    let mut listener = Listener::default();
    let fail = |listener: &mut Listener| {
        listener.failed = Some((there(), "It did not arrive.".into()));
    };
    listener.take(there(), asks("r1"));
    fail(&mut listener);
    listener.take(there(), asks("r1"));
    assert_eq!(listener.trouble(&there()), Some("It did not arrive."));
    assert!(listener.trouble(&here()).is_none());
    // News of another agent change nothing about it.
    listener.take(here(), asks("r9"));
    assert!(listener.trouble(&there()).is_some());
    listener.take(there(), asks("r2"));
    assert!(listener.trouble(&there()).is_none());

    fail(&mut listener);
    listener.keep(&[&there()]);
    assert!(listener.trouble(&there()).is_some() && listener.heard(&here()).is_none());
    listener.keep(&[]);
    assert!(listener.trouble(&there()).is_none() && listener.heard(&there()).is_none());
}
