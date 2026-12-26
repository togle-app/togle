//! What an agent may do without asking again: one command, or everything in
//! its session.
use super::editor::{Agent, note, source};
use crate::{
    pages::{route::warning, tree::form::Fields},
    ui::{AgentMark, Symbol, sight},
    view::*,
};
use egui::{Context, Id};
use taffy::prelude::AlignItems;
use togle_session::whole;

/// A command that an agent waits with until someone decides.
pub struct Command {
    /// The session and the number of its request. Another request has to be
    /// read again.
    pub request: (u64, u64),
    /// Its detail names the program, the computer and the account.
    pub agent: Agent,
    /// The computer that runs the command.
    pub computer: String,
    pub folder: String,
    pub command: String,
    /// It changes files and runs nothing. `command` names one in each line.
    pub edits: bool,
    /// What the agent says about it.
    pub title: String,
    pub about: String,
    /// What sets it apart from an ordinary command, in plain words.
    pub note: Option<String>,
    /// What it could do that nobody expects.
    pub warning: Option<String>,
    /// It holds signs that nobody sees. The dialog says so and names each one.
    pub hides: bool,
    /// What this request can be answered with from here.
    pub approve: bool,
    pub deny: bool,
    /// The computer was told and has not answered yet.
    pub waits: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandAction {
    Approve,
    Deny,
    Close,
}

pub fn id() -> Id {
    Id::new("team-command")
}

impl Command {
    /// Stands for exactly what the dialog says about this request.
    fn text(&self) -> Id {
        id().with((
            self.request,
            [&self.folder, &self.command, &self.title, &self.about],
            [&self.note, &self.warning],
            [self.edits, self.hides],
        ))
    }
}

/// `<CommandReview>`. `read` is whether someone could read all of it.
pub fn dialog<'a>(form: Fields, page: &Command, read: bool) -> Dialog<'a, CommandAction> {
    let p = form.p;
    let code = |words: &str| code(&whole::shown(words), 19.5).ink(p.ink).selectable();
    let (title, what, then) = match page.edits {
        true => ("Review changes", "Files", "the agent changes these files"),
        false => ("Review command", "Full command", "the command runs"),
    };
    let place = form.review().kids([
        form.quiet("Project folder"),
        code(&page.folder),
        form.quiet(what).mt(12.),
        code(&page.command),
    ]);
    let says = !page.title.is_empty() || !page.about.is_empty();
    let first = format!(
        "Only the first decision counts. If you approve it, {then} on {} right away.",
        page.computer
    );
    let rows = form
        .rows()
        .kids([source(form, &page.agent, 32.), place])
        .maybe(
            page.note
                .as_ref()
                .map(|words| para(whole::shown_words(words))),
        )
        .kid_if(says, || {
            block()
                .kid_if(!page.title.is_empty(), || h3(p, &page.title))
                .kid_if(!page.about.is_empty(), || {
                    para(whole::shown_words(&page.about))
                })
        })
        .kid_if(page.hides, || warning(p, whole::HIDES))
        .maybe(page.warning.as_ref().map(|words| warning(p, words)))
        .kid(note(p, &first).gap(7.));
    Dialog {
        title: title.to_owned(),
        width: 478.,
        body: rows,
        footer: vec![
            btn(p, Look::Plain, "Deny")
                .disabled(page.waits || !page.deny)
                .on(CommandAction::Deny),
            btn_with(p, Look::Primary, Symbol::Check, "Approve once")
                .disabled(page.waits || !page.approve || !read)
                .on(CommandAction::Approve),
        ],
        close: CommandAction::Close,
    }
}

/// `code` in lines of this height. The font of the app is wider than the one
/// that a browser takes for it, so the letters are smaller.
fn code<'a, A>(words: &str, height: f32) -> El<'a, A> {
    text(words).face(Face::Mono).px(12.).line(height / 12.)
}

/// Shows the dialog and returns what someone did in it.
pub fn show(ctx: &Context, page: &Command) -> Vec<CommandAction> {
    let form = Fields::new(ctx);
    let text = page.text();
    let read = sight::was_read(ctx, text);
    dialog_as(
        ctx,
        id(),
        form.narrow,
        dialog(form, page, read),
        follows(text),
    )
    .actions
}

/// A dialog that follows whether someone read it.
fn follows(text: Id) -> Form {
    Form {
        reads: Some(text),
        ..Form::default()
    }
}

/// A command that waits while someone reads what YOLO allows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Included {
    pub request: u64,
    /// It changes files and runs nothing.
    pub edits: bool,
    /// The command, or the files that would change.
    pub command: String,
    /// Where it runs, if that is another folder, what sets it apart and what
    /// it does.
    pub about: Vec<String>,
}

/// What someone should know before an agent stops to ask.
#[derive(Clone, Default)]
pub struct Yolo {
    pub session: u64,
    /// The computer and the account.
    pub place: String,
    pub title: String,
    pub mark: Option<AgentMark>,
    /// The program and its profile.
    pub agent: String,
    pub folder: String,
    /// Claude Code also asks before it calls a connector.
    pub claude: bool,
    /// Every command that waits now. YOLO approves them at once.
    pub pending: Vec<Included>,
    /// The computer on which a request still waits for a person.
    pub decides: Option<String>,
    /// It ends when someone leaves the terminal.
    pub ends: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum YoloAction {
    Enable,
    Close,
}

impl Yolo {
    /// Stands for exactly what the dialog says about this session. Another
    /// command that waits has to be read too.
    fn text(&self) -> Id {
        Id::new("session-yolo-text").with((
            self.session,
            [&self.place, &self.title, &self.agent, &self.folder],
            &self.pending,
            &self.decides,
        ))
    }
}

/// `<SessionPermission>`. `read` is whether someone could read all of it.
pub fn yolo<'a>(form: Fields, page: &Yolo, read: bool) -> Dialog<'a, YoloAction> {
    let p = form.p;
    let bold = |words: &str| text(words).ink(p.ink).weight(610);
    let review = |kids: Vec<El<'a, YoloAction>>| {
        form.review()
            .kid(col().align(AlignItems::STRETCH).gap(6.).kids(kids))
    };
    let agent = inline()
        .maybe(page.mark.map(|mark| tool_mark(p, mark, 16.)))
        .kid(text(&page.agent));
    let mut about = vec![form.quiet(&page.place), bold(&page.title), agent];
    if !page.folder.is_empty() {
        about.push(form.quiet(&page.folder));
    }
    let warned = block()
        .fill(p.bad_bg)
        .ink(p.bad)
        .radius(12.)
        .pad((12., 14.))
        .kids([
            row().kids([icon(Symbol::Shield, 17.), bold("Automatic approvals")]),
            text(format!(
                "Togle will approve eligible {} in this session, including requests already waiting. Later commands run without being shown to you first. They can change files.",
                if page.claude {
                    "commands, file access and Claude Code connector calls"
                } else {
                    "commands and file access"
                }
            ))
            .px(13.)
            .line(1.55)
            .mt(6.),
        ]);
    let waits = page.pending.iter().map(|one| {
        let shown = whole::shown(&one.command);
        let kind = if one.edits {
            "Pending file changes included"
        } else {
            "Pending command included"
        };
        let mut kids = vec![bold(kind), code(&shown, 20.28)];
        let about = one.about.iter().filter(|words| !words.is_empty());
        kids.extend(about.map(|words| form.quiet(whole::shown_words(words))));
        review(kids)
    });
    let decides = page.decides.as_ref().map(|computer| {
        warning(
            p,
            format!("The pending request still needs a decision on {computer}."),
        )
    });
    let ends = if page.ends {
        "YOLO ends when you leave this terminal or lose access."
    } else {
        "YOLO stays on for this session until you switch it off or the agent stops."
    };
    let rows = form
        .rows()
        .kids([review(about), warned])
        .kids(waits)
        .maybe(decides)
        .kid(para(
            "Sign-ins, questions and folder trust prompts still need you.",
        ))
        .kid(small(p, format!("{ends} Choose YOLO on to turn it off.")));
    Dialog {
        title: "Enable YOLO for this session?".to_owned(),
        width: 478.,
        body: rows,
        footer: vec![
            btn(p, Look::Plain, "Cancel")
                .id("yolo-cancel")
                .on(YoloAction::Close),
            btn(p, Look::Danger, "Enable YOLO")
                .disabled(!read)
                .on(YoloAction::Enable),
        ],
        close: YoloAction::Close,
    }
}

/// Asks before the agent of this session stops to ask. The focus is on
/// "Cancel".
pub fn ask_yolo(ctx: &Context, page: &Yolo) -> Option<YoloAction> {
    let form = Fields::new(ctx);
    let id = Id::new("session-yolo");
    let text = page.text();
    let read = sight::was_read(ctx, text);
    let seen = dialog_as(ctx, id, form.narrow, yolo(form, page, read), follows(text));
    if let Some(cancel) = seen.answer("yolo-cancel") {
        starts_in(ctx, id, cancel.id);
    }
    seen.actions.first().copied()
}

/// Says why YOLO can't be switched on from here. True when it was read.
pub fn no_yolo(ctx: &Context, reason: &str) -> bool {
    let form = Fields::new(ctx);
    let page = Dialog {
        title: "YOLO mode".to_owned(),
        width: 478.,
        body: block().kid(para(reason)),
        footer: vec![btn(form.p, Look::Soft, "Done").on(())],
        close: (),
    };
    let seen = crate::view::dialog(ctx, Id::new("session-yolo"), form.narrow, page);
    !seen.actions.is_empty()
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::ui::{Density, probe::Probe};
    use egui::Key;

    fn command(hides: bool) -> Command {
        let sign = if hides { "\u{202e}" } else { "" };
        Command {
            request: (3, 7),
            agent: Agent {
                mark: AgentMark::of("claude", "Claude Code"),
                title: "Release notes".into(),
                detail: "Claude Code · Studio PC".into(),
            },
            computer: "Studio PC".into(),
            folder: "/work/shop".into(),
            command: format!("rm a{sign}txt.exe"),
            edits: false,
            title: String::new(),
            about: format!("It is safe.{sign}"),
            note: None,
            warning: None,
            hides,
            approve: true,
            deny: true,
            waits: false,
        }
    }

    #[test]
    fn a_person_reads_every_hidden_sign_and_can_still_decide() {
        for (hides, runs, about) in [
            (false, "rm atxt.exe", "It is safe."),
            (
                true,
                "rm a[U+202E right-to-left override]txt.exe",
                "It is safe.[U+202E right-to-left override]",
            ),
        ] {
            for (label, action) in [
                ("Approve once", CommandAction::Approve),
                ("Deny", CommandAction::Deny),
            ] {
                let page = command(hides);
                let mut done = Vec::new();
                let mut probe = Probe::new(Density::Desktop);
                probe.show(|ui| done.extend(show(ui.ctx(), &page)));
                let texts = probe.texts();
                for words in [runs, about] {
                    assert!(texts.iter().any(|text| text == words), "{texts:?}");
                }
                assert_eq!(probe.says(whole::HIDES), hides);
                assert!(done.is_empty());
                probe.press(label, |ui| done.extend(show(ui.ctx(), &page)));
                assert_eq!(done, [action]);
            }
        }
    }

    #[test]
    fn a_change_of_files_is_not_called_a_command() {
        let page = Command {
            command: "src/a.rs\nsrc/b.rs".into(),
            edits: true,
            ..command(false)
        };
        let mut probe = Probe::new(Density::Desktop);
        probe.show(|ui| {
            show(ui.ctx(), &page);
        });
        let texts = probe.texts();
        assert!(probe.says("Review changes") && probe.says("src/b.rs"));
        assert!(probe.says("the agent changes these files on Studio PC"));
        assert!(!texts.iter().any(|text| text.contains("command")));
    }

    #[test]
    fn a_long_command_waits_until_someone_saw_its_end() {
        let mut page = command(false);
        // The window of a probe is 4,000 points high.
        page.command = "cargo test --workspace\n".repeat(400);
        page.note = Some("Runs outside Claude’s sandbox.".into());
        let mut probe = Probe::new(Density::Desktop);
        let mut done = Vec::new();
        probe.show(|ui| done.extend(show(ui.ctx(), &page)));
        assert!(probe.offers(sight::MORE), "{:?}", probe.texts());
        assert!(!probe.offers("Approve once"));
        // A no needs no reading.
        assert!(probe.offers("Deny"));
        // Nothing else takes these keys while the dialog is open.
        probe.key(Key::PageDown, |ui| done.extend(show(ui.ctx(), &page)));
        assert!(!probe.offers("Approve once"));
        probe.key(Key::End, |ui| done.extend(show(ui.ctx(), &page)));
        assert!(!probe.offers(sight::MORE) && probe.offers("Approve once"));
        assert!(probe.says("Runs outside Claude’s sandbox."));
        // The next request says the same, and someone reads it again.
        page.request.1 += 1;
        probe.show(|ui| done.extend(show(ui.ctx(), &page)));
        assert!(probe.offers(sight::MORE) && !probe.offers("Approve once"));
        // A screen reader pages through it.
        for _ in 0..12 {
            if probe.offers(sight::MORE) {
                probe.press(sight::MORE, |ui| done.extend(show(ui.ctx(), &page)));
            }
        }
        assert!(done.is_empty());
        probe.press("Approve once", |ui| done.extend(show(ui.ctx(), &page)));
        assert_eq!(done, [CommandAction::Approve]);
    }

    #[test]
    fn yolo_lists_every_command_and_waits_until_someone_saw_a_new_one() {
        let ask = |request: u64, command: &str| Included {
            request,
            command: command.into(),
            ..Included::default()
        };
        let mut page = asked(vec![ask(1, "cargo test"), ask(2, "git diff")]);
        let mut done = Vec::new();
        let mut probe = Probe::new(Density::Desktop);
        probe.show(|ui| done.extend(ask_yolo(ui.ctx(), &page)));
        assert!(probe.says("cargo test") && probe.says("git diff"));
        assert!(probe.offers("Enable YOLO"));
        // Another one arrives, and the dialog doesn't show all of it.
        page.pending.push(ask(3, &"rm -rf build\n".repeat(400)));
        probe.press("Enable YOLO", |ui| done.extend(ask_yolo(ui.ctx(), &page)));
        assert!(done.is_empty(), "Nobody read the last command.");
        assert!(probe.offers(sight::MORE), "{:?}", probe.texts());
        assert!(!probe.offers("Enable YOLO"));
        assert!(probe.offers("Cancel"));
        probe.key(Key::End, |ui| done.extend(ask_yolo(ui.ctx(), &page)));
        assert!(probe.offers("Enable YOLO"));
        // The last one asks for something else now.
        page.pending[2].command.push_str("rm -rf /");
        probe.show(|ui| done.extend(ask_yolo(ui.ctx(), &page)));
        assert!(!probe.offers("Enable YOLO"));
        probe.key(Key::End, |ui| done.extend(ask_yolo(ui.ctx(), &page)));
        probe.press("Enable YOLO", |ui| done.extend(ask_yolo(ui.ctx(), &page)));
        assert_eq!(done, [YoloAction::Enable]);
    }

    fn asked(pending: Vec<Included>) -> Yolo {
        Yolo {
            session: 3,
            place: "This computer".into(),
            title: "Release notes".into(),
            mark: None,
            agent: "Codex · Work".into(),
            folder: "/work/shop".into(),
            pending,
            ..Yolo::default()
        }
    }

    #[test]
    fn yolo_says_that_later_commands_do_not_show() {
        let page = asked(vec![Included {
            request: 1,
            edits: false,
            command: "ls\u{200b}".into(),
            about: vec!["Runs in the background.".into()],
        }]);
        let mut probe = Probe::new(Density::Desktop);
        probe.show(|ui| {
            ask_yolo(ui.ctx(), &page);
        });
        assert!(probe.says("Later commands run without being shown to you first."));
        assert!(probe.says("ls[U+200B zero width space]"));
        assert!(probe.says("Runs in the background."));
    }
}
