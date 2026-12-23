//! The Chat of an agent on a phone, with invented words.
use super::{Shot, Studio, blocks, theme};
use blocks::{
    AttachedPicture, BarTone, Density, Earlier, MessageQueue, QueueAction, Reopen, ReplyBox,
    ReplyDock, ReplyNotice, ReviewAction, SessionStatus, TaskIntro, TaskStatus, TerminalQuestion,
    Ticks, Turn, Waiting, bar_button, bar_button_width, completion_icon, continue_session,
    quote_bar, terminal_need,
    thread::{
        AccountLimit, AgentBar, AgentTag, ApprovalCard, Line, Loaded, Picture, PictureView,
        QuestionCard, Reached, Reply, SessionFacts, SessionReadings, SignInRequest, Thread, Yours,
        at_row_end, picture_page, thread_card, thread_foot, thread_line, thread_note, thread_page,
        thread_side,
    },
};
use eframe::egui::{CentralPanel, Color32, ColorImage, Context, Frame, Id, TextureHandle, Ui};
use std::time::{SystemTime, UNIX_EPOCH};
use togle_session::{ChatSteps, Provider, Quote, TerminalNeed};

const TOUCH: Density = Density::Touch;

/// What stands at the foot of the page.
#[derive(Clone, Copy, PartialEq)]
enum Foot {
    Reply,
    Quote,
    Stop,
    Terminal,
    Saved,
    ReadOnly,
    Picture,
    Upload,
    SignIn(bool),
}

#[derive(Clone, Copy)]
struct Scene {
    name: &'static str,
    height: f32,
    presses: &'static [&'static str],
    lines: fn() -> Vec<Line<'static>>,
    foot: Foot,
    before: fn(&mut Ui),
    after: fn(&mut Ui, &mut Thread<'_>),
    /// Starts at the first line instead of the last one.
    top: bool,
    /// The bar of a session stands over the conversation.
    bar: Option<SessionStatus>,
    width: f32,
}

pub fn draw(studio: &Studio) {
    let nothing = |_: &mut Ui, _: &mut Thread<'_>| {};
    let base = Scene {
        name: "thread",
        height: 1500.,
        presses: &["Message options", "Activity"],
        lines: talk,
        foot: Foot::Reply,
        before: |_| (),
        after: nothing,
        top: false,
        bar: None,
        width: 360.,
    };
    let scenes = [
        base,
        Scene {
            name: "thread-pinned",
            height: 560.,
            presses: &[],
            foot: Foot::Quote,
            ..base
        },
        Scene {
            name: "thread-long-question",
            height: 440.,
            presses: &[],
            lines: long,
            foot: Foot::Stop,
            after: |ui, thread| thread.progress(ui, false, true, "Running the tests"),
            ..base
        },
        Scene {
            name: "thread-top",
            height: 560.,
            presses: &[],
            top: true,
            ..base
        },
        Scene {
            name: "thread-sent",
            height: 900.,
            presses: &[],
            lines: sent,
            foot: Foot::Terminal,
            after: queue,
            ..base
        },
        Scene {
            name: "thread-asks",
            height: 1040.,
            presses: &[],
            lines: short,
            foot: Foot::Saved,
            after: asks,
            ..base
        },
        Scene {
            name: "thread-task",
            height: 700.,
            presses: &[],
            lines: || {
                vec![
                    Line::You(you("1", "Did you check the monthly totals?", 2)),
                    Line::Work {
                        key: "2",
                        text: "3 steps: Read 2 files, ran a test",
                    },
                    Line::Agent(agent(
                        "3",
                        "Yes. All 14 invoices are in the export and the totals match the report.",
                        1,
                    )),
                ]
            },
            foot: Foot::Picture,
            before: heading,
            after: |ui, _| {
                ui.add_space(10.);
                ReviewAction::Complete.button(ui, TOUCH, true);
            },
            ..base
        },
        Scene {
            name: "thread-upload",
            height: 420.,
            presses: &[],
            lines: short,
            foot: Foot::Upload,
            before: bar,
            ..base
        },
        Scene {
            name: "thread-session",
            height: 720.,
            presses: &[],
            foot: Foot::Stop,
            after: |ui, thread| thread.progress(ui, false, true, "Running the tests"),
            bar: Some(SessionStatus::Working),
            ..base
        },
        Scene {
            name: "thread-tablet",
            height: 720.,
            presses: &[],
            bar: Some(SessionStatus::Waiting),
            foot: Foot::Terminal,
            width: 1000.,
            ..base
        },
        Scene {
            name: "thread-tall-tablet",
            height: 1100.,
            presses: &[],
            bar: Some(SessionStatus::Idle),
            width: 700.,
            ..base
        },
        Scene {
            name: "thread-sign-in",
            height: 560.,
            presses: &[],
            lines: short,
            foot: Foot::SignIn(false),
            before: |ui| thread_line(ui, "The build is green."),
            after: |ui, _| {
                let text = "Run hermes model on Studio Laptop to connect a model provider, then send your request again.";
                thread_card(ui, "Agent setup needed", text);
            },
            ..base
        },
        Scene {
            name: "thread-signed-in",
            height: 420.,
            presses: &[],
            lines: short,
            foot: Foot::SignIn(true),
            ..base
        },
        Scene {
            name: "thread-note",
            height: 420.,
            presses: &[],
            lines: Vec::new,
            foot: Foot::ReadOnly,
            after: |ui, thread| {
                thread.progress(ui, false, false, "Waiting for you");
                thread.progress(ui, true, true, "Working");
                let text = "Could not load the conversation.";
                thread_note(ui, text, Some("Try again"));
                let text = "This agent hasn\u{2019}t shared messages from this session.";
                thread_note(ui, text, None);
            },
            ..base
        },
    ];
    for scene in scenes {
        let shot = Shot {
            name: scene.name,
            size: [scene.width, scene.height],
            scale: 2.,
            phone: true,
        };
        studio.press(shot, scene.presses, |ctx| page(ctx, scene));
    }
    let shot = |name, height| Shot {
        name,
        size: [360., height],
        scale: 2.,
        phone: true,
    };
    studio.shot(shot("thread-pictures", 1000.), |ctx| {
        let small = picture(ctx);
        SHOWN.set(Some(loaded(&small)));
        page(ctx, base);
        SHOWN.set(None);
    });
    studio.shot(shot("thread-picture-page", 640.), |ctx| {
        let view = PictureView::Ready(loaded(&picture(ctx)));
        picture_page(
            ctx,
            Id::new("picture"),
            "Screenshot of the export.png",
            view,
        );
    });
    studio.shot(shot("thread-details", 640.), |ctx| {
        page(ctx, base);
        details(ctx);
    });
}

thread_local! {
    /// The picture of the message, while a scene has it.
    static SHOWN: std::cell::Cell<Option<Loaded>> = const { std::cell::Cell::new(None) };
}

/// A made-up screenshot.
fn picture(ctx: &Context) -> TextureHandle {
    let kept = ctx.data(|data| data.get_temp::<TextureHandle>(Id::new("shot")));
    kept.unwrap_or_else(|| {
        let mut image = ColorImage::filled([320, 200], Color32::from_rgb(232, 236, 244));
        for y in 0..200 {
            for x in 0..320 {
                let row = y / 25;
                let ink = y % 25 > 8 && y % 25 < 16 && x > 20 && x < 120 + row * 20;
                if y < 25 || ink {
                    image.pixels[y * 320 + x] = Color32::from_rgb(67, 80, 207);
                }
            }
        }
        let texture = ctx.load_texture("shot", image, Default::default());
        ctx.data_mut(|data| data.insert_temp(Id::new("shot"), texture.clone()));
        texture
    })
}

fn loaded(texture: &TextureHandle) -> Loaded {
    Loaded {
        texture: texture.id(),
        size: texture.size(),
    }
}

/// The sheet behind the three dots.
fn details(ctx: &Context) {
    blocks::dialog(ctx, Id::new("details"), TOUCH, |ui| {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            let words = blocks::page::Words::Heading;
            words.show(ui, TOUCH, "Fix the invoice export that skips the last row");
            let words = blocks::page::Words::Note;
            words.show(ui, TOUCH, "Studio Laptop · Claude Code · Work");
            words.show(ui, TOUCH, "Projects/Storefront/services/invoices");
            let limit = |label: &'static str, used, minutes: u64| AccountLimit {
                label: label.into(),
                used,
                resets_at: Some(minutes * 60_000),
            };
            SessionFacts {
                model: Some("Claude Opus 5"),
                updated: Some(1_790_000_000_000),
                away: Some("Studio Laptop is offline."),
                usage: Some(SessionReadings {
                    session: &["84.2K tokens".into(), "$1.20".into()],
                    limits: vec![limit("5h", 62., 130), limit("Weekly", 18.5, 4_000)],
                }),
            }
            .show(ui, 0);
        });
        blocks::page::button(
            ui,
            TOUCH,
            "Make task",
            blocks::page::ButtonStyle::Secondary,
            true,
        );
        blocks::page::button(ui, TOUCH, "Done", blocks::page::ButtonStyle::Link, true);
    });
}

fn page(ctx: &Context, scene: Scene) {
    let colors = theme::palette(&ctx.style().visuals);
    let page = CentralPanel::default().frame(Frame::NONE.fill(colors.surface));
    page.show(ctx, |ui| thread_page(ui, |ui| conversation(ui, scene)));
}

fn conversation(ui: &mut Ui, scene: Scene) {
    if let Some(status) = scene.bar {
        session_bar(ui, status);
    }
    ui.spacing_mut().item_spacing.y = 0.;
    let side = thread_side(ui.available_width());
    let id = Id::new("preview-thread");
    let dock = ReplyDock::new(ui, id, 74.);
    let mut area = dock.transcript();
    if scene.top {
        area = area.stick_to_bottom(false).vertical_scroll_offset(0.);
    }
    let lines = (scene.lines)();
    let thread = Thread::new(ui.ctx(), id.with("thread"), true, true);
    thread.show(ui, area, side, |ui, thread| {
        (scene.before)(ui);
        if !lines.is_empty() {
            thread.earlier(ui, Earlier::Offered, None);
        }
        thread.lines(ui, &lines);
        (scene.after)(ui, thread);
    });
    dock.show(ui, |ui| thread_foot(ui, side, |ui| foot(ui, scene.foot)));
}

fn session_bar(ui: &mut Ui, status: SessionStatus) {
    let bar = AgentBar {
        back: "Back to Agents",
        title: "Fix the invoice export that skips the last row",
        host: "Studio Laptop",
        server: false,
        folder: "Projects/Storefront/services/invoices",
        task: Some("SHOP-12"),
        agent: Some(AgentTag {
            provider: Provider::Claude,
            name: "Work",
            full: "Claude Code · Work",
        }),
    };
    bar.show(ui, true, |ui| {
        status.pill(ui, TOUCH);
        let labels = ["YOLO off", "Open terminal"];
        let widths = labels.map(|label| bar_button_width(ui, label));
        at_row_end(ui, widths[0] + 7. + widths[1]);
        ui.spacing_mut().item_spacing.x = 7.;
        bar_button(ui, labels[0], BarTone::Plain, true);
        bar_button(ui, labels[1], BarTone::Link, true);
    });
}

fn foot(ui: &mut Ui, foot: Foot) {
    match foot {
        Foot::Terminal => {
            let text = terminal_need("Claude Code", TerminalNeed::Approval, true);
            TerminalQuestion {
                text: &text,
                opens: Some("Open Terminal"),
                stop: Some(false),
                ..TerminalQuestion::default()
            }
            .show(ui, TOUCH);
        }
        Foot::Saved => {
            let host = blocks::ChatHost {
                name: "Studio Laptop",
                server: false,
                codex: false,
                background: None,
            };
            let problem = Some("The host could not continue this session.");
            continue_session(ui, TOUCH, Some(host), Reopen::Offered, problem);
        }
        Foot::ReadOnly => ReplyNotice {
            icon: blocks::Icon::Lock,
            title: "Read-only conversation",
            detail: "This session is still open on Studio Laptop. Reply there.",
        }
        .show(ui, TOUCH, |_| ()),
        Foot::SignIn(opened) => {
            let ask = SignInRequest {
                app: "GitHub",
                opened,
                yolo: !opened,
                answers: ["I’ve signed in", "Skip"],
                busy: false,
                problem: opened.then_some("The host did not confirm the decision."),
            };
            ask.show(ui);
        }
        Foot::Upload => {
            AttachedPicture {
                name: "Screenshot of the export.png",
                state: "Uploading image…",
                drop: Some("Cancel upload"),
            }
            .show(ui);
        }
        Foot::Reply | Foot::Quote | Foot::Stop | Foot::Picture => {
            let mut draft = String::new();
            if foot == Foot::Quote {
                let quote = Quote::from_visible_text("The export skipped the last row.");
                quote_bar(ui, TOUCH, &quote.expect("words"));
                draft = "Which rows did it skip before?".into();
            }
            let turn = Turn {
                stopping: false,
                interrupts: false,
            };
            ReplyBox {
                agent: "Claude Code",
                can_attach: true,
                attached: foot == Foot::Picture,
                can_send: true,
                waits: foot == Foot::Stop,
                turn: (foot == Foot::Stop).then_some(turn),
                task: false,
                talk: None,
            }
            .show(ui, TOUCH, Id::new("reply"), &mut draft, |ui| {
                if foot == Foot::Picture {
                    let name = "Screenshot of the export.png";
                    AttachedPicture {
                        name,
                        state: "",
                        drop: None,
                    }
                    .show(ui);
                    ui.add_space(6.);
                }
            });
        }
    }
}

/// The top of a task's page.
fn heading(ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        ReviewAction::Back.button(ui, TOUCH, true);
        ReviewAction::OpenAgent.button(ui, TOUCH, true);
        completion_icon(ui, TOUCH, false, true);
        completion_icon(ui, TOUCH, true, false);
    });
    TaskIntro {
        title: "Fix the invoice export that skips the last row",
        brief: Some("The invoice export skips the last row. Please fix it and add a test."),
        status: TaskStatus::Ready,
        age: Some("5m"),
        note: None,
        account: Some(("Studio Laptop", "Claude Code · Work")),
    }
    .phone(ui, false);
}

/// The second row in the bar of a session.
fn bar(ui: &mut Ui) {
    for status in SessionStatus::ORDER {
        ui.horizontal(|ui| {
            status.pill(ui, TOUCH);
            bar_button(ui, "YOLO off", BarTone::Plain, true);
            bar_button(ui, "YOLO on", BarTone::Alarm, true);
            bar_button(
                ui,
                "Open terminal",
                BarTone::Link,
                status != SessionStatus::Idle,
            );
        });
    }
}

fn at(minutes: u64) -> Option<u64> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    Some(now.unwrap_or_default().as_millis() as u64 - minutes * 60_000)
}

fn you(key: &'static str, text: &'static str, minutes: u64) -> Yours<'static> {
    Yours {
        key,
        text,
        at: at(minutes),
        reached: Reached::Ticks(Ticks::Taken),
        ..Yours::default()
    }
}

fn agent(key: &'static str, text: &'static str, minutes: u64) -> Reply<'static> {
    Reply {
        key,
        text,
        at: at(minutes),
        steps: ChatSteps::default(),
    }
}

const ANSWER: &str = "The export skipped the last row of every month. I fixed the loop in `export.rs` and added a test with three months.\n\n- 14 invoices came back\n- The monthly report shows the same total as the list\n\nRun `cargo test export` to see it.";

fn talk() -> Vec<Line<'static>> {
    let work = ChatSteps {
        commands: 2,
        reads: 5,
        changes: 1,
        ..ChatSteps::default()
    };
    vec![
        Line::You(you("1", "Hi", 95)),
        Line::Agent(agent("2", "Hello. What would you like to change?", 95)),
        Line::You(you(
            "3",
            "The invoice export skips the last row. Please fix it and add a test.",
            42,
        )),
        Line::Agent(Reply {
            steps: work,
            ..agent("4", "I look at the export first.", 41)
        }),
        Line::Agent(agent("5", ANSWER, 38)),
        Line::You(Yours {
            pictures: vec![
                Picture {
                    name: "Image 1",
                    id: Some("1"),
                    loaded: SHOWN.get(),
                },
                Picture {
                    name: "notes.txt",
                    id: None,
                    loaded: None,
                },
            ],
            ..you("6", "This is what I see now.", 12)
        }),
        Line::Agent(agent(
            "7",
            "That looks right. The total matches the report.",
            11,
        )),
        Line::You(you(
            "8",
            "Replying to \u{201c}The export skipped the last row of every month. I fixed the loop in export.rs and added a test with three months, so that the total of the report matches.\u{201d}\n\nDid that change old exports too?",
            3,
        )),
        Line::Agent(agent(
            "9",
            "No. An export is written once and stays as it is. To repair the old ones, run the export again for each month.\n\n| Month | Rows |\n| --- | --- |\n| October | 212 |\n| November | 198 |\n\nTogle keeps both files, so you can compare them before you delete the old ones. I can do that for you if you tell me which months matter.\n\nThe files are in the folder `exports`, one for each month, and the name of a new file ends with the day of its export.",
            2,
        )),
    ]
}

fn long() -> Vec<Line<'static>> {
    let text = "Please go through the export of invoices and the monthly report and check these points one after the other:\n\n1. The last row of a month\n2. Invoices without a customer\n3. Amounts in another currency\n4. The total of the report\n5. The name of the file\n\nWrite a test for each of them and tell me what you changed.";
    vec![
        Line::You(you("1", text, 9)),
        Line::Agent(agent("2", ANSWER, 6)),
        Line::Agent(agent("3", ANSWER, 4)),
    ]
}

fn short() -> Vec<Line<'static>> {
    vec![
        Line::You(you("1", "Clean the build folder.", 2)),
        Line::Work {
            key: "2",
            text: "3 steps: Read 2 files, ran a command",
        },
        Line::Agent(agent("3", "It holds 14 GB of old builds.", 1)),
    ]
}

fn sent() -> Vec<Line<'static>> {
    let mut lines = short();
    let mine = |key, text, reached| {
        Line::You(Yours {
            reached,
            again: true,
            ..you(key, text, 0)
        })
    };
    lines.extend([
        mine("4", "Keep the newest two.", Reached::Queued),
        mine("5", "And list them.", Reached::Unconfirmed),
        mine(
            "6",
            "Then run the tests.",
            Reached::Failed("The computer did not answer in time."),
        ),
        mine("7", "Thanks", Reached::Ticks(Ticks::Waiting)),
    ]);
    lines
}

fn queue(ui: &mut Ui, thread: &mut Thread<'_>) {
    thread.progress(ui, true, true, "Reading the folder");
    let held = ["Then run the slow tests too.", "Picture"];
    let held = held.into_iter().enumerate().map(|(id, text)| Waiting {
        id: id as u64,
        text,
        pictures: 0,
    });
    MessageQueue {
        name: "Studio Laptop",
        taken: Vec::new(),
        held: held.collect(),
        paused: false,
        note: Some("The agent takes them when it finishes this turn."),
        release: Some(QueueAction::Send),
        busy: None,
        editable: false,
        removable: true,
        clearable: false,
    }
    .show(ui, TOUCH);
}

fn asks(ui: &mut Ui, _: &mut Thread<'_>) {
    let answers = [
        "Yes, delete them".to_owned(),
        "No, move them to the other drive and tell me how much room that leaves".to_owned(),
    ];
    QuestionCard {
        host: "Studio Laptop",
        question: "Shall I delete the 12 oldest builds?",
        answers: &answers,
        can_answer: true,
        leads: false,
        busy: false,
        problem: Some("The host did not confirm the decision."),
    }
    .show(ui);
    ApprovalCard {
        host: "Tso VPS",
        server: true,
        title: "Allow this action?",
        folder: "projects/storefront",
        action: "rm -rf target/debug/incremental && cargo test --workspace",
        danger: Some("This command deletes files."),
        sending: None,
        problem: Some("The host did not confirm the decision."),
    }
    .show(ui);
}
