//! The Chat of an agent with invented words, on its page and under a task.
use super::{Shot, Studio, blocks, theme};
use blocks::{
    Density, Earlier, FileTag, Listed, MessageQueue, QueueAction, ReplyBox, ReplyDock,
    ReviewAction, Said, StartPane, Talk, TalkKey, TaskIntro, TaskPage, TaskPager, TaskStatus,
    TaskToolbar, TerminalQuestion, Ticks, ToolbarIcon, Turn, Waiting, chat_band, chat_foot,
    page::Words, reply_quote, review_actions, terminal_need, toast, unconfirmed_note,
};
use eframe::egui::{CentralPanel, Frame, Id, Margin, Ui, vec2};
use std::time::{SystemTime, UNIX_EPOCH};
use togle_session::{ChatMeta, ChatSteps, Quote, TerminalNeed};

const DESKTOP: Density = Density::Desktop;
const MINUTE: u64 = 60_000;

/// What stands over the foot.
#[derive(Clone, Copy, PartialEq)]
enum Foot {
    Reply,
    Working,
    Interrupt,
    Queue,
    Paused,
    Question,
}

pub fn draw(studio: &Studio) {
    type Scene<'a> = (&'static str, [f32; 2], Option<Foot>, &'a [&'a str]);
    let scenes: [Scene<'_>; 10] = [
        ("chat-thread", [640., 1500.], Some(Foot::Reply), &[]),
        ("chat-working", [640., 620.], Some(Foot::Working), &[]),
        ("chat-interrupt", [640., 620.], Some(Foot::Interrupt), &[]),
        ("chat-queue", [640., 620.], Some(Foot::Queue), &[]),
        ("chat-queue-narrow", [330., 620.], Some(Foot::Queue), &[]),
        ("chat-paused", [640., 620.], Some(Foot::Paused), &[]),
        ("chat-question", [640., 620.], Some(Foot::Question), &[]),
        (
            "chat-question-narrow",
            [330., 620.],
            Some(Foot::Question),
            &[],
        ),
        ("chat-away", [640., 620.], Some(Foot::Reply), &["Fix it"]),
        ("chat-saved", [640., 620.], None, &[]),
    ];
    for (name, size, foot, presses) in scenes {
        let shot = Shot {
            name,
            size,
            scale: 1.5,
            phone: false,
        };
        studio.press(shot, presses, |ctx| {
            let colors = theme::palette(&ctx.style().visuals);
            CentralPanel::default()
                .frame(
                    Frame::NONE
                        .fill(colors.surface)
                        .inner_margin(Margin::symmetric(15, 14)),
                )
                .show(ctx, |ui| {
                    Words::Small.show(ui, DESKTOP, "Working · Claude Code · Updated 2m ago");
                    chat_band(ui);
                    chat(ui, foot, false);
                });
        });
    }
    let shot = Shot {
        name: "task-page-design",
        size: [802., 813.],
        scale: 1.,
        phone: false,
    };
    studio.shot(shot, |ctx| {
        let colors = theme::palette(&ctx.style().visuals);
        let pane = CentralPanel::default().frame(Frame::NONE.fill(colors.surface));
        pane.show(ctx, design);
    });
    let shot = Shot {
        name: "task-start",
        size: [620., 420.],
        scale: 1.5,
        phone: false,
    };
    studio.shot(shot, |ctx| {
        let colors = theme::palette(&ctx.style().visuals);
        let pane = CentralPanel::default().frame(Frame::NONE.fill(colors.surface));
        pane.show(ctx, |ui| {
            StartPane {
                listed: Listed::Tasks,
                title: "What would you like to do?",
                text: "Keep a task here or start one with an agent.",
                action: Some("Start with an agent"),
            }
            .show(ui);
        });
        let page = ctx.content_rect();
        toast(
            ctx,
            Id::new("message"),
            page,
            "Task marked as done",
            Some("Undo"),
        );
    });
    let shot = Shot {
        name: "task-start-problem",
        size: [380., 420.],
        scale: 1.5,
        phone: false,
    };
    studio.shot(shot, |ctx| {
        let colors = theme::palette(&ctx.style().visuals);
        let pane = CentralPanel::default().frame(Frame::NONE.fill(colors.surface));
        pane.show(ctx, |ui| {
            StartPane {
                listed: Listed::Agents,
                title: "Choose an agent session",
                text: "Select a session to open its conversation.",
                action: None,
            }
            .show(ui);
        });
        let page = ctx.content_rect();
        let text = "The change was not confirmed. Check Tasks before retrying.";
        toast(ctx, Id::new("message"), page, text, Some("Dismiss"));
    });
    for (name, size, foot) in [
        ("task-page", [1000., 1400.], Foot::Working),
        ("task-page-end", [1000., 700.], Foot::Queue),
        ("task-page-middle", [600., 1400.], Foot::Reply),
        ("task-page-narrow", [400., 1400.], Foot::Question),
        ("task-page-narrow-end", [400., 640.], Foot::Queue),
    ] {
        let shot = Shot {
            name,
            size,
            scale: 1.5,
            phone: false,
        };
        studio.shot(shot, |ctx| {
            let colors = theme::palette(&ctx.style().visuals);
            CentralPanel::default()
                .frame(Frame::NONE.fill(colors.surface))
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    TaskToolbar {
                        title: NAME,
                        alone: size[0] < 500.,
                        account: Some(WHO),
                        terminal: None,
                        opens_agent: true,
                        reads: Some(true),
                        done: false,
                        can_mark: true,
                        pager: Some(TaskPager {
                            position: 2,
                            count: 7,
                        }),
                    }
                    .show(ui);
                    chat(ui, Some(foot), true);
                });
        });
    }
}

/// The words of `docs/prototype/examples/tasks-list.png`, at its size.
fn design(ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 0.;
    let bar = TaskToolbar {
        title: "Plan the team dinner",
        alone: false,
        account: Some(("Work laptop", "Codex \u{b7} Personal")),
        terminal: None,
        opens_agent: true,
        reads: Some(true),
        done: false,
        can_mark: true,
        pager: Some(TaskPager {
            position: 1,
            count: 5,
        }),
    };
    bar.show(ui);
    let id = Id::new("design-chat");
    let dock = ReplyDock::new(ui, id, 60.);
    let talk = Talk::new(ui, id, true, true, 1);
    talk.show(ui, &dock, Earlier::Complete, |ui, talk| {
        if let Some(page) = talk.page() {
            let intro = TaskIntro {
                title: "Plan the team dinner",
                brief: Some("Find a private room for 14 people near the office next Friday."),
                status: TaskStatus::Ready,
                age: Some("3m"),
                note: None,
                account: None,
            };
            talk.part(ui, |ui| intro.show(ui, page, |_| ()));
        }
        let steps = ChatSteps {
            reads: 3,
            ..ChatSteps::default()
        };
        let meta = |steps| ChatMeta {
            steps,
            ..ChatMeta::saved(1, true)
        };
        let said = |text, meta| Said {
            text,
            meta,
            pictures: false,
        };
        let rooms = "Juniper, Linden and Alba have private rooms available on Friday.";
        talk.agent(ui, 1, said(rooms, meta(steps)), |_| {});
        let ask = "Can we stay under \u{20ac}60 per person?";
        let taken = meta(ChatSteps::default());
        talk.person(ui, 2, said(ask, taken), Ticks::Taken, |_| {});
        let answer = "Yes. **Juniper** is **\u{20ac}52 per person**. Dinner for 14 is \u{20ac}728, \
            leaving \u{20ac}112 for drinks.\n\n- 5-minute walk from the office\n\
            - Private room at 7 pm, no extra fee\n- Vegetarian options included\n\n\
            I haven\u{2019}t booked anything yet.";
        talk.agent(ui, 3, said(answer, taken), |_| {});
        talk.part(ui, |ui| {
            review_actions(ui, |ui| ReviewAction::Complete.button(ui, DESKTOP, true));
        });
    });
    dock.show(ui, |ui| {
        chat_foot(ui, true, |ui| reply_box(ui, Foot::Reply, true, false));
    });
}

const NAME: &str = "Repair the export of invoices and of the monthly report";
const WHO: (&str, &str) = ("Studio Laptop", "Claude Code · Work");

fn heading(ui: &mut Ui, page: TaskPage) {
    let intro = TaskIntro {
        title: NAME,
        brief: Some("The invoice export skips the last row. Add a test for it."),
        status: TaskStatus::Working,
        age: Some("5m"),
        note: None,
        account: (page != TaskPage::Wide).then_some(WHO),
    };
    intro.show(ui, page, |ui| {
        ToolbarIcon::Edit.show(ui, DESKTOP, false, "Edit task");
    });
}

fn chat(ui: &mut Ui, foot: Option<Foot>, review: bool) {
    let id = Id::new("preview-chat");
    let dock = ReplyDock::new(ui, id, 60.);
    let talk = Talk::new(ui, id, review, foot.is_some(), 3);
    talk.show(ui, &dock, Earlier::Offered, |ui, talk| {
        if let Some(page) = talk.page() {
            talk.part(ui, |ui| heading(ui, page));
        }
        thread(ui, talk, foot);
    });
    dock.show(ui, |ui| {
        chat_foot(ui, review, |ui| {
            if let Some(foot) = foot {
                over_the_foot(ui, foot, review);
            }
        });
    });
}

const LONG: &str = "Please also look at the export of the monthly report. It has the same page size \
    and nobody noticed that the last page was empty until the end of the month, when the totals did \
    not match the ones in the ledger. The report has a page for each day. The last one is empty \
    whenever the number of rows can be divided by the page size. Keep the old file names, because \
    another program reads them every night at two.\n\nThe tests for it are in the same folder.";

const ANSWER: &str = "The export stops one row early because `limit` counts the header.\n\n\
    1. `export.rs` reads **pages of 500 rows** and drops the last one when it is full.\n\
    2. The test only covered 12 rows, so it never reached a second page.\n\n\
    ```rust\nlet last = rows.len().div_ceil(PAGE);\n```\n\nI changed both and all tests pass.";

fn thread(ui: &mut Ui, talk: &mut Talk<'static>, foot: Option<Foot>) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let now = now.as_millis() as u64;
    let day = 24 * 60 * MINUTE;
    let taken = |ago| ChatMeta::saved(now - ago, true);
    let answer = |ago, steps| ChatMeta {
        steps,
        ..ChatMeta::saved(now - ago, false)
    };
    let said = |text, meta| Said {
        text,
        meta,
        pictures: false,
    };
    talk.earlier(ui);
    let first = "Fix it: the invoice export skips the last row. Add a test.";
    talk.person(
        ui,
        1,
        said(first, taken(day + 40 * MINUTE)),
        Ticks::Taken,
        |_| {},
    );
    let work = ChatSteps {
        commands: 3,
        reads: 5,
        changes: 2,
        ..ChatSteps::default()
    };
    talk.agent(ui, 2, said(ANSWER, answer(day + 32 * MINUTE, work)), |_| {});
    let quoted = "Replying to “The test only covered 12 rows, so it never reached a second \
        page.”\n\nCan the test use the real page size?";
    talk.person(
        ui,
        3,
        said(quoted, taken(20 * MINUTE)),
        Ticks::Taken,
        |_| {},
    );
    let short = "Yes. It writes 501 rows now, so it needs a second page.";
    talk.agent(
        ui,
        4,
        said(short, answer(18 * MINUTE, ChatSteps::default())),
        |_| {},
    );
    let pictures = Said {
        pictures: true,
        ..said(LONG, taken(9 * MINUTE))
    };
    talk.person(ui, 5, pictures, Ticks::Taken, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6., 6.);
            for name in ["report-page-31.png", "ledger.png"] {
                FileTag {
                    name,
                    draft: false,
                    copy: false,
                }
                .show(ui);
            }
        });
    });
    let running = ChatMeta {
        steps: ChatSteps {
            reads: 2,
            commands: 1,
            ..ChatSteps::default()
        },
        ..ChatMeta::default()
    };
    match foot {
        Some(Foot::Reply) => {
            talk.agent(ui, 6, said(short, answer(6 * MINUTE, work)), |_| {});
            let late = "Then send me the list of files that changed.";
            talk.person(
                ui,
                7,
                said(late, ChatMeta::default()),
                Ticks::Unconfirmed,
                |ui| {
                    unconfirmed_note(ui, true, true);
                },
            );
        }
        Some(_) => {
            talk.agent(ui, 6, said("", running), |_| {});
            talk.progress(ui, true, Some("Running the tests"), false);
        }
        None => {
            talk.agent(ui, 6, said(short, answer(6 * MINUTE, work)), |_| {});
        }
    }
}

fn over_the_foot(ui: &mut Ui, foot: Foot, review: bool) {
    if foot == Foot::Question {
        let text = terminal_need("Claude Code", TerminalNeed::Approval, true);
        TerminalQuestion {
            text: &text,
            opens: Some("Open agent"),
            queue: Some(false),
            stop: Some(false),
            ..TerminalQuestion::default()
        }
        .show(ui, DESKTOP);
        return;
    }
    let waiting = [
        "Then run the slow tests too, and tell me which ones took more than a minute.",
        "Write the change into the notes for this week",
    ];
    if matches!(foot, Foot::Queue | Foot::Paused) {
        let paused = foot == Foot::Paused;
        let rows = waiting.iter().enumerate();
        MessageQueue {
            name: "Claude Code",
            taken: Vec::new(),
            held: rows
                .map(|(id, text)| Waiting {
                    id: id as u64,
                    text,
                    pictures: id,
                })
                .collect(),
            paused,
            note: None,
            release: Some(if paused {
                QueueAction::Send
            } else {
                QueueAction::Interrupt
            }),
            busy: None,
            editable: true,
            removable: true,
            clearable: true,
        }
        .show(ui, DESKTOP);
    }
    let field = Id::new("preview-reply");
    let mut quote = (foot == Foot::Reply)
        .then(|| Quote::from_visible_text("It writes 501 rows now, so it needs a second page."))
        .flatten();
    reply_quote(ui, field, &mut quote);
    reply_box(ui, foot, review, true);
}

fn reply_box(ui: &mut Ui, foot: Foot, review: bool, files: bool) {
    let field = Id::new("preview-reply");
    let working = foot != Foot::Reply && foot != Foot::Paused;
    let mut draft = match foot {
        Foot::Interrupt => "Look at the monthly report first".to_owned(),
        _ => String::new(),
    };
    ReplyBox {
        agent: "Claude Code",
        can_attach: true,
        attached: false,
        can_send: true,
        waits: false,
        turn: working.then_some(Turn {
            stopping: false,
            interrupts: true,
        }),
        task: review,
        talk: Some(TalkKey {
            key: "F9",
            hold: true,
            listening: false,
            ready: true,
        }),
    }
    .show(ui, DESKTOP, field, &mut draft, |ui| {
        if files && foot == Foot::Reply {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(10., 10.);
                for name in [
                    "screenshot.png",
                    "a-rather-long-name-of-a-picture-from-a-phone.jpg",
                ] {
                    FileTag {
                        name,
                        draft: true,
                        copy: false,
                    }
                    .show(ui);
                }
            });
        }
    });
}
