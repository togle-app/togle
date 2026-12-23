//! Drives a conversation the way a person and a screen reader do.
use super::*;
use crate::ui::Ticks;
use egui::{
    CentralPanel, Event, OutputCommand, PlatformOutput, Pos2, RawInput, Vec2,
    accesskit::{Action, ActionRequest, Node, NodeId, Role},
};
use togle_session::ChatSteps;

const SIDE: f32 = 14.;
const ANSWER: &str = "I fixed the loop and added a test.\n\n- One\n- Two\n- Three\n\nRun `cargo test` to see it.\n\nThe report shows the same total as the list, and old exports stay as they are.";

struct Seen {
    output: PlatformOutput,
    action: Option<ThreadAction<'static>>,
    offset: f32,
    /// Where each part starts, from the top of the view.
    tops: Vec<f32>,
}

impl Seen {
    fn nodes(&self) -> &[(NodeId, Node)] {
        &self.output.accesskit_update.as_ref().unwrap().nodes
    }

    fn find(&self, name: &str) -> Option<(NodeId, Rect)> {
        let named = |node: &Node| node.label() == Some(name) || node.value() == Some(name);
        let (id, node) = self.nodes().iter().find(|(_, node)| named(node))?;
        let bounds = node.bounds()?;
        let min = pos2(bounds.x0 as f32, bounds.y0 as f32);
        let max = pos2(bounds.x1 as f32, bounds.y1 as f32);
        Some((*id, Rect::from_min_max(min, max)))
    }

    /// How often a screen reader says it. The runs of a label only repeat it.
    fn count(&self, name: &str) -> usize {
        let named = |node: &Node| node.label() == Some(name) || node.value() == Some(name);
        let nodes = self.nodes().iter().map(|(_, node)| node);
        nodes
            .filter(|node| node.role() != Role::TextRun && named(node))
            .count()
    }

    #[track_caller]
    fn at(&self, name: &str) -> Rect {
        let found = self.find(name);
        found.unwrap_or_else(|| panic!("nothing says {name}")).1
    }
}

struct Screen {
    ctx: Context,
    size: Vec2,
    pins: bool,
    can_quote: bool,
    earlier: Earlier,
}

impl Screen {
    fn new(height: f32) -> Self {
        let ctx = Context::default();
        crate::theme::apply(&ctx);
        ctx.enable_accesskit();
        Self {
            ctx,
            size: vec2(360., height),
            pins: true,
            can_quote: true,
            earlier: Earlier::Complete,
        }
    }

    fn scope() -> Id {
        Id::new("thread")
    }

    fn draw(&self, lines: &[Line<'static>], events: Vec<Event>) -> Seen {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..RawInput::default()
        };
        let (mut action, mut offset, mut tops) = (None, 0., Vec::new());
        let frame = self.ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                let area = ScrollArea::vertical()
                    .id_salt("area")
                    .auto_shrink([false, false])
                    .stick_to_bottom(true);
                let thread = Thread::new(ctx, Self::scope(), self.pins, self.can_quote);
                let pressed = thread.show(ui, area, SIDE, |ui, thread| {
                    thread.earlier(ui, self.earlier, Some("The computer did not answer."));
                    thread.lines(ui, lines);
                    offset = thread.view.top() - thread.start;
                    tops = thread.parts.iter().map(|(_, top)| top - offset).collect();
                });
                action = pressed.or(action.take());
            });
        });
        Seen {
            output: frame.platform_output,
            action,
            offset,
            tops,
        }
    }

    /// Draws until nothing moves any more.
    fn settle(&self, lines: &[Line<'static>]) -> Seen {
        for _ in 0..4 {
            self.draw(lines, Vec::new());
        }
        self.draw(lines, Vec::new())
    }

    fn press(&self, lines: &[Line<'static>], name: &str) -> Seen {
        let (target, _) = self.settle(lines).find(name).expect(name);
        let request = ActionRequest {
            target,
            action: Action::Click,
            data: None,
        };
        self.draw(lines, vec![Event::AccessKitActionRequest(request)])
    }

    fn scroll(&self, lines: &[Line<'static>], delta: f32) -> Seen {
        let over = Event::PointerMoved(pos2(180., self.size.y - 20.));
        let wheel = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0., delta),
            modifiers: egui::Modifiers::NONE,
        };
        self.draw(lines, vec![over, wheel]);
        for _ in 0..30 {
            self.draw(lines, Vec::new());
        }
        self.draw(lines, vec![Event::PointerGone])
    }
}

fn you(key: &'static str, text: &'static str) -> Line<'static> {
    Line::You(asked(key, text))
}

fn asked(key: &'static str, text: &'static str) -> Yours<'static> {
    Yours {
        key,
        text,
        reached: Reached::Ticks(Ticks::Taken),
        ..Yours::default()
    }
}

fn agent(key: &'static str, text: &'static str) -> Line<'static> {
    Line::Agent(Reply {
        key,
        text,
        ..Reply::default()
    })
}

#[test]
fn codex_answers_show_their_own_questions_on_the_phone_and_when_pinned() {
    let text = r#"<send_user_message_question_reply>
        [{"answer":"Use both","question":"Which devices?","questionItemId":"a"}]
        </send_user_message_question_reply>"#;
    let mut screen = Screen::new(420.);
    screen.size.x = 320.;
    screen.pins = false;
    let task = screen.settle(&[you("1", text)]);
    assert!(task.at("Which devices?").bottom() <= task.at("Use both").top());
    screen.pins = true;
    let pinned = screen.settle(&[you("1", text), agent("2", ANSWER), agent("3", ANSWER)]);
    assert_eq!(pinned.count("Which devices?"), 1);
    assert_eq!(pinned.count("Use both"), 1);
    assert!(pinned.at("Which devices?").top() > 0.);
    assert!(pinned.at("Use both").bottom() < 125.);
    assert!(!pinned.nodes().iter().any(|(_, node)| {
        [node.label(), node.value()]
            .into_iter()
            .flatten()
            .any(|t| t.contains("questionItemId") || t.contains("send_user_message"))
    }));
}

fn talk() -> Vec<Line<'static>> {
    vec![
        you("1", "First question"),
        agent("2", ANSWER),
        you("3", "Second question"),
        agent("4", ANSWER),
        you("5", "Third question"),
        agent("6", ANSWER),
        agent("7", ANSWER),
    ]
}

#[test]
fn the_question_of_the_answer_in_view_stays_until_the_next_one_pushes_it_out() {
    let screen = Screen::new(300.);
    let lines = talk();
    let end = screen.settle(&lines);
    // Its bubble has 9 points and a line of 17 over the words.
    let words = 9. + 17. + 4.;
    let third = end.at("Third question");
    assert!((third.top() - words).abs() < 2., "{third:?}");
    assert_eq!(end.count("Third question"), 1);
    let mut before = end.offset;
    let mut pushed = false;
    let mut stood = false;
    while before > 0. {
        let seen = screen.scroll(&lines, 20.);
        assert!(seen.offset < before, "{} after {before}", seen.offset);
        before = seen.offset;
        for name in ["First question", "Second question", "Third question"] {
            assert_eq!(seen.count(name), 1, "{name} at {before}");
        }
        let second = seen.at("Second question").top();
        let third = seen.at("Third question").top();
        if (second - words).abs() < 2. && third > 80. {
            stood = true;
        }
        if second < words - 2. && third > 20. && third < 90. {
            // The bubble below never covers the one above.
            assert!(third - second > 60., "{second} and {third}");
            pushed = true;
        }
    }
    assert!(stood && pushed, "stood: {stood}, pushed: {pushed}");
    let first = screen.settle(&lines).at("First question");
    assert!(
        first.top() > words + 10.,
        "the first question stands in its place"
    );
}

#[test]
fn a_question_on_the_page_of_a_task_scrolls_away() {
    let mut screen = Screen::new(300.);
    screen.pins = false;
    let end = screen.settle(&talk());
    assert!(end.at("Third question").bottom() < 0.);
}

#[test]
fn a_press_on_the_question_does_not_reach_the_answer_below_it() {
    const LINKS: &str = "[one](https://example.org/1)\n\n[two](https://example.org/2)\n\n[three](https://example.org/3)\n\n[four](https://example.org/4)\n\n[five](https://example.org/5)\n\n[six](https://example.org/6)\n\n[seven](https://example.org/7)\n\n[eight](https://example.org/8)\n\n[nine](https://example.org/9)\n\n[ten](https://example.org/10)";
    let screen = Screen::new(200.);
    let lines = [you("1", "Which pages?"), agent("2", LINKS)];
    let seen = screen.settle(&lines);
    let names = [
        "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    ];
    let bubble = seen.at("Which pages?").bottom() + 9.;
    let covered = names.iter().find(|name| {
        let rect = seen.at(name);
        rect.top() > 0. && rect.bottom() < bubble
    });
    let covered = seen.at(covered.expect("a link below the question"));
    let click = |pressed| Event::PointerButton {
        pos: covered.center(),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    screen.draw(
        &lines,
        vec![Event::PointerMoved(covered.center()), click(true)],
    );
    screen.draw(&lines, vec![click(false)]);
    let after = screen.settle(&lines);
    assert!(after.find("Open link").is_none());
    let last = after.at("ten").center();
    let click = |pressed| Event::PointerButton {
        pos: last,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    screen.draw(&lines, vec![Event::PointerMoved(last), click(true)]);
    screen.draw(&lines, vec![click(false)]);
    assert!(screen.settle(&lines).find("Open link").is_some());
}

#[test]
fn earlier_turns_show_where_someone_asked_for_them_and_later_ones_do_not_move_the_words() {
    let mut screen = Screen::new(300.);
    let lines = talk();
    screen.earlier = Earlier::Offered;
    screen.settle(&lines[2..]);
    let top = screen.scroll(&lines[2..], 1e4);
    assert_eq!(top.offset, 0.);
    let asked = screen.press(&lines[2..], "Show earlier");
    assert_eq!(asked.action, Some(ThreadAction::Earlier));
    screen.earlier = Earlier::Reading;
    let reading = screen.settle(&lines[2..]);
    assert!(reading.find("Reading earlier messages…").is_some());
    screen.earlier = Earlier::Complete;
    let came = screen.settle(&lines);
    assert_eq!(came.offset, 0., "the first question shows");
    assert!(came.at("First question").top() < 60.);
    // Someone reads the second answer while the computer drops the first turn.
    let read = screen.scroll(&lines, -(came.tops[3] + 20.));
    let answer = read.tops[3];
    assert!(answer < 0., "{answer}");
    let dropped = screen.settle(&lines[2..]);
    assert!((dropped.tops[1] - answer).abs() < 1.5, "{answer} moved");
    // A new turn at the end leaves the words in view where they are.
    let mut longer = lines[2..].to_vec();
    longer.push(you("8", "Fourth question"));
    let after = screen.settle(&longer);
    assert!((after.tops[1] - answer).abs() < 1.5);
}

#[test]
fn a_failed_try_for_earlier_turns_says_why_and_can_be_repeated() {
    let mut screen = Screen::new(300.);
    screen.earlier = Earlier::Failed;
    let lines = [you("1", "Hi")];
    let seen = screen.settle(&lines);
    assert!(seen.find("The computer did not answer.").is_some());
    let asked = screen.press(&lines, "Show earlier");
    assert_eq!(asked.action, Some(ThreadAction::Earlier));
}

#[test]
fn the_view_follows_new_words_until_someone_reads_above_and_goes_back_on_request() {
    let screen = Screen::new(300.);
    let lines = talk();
    screen.settle(&lines[..4]);
    let end = |seen: &Seen, name| seen.at(name).bottom();
    let third = screen.settle(&lines[..5]);
    assert!(end(&third, "Third question") < 300., "a new question shows");
    screen.settle(&lines);
    let above = screen.scroll(&lines, 300.);
    assert!(above.find("Go to the latest").is_some());
    let mut longer = lines.clone();
    longer.push(you("8", "Fourth question"));
    let still = screen.settle(&longer);
    assert!((still.offset - above.offset).abs() < 1.);
    assert!(end(&still, "Fourth question") > 300.);
    screen.press(&longer, "Go to the latest");
    let latest = screen.settle(&longer);
    assert!(end(&latest, "Fourth question") < 300.);
    assert!(latest.find("Go to the latest").is_none());
    screen.scroll(&longer, 300.);
    Thread::go_to_end(&screen.ctx, Screen::scope());
    let sent = screen.settle(&longer);
    assert!(end(&sent, "Fourth question") < 300.);
}

#[test]
fn a_long_question_shows_its_first_words_and_is_read_out_once() {
    const LONG: &str = "Please check these points:\n\n1. One\n2. Two\n3. Three\n4. Four\n5. Five\n6. Six\n7. Seven\n8. Eight";
    let screen = Screen::new(330.);
    let lines = [you("1", LONG), agent("2", ANSWER), agent("3", ANSWER)];
    let seen = screen.settle(&lines);
    assert!(seen.at("Please check these points:").bottom() < 0.);
    assert_eq!(seen.count("You"), 1);
    assert_eq!(seen.count("Please check these points:"), 1);
}

#[test]
fn the_options_of_an_answer_cover_all_of_its_parts() {
    let mut screen = Screen::new(600.);
    let lines = [
        you("1", "Hi"),
        agent("2", "See the [docs](https://example.org) first."),
        agent("3", "Then run it."),
        you("4", "Thanks"),
        agent("5", "Done"),
    ];
    let seen = screen.settle(&lines);
    assert_eq!(seen.count("Message options"), 2);
    assert!(seen.find("Copy the answer").is_none());
    screen.press(&lines, "Message options");
    let quoted = screen.press(&lines, "Quote this reply");
    match quoted.action {
        Some(ThreadAction::Quote(quote)) => {
            assert_eq!(quote.as_str(), "See the docs first. Then run it.");
        }
        other => panic!("{other:?}"),
    }
    assert!(screen.settle(&lines).find("Copy the answer").is_none());
    screen.press(&lines, "Message options");
    let copied = screen.press(&lines, "Copy the answer");
    let all = "See the [docs](https://example.org) first.\n\nThen run it.";
    let commands = &copied.output.commands;
    assert!(
        matches!(commands.as_slice(), [OutputCommand::CopyText(text)] if text == all),
        "{commands:?}"
    );
    let shown = screen.draw(&lines, Vec::new());
    assert!(shown.find("Copied").is_some());
    // Without the right to write there is nothing to quote for.
    screen.can_quote = false;
    let seen = screen.settle(&lines);
    assert!(seen.find("Quote this reply").is_none() && seen.find("Copied").is_some());
}

#[test]
fn a_link_shows_where_it_goes_and_only_open_hands_it_to_the_browser() {
    let screen = Screen::new(600.);
    let answer = "Visit [docs](https://Example.org/a%20b) now.";
    let lines = [you("1", "Where?"), agent("2", answer)];
    for name in ["Open link", "Copy link", "Cancel"] {
        let seen = screen.settle(&lines);
        assert!(seen.output.commands.is_empty() && seen.find(name).is_none());
        assert!(screen.press(&lines, "docs").output.commands.is_empty());
        let url = "https://example.org/a%20b";
        assert!(screen.settle(&lines).find(url).is_some());
        let pressed = screen.press(&lines, name);
        match (name, pressed.output.commands.as_slice()) {
            ("Open link", [OutputCommand::OpenUrl(target)]) => assert_eq!(target.url, url),
            ("Copy link", [OutputCommand::CopyText(text)]) => assert_eq!(text, url),
            ("Cancel", []) => (),
            (_, commands) => panic!("{name} did {commands:?}"),
        }
        assert!(pressed.action.is_none());
        assert!(screen.settle(&lines).find(name).is_none());
    }
}

#[test]
fn a_message_that_did_not_arrive_can_be_sent_again_or_forgotten() {
    let screen = Screen::new(700.);
    let mine = |reached, again| {
        [Line::You(Yours {
            reached,
            again,
            ..asked("7", "Run the tests.")
        })]
    };
    let failed = mine(Reached::Failed("No answer."), true);
    assert!(screen.settle(&failed).find("No answer.").is_some());
    let pressed = |lines, name| screen.press(lines, name).action;
    assert_eq!(
        pressed(&failed, "Try again"),
        Some(ThreadAction::Again("7"))
    );
    assert_eq!(pressed(&failed, "Remove"), Some(ThreadAction::Forget("7")));
    let refused = mine(Reached::Failed("Not allowed."), false);
    assert!(screen.settle(&refused).find("Try again").is_none());
    let unsure = mine(Reached::Unconfirmed, true);
    let seen = screen.settle(&unsure);
    assert!(seen.find("Try again").is_none() && seen.find("Delivery unconfirmed").is_some());
    assert_eq!(pressed(&unsure, "Dismiss"), Some(ThreadAction::Forget("7")));
    let queued = screen.settle(&mine(Reached::Queued, false));
    assert!(queued.find("Queued").is_some());
}

#[test]
fn bubbles_fit_their_words_and_stay_in_the_column() {
    const LONG: &str = "A longer request that will wrap on a narrow display. Please review the changes and summarize the results.";
    let screen = Screen::new(900.);
    let picture = Picture {
        name: "Image 1",
        id: Some("a"),
        loaded: None,
    };
    let lines = [
        you("1", "OK"),
        you("2", LONG),
        Line::You(Yours {
            pictures: vec![picture],
            ..asked("3", "Look")
        }),
        you(
            "4",
            "Replying to \u{201c}Words from an answer that take more than the two lines which a quote has until someone asks for all of it, so that the rest of these words is cut.\u{201d}\n\nWhy?",
        ),
        agent("5", "Done"),
    ];
    let seen = screen.settle(&lines);
    let right = 360. - SIDE - 12.;
    let short = seen.at("OK");
    assert!(short.left() > 200. && short.right() <= right + 1.);
    let long = seen.at(LONG);
    assert!(long.left() >= SIDE + 12. && long.right() <= right + 1.);
    assert!(long.width() > 200., "{long:?}");
    // The answer starts at the other side.
    assert!((seen.at("Done").left() - SIDE - 13.).abs() < 1.);
    let opened = screen.press(&lines, "View Image 1");
    assert_eq!(opened.action, Some(ThreadAction::Picture(picture)));
    let two = seen.at("Show quoted text");
    screen.press(&lines, "Show quoted text");
    let all = screen.settle(&lines).at("Collapse quoted text");
    assert!(two.height() == 34. && all.height() > 60., "{two:?} {all:?}");
    for (_, node) in seen.nodes() {
        let Some(bounds) = node.bounds().filter(|_| node.role() == Role::Button) else {
            continue;
        };
        assert!(bounds.x0 as f32 >= SIDE && bounds.x1 as f32 <= 360. - SIDE);
    }
}

#[test]
fn a_picture_on_this_device_shows_with_its_message() {
    let screen = Screen::new(700.);
    let picture = |name, loaded: bool| Picture {
        name,
        id: Some("a"),
        loaded: loaded.then_some(Loaded {
            texture: egui::TextureId::User(1),
            size: [640, 480],
        }),
    };
    let pictures = vec![picture("Image 1", true), picture("Image 2", false)];
    let lines = [Line::You(Yours {
        pictures,
        ..asked("3", "Look")
    })];
    let seen = screen.settle(&lines);
    assert_eq!(seen.at("View Image 1").size(), vec2(192., 112.));
    assert!(seen.at("View Image 2").height() < 60.);
    let pressed = screen.press(&lines, "View Image 1");
    let opens = Some(ThreadAction::Picture(picture("Image 1", true)));
    assert_eq!(pressed.action, opens);
}

#[test]
fn work_opens_in_one_place_before_the_answer() {
    let screen = Screen::new(700.);
    let work = ChatSteps {
        commands: 2,
        ..ChatSteps::default()
    };
    let reply = |key, text, steps| {
        Line::Agent(Reply {
            key,
            text,
            at: None,
            steps,
        })
    };
    let lines = [
        you("1", "Go"),
        reply("2", "First", work),
        Line::Work {
            key: "3",
            text: "3 steps: Read 2 files",
        },
        reply("4", "Second", ChatSteps::default()),
        reply("5", "Third", work),
    ];
    let seen = screen.settle(&lines);
    assert_eq!(seen.count("Activity"), 1);
    assert!(seen.at("Activity").bottom() <= seen.at("First").top());
    screen.press(&lines, "Activity");
    let open = screen.settle(&lines);
    assert!(open.find("4 commands").is_some());
    assert!(open.find("3 steps · Read 2 files").is_some());
}
