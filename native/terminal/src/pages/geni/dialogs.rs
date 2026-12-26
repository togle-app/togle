//! The dialogs over the panel: the list of the commands, a new skill, a
//! preference, and a few words about something that is not here.
use crate::{
    theme::{Palette, palette},
    ui::Symbol,
    view::*,
};
use egui::{Align, Context, Id, Key, Modifiers};
use taffy::prelude::{AlignItems, JustifyContent};

/// A command that someone can put into the box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandRow {
    /// Without the slash.
    pub name: String,
    pub title: String,
}

/// The list of the commands and the saved skills.
pub struct Guide<'a> {
    pub query: &'a mut String,
    /// What someone sent is no command.
    pub wrong: bool,
    pub rows: &'a [CommandRow],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuideAction {
    /// Puts it into the box, by its place in the list.
    Choose(usize),
    Close,
}

/// Which of the commands fit these words, by their places.
pub fn find(rows: &[CommandRow], query: &str) -> Vec<usize> {
    let query = query.trim().trim_start_matches('/').to_lowercase();
    let fits = |row: &CommandRow| {
        let words = format!("{} {}", row.name, row.title);
        words.to_lowercase().contains(&query)
    };
    (0..rows.len()).filter(|&at| fits(&rows[at])).collect()
}

/// Shows the list. Enter takes the first command that fits.
pub fn guide(ctx: &Context, narrow: bool, page: Guide<'_>) -> Seen<GuideAction> {
    let p = palette(&ctx.style().visuals);
    let id = Id::new("geni-commands");
    let field = id.with("query");
    let found = find(page.rows, page.query);
    let searching = !page.query.trim().is_empty();
    let focused = ctx.memory(|memory| memory.has_focus(field));
    let enter = || ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
    let taken = searching && focused && enter();
    let first = found.first().copied().filter(|_| taken);
    let rows = found.iter().map(|&at| {
        let row = &page.rows[at];
        press(p)
            .wide()
            .no_shrink()
            .justify(JustifyContent::FLEX_START)
            .text_align(Align::Min)
            .gap(13.)
            .pad((11., 12.))
            .radius(9.)
            .px(14.)
            .kids([
                strong(p, format!("/{}", row.name)).nowrap().no_shrink(),
                text(&row.title).min_w(0.).grow(),
                icon(Symbol::Right, 14.),
            ])
            .label(format!("/{} {}", row.name, row.title))
            .on(GuideAction::Choose(at))
    });
    let hint = "Search commands and skills";
    let search = row()
        .gap(8.)
        .pad((8., 12.))
        .mb(10.)
        .radius(8.)
        .fill(p.field)
        .ink(p.muted)
        .border(1., if focused { p.accent } else { p.border })
        .kids([
            icon(Symbol::Search, 17.),
            row().h(24.).grow().kid(input_in(
                p,
                p.ink,
                field,
                "Find a Geni command",
                page.query,
                hint,
                13.,
            )),
        ]);
    let list = col()
        .id("commands")
        .align(AlignItems::STRETCH)
        .max_h((ctx.content_rect().height() * 0.51).min(435.))
        .scroll()
        .kids(rows)
        .kid_if(found.is_empty(), || para("No matching commands or skills."));
    let wrong = "That command or option is unavailable. Choose a command to prepare a new request.";
    let note = "Choosing a command fills the message box. Review it before sending.";
    let shown = Dialog {
        title: "Geni commands".to_owned(),
        width: 555.,
        body: block()
            .kid_if(page.wrong, || warn(p, wrong))
            .kids([search, list, small(p, note)]),
        footer: Vec::new(),
        close: GuideAction::Close,
    };
    let form = Form {
        pad: (!narrow).then_some(14.),
        start: Some(field),
        ..Form::default()
    };
    let mut seen = dialog_as(ctx, id, narrow, shown, form);
    seen.actions.extend(first.map(GuideAction::Choose));
    seen
}

/// `.warning`.
fn warn<'a, A>(p: &'static Palette, words: &str) -> El<'a, A> {
    crate::pages::route::warning(p, words.to_owned())
}

/// What someone did in a form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormAction {
    Save,
    Close,
}

/// Where a form stands.
#[derive(Default)]
pub struct Standing {
    /// Why it can't be saved as it is.
    pub problem: Option<String>,
    /// Why the last try failed. It can be tried again.
    pub failed: Option<String>,
}

/// A new instruction that someone can use again.
pub struct SkillForm<'a> {
    /// The computer that keeps it.
    pub host: &'a str,
    pub name: &'a mut String,
    pub request: &'a mut String,
    pub standing: Standing,
}

/// Something that Geni remembers for its answers.
pub struct PreferenceForm<'a> {
    pub host: &'a str,
    pub text: &'a mut String,
    pub areas: &'a [&'a str],
    pub area: usize,
    pub limit: usize,
    /// How many there are, and how many fit. None until the computer said it.
    pub saved: Option<(usize, usize)>,
    pub standing: Standing,
}

const GRANTS: &str = "Saving this grants no permissions and starts no work. Leave account codes and credentials out of your text.";

/// Shows the form of a skill.
pub fn skill_form(ctx: &Context, narrow: bool, page: SkillForm<'_>) -> Seen<FormAction> {
    let p = palette(&ctx.style().visuals);
    let id = Id::new("geni-skill");
    let (name, request) = (id.with("name"), id.with("request"));
    let has = |field| ctx.memory(|memory| memory.has_focus(field));
    let shortcut = entry(
        p,
        Entry {
            id: name,
            name: "Shortcut".to_owned(),
            hint: "progress".to_owned(),
            text: page.name,
            size: 14.,
            ink: p.body,
            lines: false,
            secret: false,
            limit: 32,
        },
    );
    let parts = vec![
        small(p, format!("{} · An instruction you can reuse", page.host)),
        titled(p, "Shortcut", boxed(p, has(name), 42.72, shortcut), None),
        titled(
            p,
            "Request",
            words(p, has(request), request, "Request", page.request, 4_000),
            Some("Use {input} for text that follows the shortcut."),
        ),
    ];
    let form = Shape {
        title: "Create skill",
        save: "Save skill",
        start: name,
    };
    show_form(ctx, id, narrow, form, parts, page.standing)
}

/// Shows the form of a preference. The list of the areas opens at the key
/// "area".
pub fn preference_form(ctx: &Context, narrow: bool, page: PreferenceForm<'_>) -> Seen<FormAction> {
    let p = palette(&ctx.style().visuals);
    let id = Id::new("geni-preference");
    let field = id.with("text");
    let focused = ctx.memory(|memory| memory.has_focus(field));
    let area = page.areas.get(page.area).copied().unwrap_or_default();
    let length = page.text.encode_utf16().count();
    let mut help = format!("{length} / {} characters", page.limit);
    if let Some((saved, most)) = page.saved {
        help.push_str(&format!(" · {saved} of {most} saved"));
    }
    let limit = page.limit;
    let parts = vec![
        small(
            p,
            format!("{} · A preference for future replies", page.host),
        ),
        titled(
            p,
            "Apply to",
            select(p, "Apply to", area, 14.).id("area"),
            None,
        ),
        titled(
            p,
            "Preference",
            words(p, focused, field, "Preference", page.text, limit),
            Some(&help),
        ),
    ];
    let form = Shape {
        title: "Review preference",
        save: "Save preference",
        start: field,
    };
    show_form(ctx, id, narrow, form, parts, page.standing)
}

struct Shape {
    title: &'static str,
    save: &'static str,
    /// The field that takes the keyboard.
    start: Id,
}

fn show_form<'a>(
    ctx: &Context,
    id: Id,
    narrow: bool,
    form: Shape,
    parts: Vec<El<'a, FormAction>>,
    standing: Standing,
) -> Seen<FormAction> {
    let p = palette(&ctx.style().visuals);
    let ready = standing.problem.is_none();
    let body = col()
        .gap(17.)
        .align(AlignItems::STRETCH)
        .kids(parts)
        .maybe(
            standing
                .problem
                .or(standing.failed)
                .map(|words| small(p, words)),
        )
        .kid(note_line(p, GRANTS));
    let shown = Dialog {
        title: form.title.to_owned(),
        width: 478.,
        body,
        footer: vec![
            btn(p, Look::Plain, "Cancel").on(FormAction::Close),
            btn(p, Look::Primary, form.save)
                .disabled(!ready)
                .on(FormAction::Save),
        ],
        close: FormAction::Close,
    };
    let start = Form {
        pad: None,
        start: Some(form.start),
        ..Form::default()
    };
    dialog_as(ctx, id, narrow, shown, start)
}

/// `.note`.
fn note_line<'a, A>(p: &Palette, words: impl Into<String>) -> El<'a, A> {
    text(words).px(12.5).line(1.5).ink(p.muted)
}

/// The box of a field in a form.
fn boxed<'a, A>(p: &'static Palette, focused: bool, height: f32, kid: El<'a, A>) -> El<'a, A> {
    let edge = if focused { p.accent } else { p.border };
    flex()
        .align(AlignItems::STRETCH)
        .h(height)
        .pad((10., 12.))
        .radius(9.)
        .fill(p.field)
        .border(1., edge)
        .kid(kid)
}

/// A field with room for three lines.
fn words<'a, A>(
    p: &'static Palette,
    focused: bool,
    id: Id,
    name: &str,
    value: &'a mut String,
    limit: usize,
) -> El<'a, A> {
    let field = Entry {
        id,
        name: name.to_owned(),
        hint: String::new(),
        text: value,
        size: 14.,
        ink: p.body,
        lines: true,
        secret: false,
        limit,
    };
    boxed(p, focused, 84.16, entry(p, field))
}

/// A few words about something that is not here, and what helps.
pub struct Info<'a> {
    pub title: &'a str,
    pub words: String,
    /// A quiet line below them.
    pub more: Option<String>,
    /// The button that helps.
    pub press: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InfoAction {
    Press,
    Close,
}

pub fn info(ctx: &Context, narrow: bool, page: Info<'_>) -> Seen<InfoAction> {
    let p = palette(&ctx.style().visuals);
    let body = col()
        .gap(17.)
        .align(AlignItems::STRETCH)
        .kid(para(page.words))
        .maybe(page.more.map(|words| note_line(p, words)));
    let press = page
        .press
        .map(|words| btn(p, Look::Soft, words).on(InfoAction::Press));
    let shown = Dialog {
        title: page.title.to_owned(),
        width: 478.,
        body,
        footer: press.into_iter().collect(),
        close: InfoAction::Close,
    };
    dialog(ctx, Id::new("geni-info"), narrow, shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, title: &str) -> CommandRow {
        CommandRow {
            name: name.into(),
            title: title.into(),
        }
    }

    #[test]
    fn a_text_finds_commands_by_their_names_and_titles() {
        let rows = [
            row("updates", "Filter sessions by project"),
            row("tasks", "Open Tasks"),
            row("progress", "/updates {input}"),
        ];
        assert_eq!(find(&rows, ""), [0, 1, 2]);
        assert_eq!(find(&rows, " /UPD"), [0, 2]);
        assert_eq!(find(&rows, "open"), [1]);
        assert!(find(&rows, "nothing like it").is_empty());
    }
}
