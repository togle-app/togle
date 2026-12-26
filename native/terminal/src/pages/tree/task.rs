//! Adds a task, with an agent on it when someone wants one at once. The page
//! shows it over the window, and the box that opens over any app has the same
//! fields in a window of its own.
use super::form::*;
use crate::{
    pages::route::{note, warning},
    theme::Palette,
    ui::{AgentMark, Symbol},
    view::{Look, *},
};
use egui::{Context, Id};
use taffy::prelude::{AlignItems, JustifyContent};

/// Something that belongs to the task, such as a call. A press takes it away.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub symbol: Symbol,
    pub words: String,
    pub account: Option<String>,
    /// What the press that takes it away is called. Without it the task keeps
    /// the source.
    pub remove: Option<String>,
}

/// The task that an agent starts with, when it exists already.
#[derive(Clone, Debug, PartialEq)]
pub struct Review {
    /// Its computer and account.
    pub place: String,
    pub title: String,
    pub words: String,
}

/// The agent that runs already and takes the task.
#[derive(Clone, PartialEq)]
pub struct Master {
    pub mark: AgentMark,
    pub name: String,
    pub words: String,
}

impl Master {
    /// The agent of a session. That of a Geni session keeps the task for it.
    pub fn of(agent: &togle_session::AgentProfile, geni: bool) -> Self {
        let words = match geni {
            true => {
                "This task belongs to the Geni session. You review any messages to linked agents."
            }
            false => "This running agent will work on the task.",
        };
        Self {
            mark: AgentMark::from(agent.provider),
            name: format!("{} · {}", agent.provider.label(), agent.name),
            words: words.to_owned(),
        }
    }
}

/// What keeps the task from starting.
#[derive(Clone, Debug, PartialEq)]
pub struct Trouble {
    pub words: String,
    /// What a press can do about it.
    pub offer: Option<String>,
}

pub struct NewTask<'a> {
    pub title: &'static str,
    pub review: Option<Review>,
    pub name: &'a mut String,
    pub details: &'a mut String,
    /// The agent of an existing task gets more than the words of the task.
    pub asks: bool,
    /// Someone can add files and pictures.
    pub attach: bool,
    /// The names of the files that go with it.
    pub files: Vec<String>,
    pub sources: Vec<Source>,
    pub devices: Choices,
    /// No options, no list.
    pub accounts: Choices,
    pub any_account: bool,
    /// Where the task lives.
    pub home: String,
    /// Where the schedule that the name asks for runs, when the caller knows.
    pub runs: Option<String>,
    /// Who sees the task, when it can't start an agent.
    pub kept: Option<String>,
    /// Whether an agent starts on it at once.
    pub agent: bool,
    /// The form that follows asks which agent, so this one doesn't.
    pub later: bool,
    /// Why that cannot change.
    pub fixed: Option<String>,
    /// The agents that run already, after "New group".
    pub groups: Choices,
    /// What the chosen one of them is called.
    pub group: Option<String>,
    pub master: Option<Master>,
    pub folder: &'a mut String,
    /// The computer chose the folder, so nobody can change it here.
    pub settled: bool,
    /// The whole path of the folder.
    pub path: String,
    /// The folders to choose from, and what else the list offers.
    pub folders: Choices,
    /// The group in the list of sessions that the agent goes to.
    pub shelves: Choices,
    pub agents: Choices,
    pub mark: Option<AgentMark>,
    pub notes: Vec<String>,
    pub trouble: Option<Trouble>,
    /// Words of the page that opened it stay in the box until someone clears it.
    pub clear: bool,
    pub ready: bool,
    pub waits: bool,
    /// What the button says.
    pub verb: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TaskAction {
    AddFiles,
    /// Takes one of the files away.
    File(usize),
    Source(usize),
    Device(Took),
    Account(Took),
    /// Turns the agent on or off.
    Agent,
    Group(Took),
    Folder(Took),
    Shelf(Took),
    Profile(Took),
    AddAgent,
    /// Does what the trouble offers.
    Repair,
    Clear,
    Start,
    /// The name asks for a time, and the caller can make a schedule of it.
    /// Only a caller that called [`scheduling`] gets it.
    Schedule,
    /// Opens or closes the details, or the session of the agent. [`show`]
    /// keeps them, so no caller has to.
    Details,
    Session,
    Close,
}

pub fn id() -> Id {
    Id::new("new-task")
}

/// Where the name is written.
pub fn name() -> Id {
    id().with("name")
}

/// Where the instructions are written.
pub fn details() -> Id {
    id().with("details")
}

/// Where the folder is written.
pub fn folder() -> Id {
    id().with("folder")
}

/// What is open below the name, and whether a time in it makes a schedule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Folded {
    pub details: bool,
    pub session: bool,
    pub schedules: bool,
}

/// Whether a name asks for a time, such as "Review builds every weekday at
/// 9 AM".
pub fn timed(name: &str) -> bool {
    togle_session::asks::is_timed_request(name)
}

/// The caller can make a schedule, so a name with a time asks for one. Call it
/// in every frame before [`show`].
pub fn scheduling(ctx: &Context) {
    let now = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| data.insert_temp(id().with("schedules"), now));
}

/// What someone opened. It starts closed with every new dialog.
fn folded(ctx: &Context) -> Folded {
    let now = ctx.cumulative_pass_nr();
    let seen: Option<u64> = ctx.data(|data| data.get_temp(id().with("seen")));
    ctx.data_mut(|data| {
        if seen.is_none_or(|last| now > last + 1) {
            data.remove_temp::<bool>(id().with("details-open"));
            data.remove_temp::<bool>(id().with("session-open"));
        }
        data.insert_temp(id().with("seen"), now);
        let open = |key| data.get_temp::<bool>(id().with(key)).unwrap_or_default();
        let details = open("details-open");
        let session = open("session-open");
        Folded {
            details,
            session,
            schedules: data.get_temp(id().with("schedules")) == Some(now),
        }
    })
}

fn flip(ctx: &Context, key: &str) {
    let key = id().with(key);
    ctx.data_mut(|data| {
        let open = data.get_temp::<bool>(key).unwrap_or_default();
        data.insert_temp(key, !open);
    });
    ctx.request_repaint();
}

/// `details > summary`: a quiet line that opens what stands below it.
pub(crate) fn summary<'a, A: Clone>(
    p: &'static Palette,
    words: String,
    open: bool,
    action: A,
) -> El<'a, A> {
    press(p)
        .gap(0.)
        .justify(JustifyContent::FLEX_START)
        .px(13.)
        .weight(440)
        .line(1.56)
        .ink(p.muted)
        .hover(|skin| {
            skin.ink(p.ink);
        })
        .label(&words)
        .selected(open)
        .kids([marker(open, 13., 1.56), text(words).ellipsis()])
        .on(action)
}

/// `.source-line`
fn source<'a>(form: Fields, index: usize, one: &Source) -> El<'a, TaskAction> {
    let p = form.p;
    flex()
        .align(AlignItems::CENTER)
        .gap(8.)
        .pad((10., 12.))
        .radius(9.)
        .fill(p.raised)
        .px(13.)
        .kids([
            icon(one.symbol, 17.),
            text(&one.words).ellipsis().tip(&one.words),
        ])
        .maybe(
            one.account
                .as_ref()
                .map(|name| badge(p, account_color(p, name), name)),
        )
        .maybe(one.remove.as_ref().map(|remove| {
            press(p)
                .m((-3., -4., -3., 0.))
                .to_end()
                .pad(3.)
                .ink(p.muted)
                .kid(icon(Symbol::SmallX, 14.))
                .label(remove)
                .tip(remove)
                .on(TaskAction::Source(index))
        }))
}

fn file<'a>(form: Fields, index: usize, name: &str) -> El<'a, TaskAction> {
    let p = form.p;
    let remove = format!("Remove {name}");
    flex()
        .align(AlignItems::CENTER)
        .gap(6.)
        .pad((4., 5., 4., 9.))
        .radius(7.)
        .border(1., p.line)
        .fill(p.raised)
        .font(12., 510)
        .max_w(210.)
        .kids([
            icon(Symbol::Paperclip, 14.).ink(p.muted),
            text(name).ellipsis().tip(name),
            press(p)
                .pad(2.)
                .ink(p.muted)
                .kid(icon(Symbol::SmallX, 12.))
                .label(&remove)
                .tip(&remove)
                .on(TaskAction::File(index)),
        ])
}

/// The instructions, with a quiet control for files at the end of the title.
fn instructions<'a>(
    form: Fields,
    value: &'a mut String,
    title: &str,
    hint: &str,
    attach: bool,
) -> El<'a, TaskAction> {
    let p = form.p;
    let area = form.area(details(), title, value, hint);
    let head = flex()
        .align(AlignItems::CENTER)
        .mb(7.)
        .kid(text(title).font(13., 580).grow())
        .kid_if(attach, || {
            press(p)
                .gap(5.)
                .m((-4., 0.))
                .pad((3., 5.))
                .font(12., 510)
                .ink(p.muted)
                .kids([icon(Symbol::Paperclip, 14.), text("Add files")])
                .on(TaskAction::AddFiles)
        });
    col().align(AlignItems::STRETCH).kids([head, area])
}

impl Fields {
    /// `<MasterChoice>` when an agent runs there already.
    pub fn master<'a, A>(self, one: &Master) -> El<'a, A> {
        let p = self.p;
        row()
            .pad(12.)
            .radius(10.)
            .fill(p.field)
            .kid(tool_mark(p, one.mark, 20.))
            .kid(
                block()
                    .grow()
                    .kids([strong(p, &one.name), small(p, &one.words).mt(3.)]),
            )
    }

    /// `.warning`, with what a press can do about it.
    pub fn trouble<'a, A>(self, of: &Trouble, repair: A) -> El<'a, A> {
        let p = self.p;
        let Some(offer) = &of.offer else {
            return warning(p, &of.words).mb(0.);
        };
        flex()
            .wrap()
            .gaps(0., 4.)
            .px(13.)
            .line(1.55)
            .pad(12.)
            .mt(12.)
            .radius(9.)
            .fill(p.warn_bg)
            .ink(p.warn)
            .align(AlignItems::CENTER)
            .kids([
                text(&of.words),
                press(p)
                    .ink(p.warn)
                    .hover(|_| {})
                    .kid(text(offer))
                    .on(repair),
            ])
    }

    /// `.reviewbox` of a task.
    pub fn task<'a, A>(self, one: &Review) -> El<'a, A> {
        self.review()
            .kid_if(!one.place.is_empty(), || self.quiet(&one.place))
            .kid(strong(self.p, &one.title))
            .kid_if(!one.words.is_empty(), || para(&one.words))
    }
}

/// The fields, without the box around them.
pub fn body<'a>(form: Fields, page: &'a mut NewTask<'_>, folded: Folded) -> El<'a, TaskAction> {
    let p = form.p;
    let agent = page.agent;
    let mut rows = form.rows();
    let simple = page.review.is_none() && page.sources.is_empty() && page.kept.is_none();
    let timed = folded.schedules && simple && timed(page.name);
    let open = folded.details || page.kept.is_some() || page.trouble.is_some();
    let computer = match &page.runs {
        Some(runs) if timed => runs.clone(),
        _ => page.devices.value().to_owned(),
    };
    let account = page.accounts.value().to_owned();
    if let Some(review) = &page.review {
        let title = "Instructions";
        let hint = "What should the agent do?";
        rows = rows.kid(form.task(review)).kid_if(page.asks, || {
            instructions(form, page.details, title, hint, page.attach)
        });
        let files = page.files.iter().enumerate();
        let files = files.map(|(index, name)| file(form, index, name));
        rows = rows.kid_if(!page.files.is_empty(), || flex().wrap().gap(6.).kids(files));
    } else {
        let hint = match folded.schedules && simple {
            true => "Try “Review builds every weekday at 9 AM”",
            false => "What needs to be done?",
        };
        rows = rows.kid(form.line(name(), "Task name", page.name, hint));
        let sources = page.sources.iter().enumerate();
        rows = rows.kids(sources.map(|(index, one)| source(form, index, one)));
        if page.kept.is_none() {
            let before = if timed { "Scheduled run · " } else { "" };
            let place = [account.as_str(), computer.as_str()];
            let place = place.into_iter().filter(|words| !words.is_empty());
            let place = place.collect::<Vec<_>>().join(" · ");
            rows = rows.kid(small(p, format!("{before}{place}")));
        }
        let words = match page.sources.is_empty() {
            true => "Details",
            false => "Task details",
        };
        let mut under = block().kid(summary(form.p, words.into(), open, TaskAction::Details));
        if open {
            let hint = "Add instructions or a deadline";
            let attach = page.attach && agent;
            let mut inside = form.rows().mt(12.).kid(instructions(
                form,
                page.details,
                "Details (optional)",
                hint,
                attach,
            ));
            let files = page.files.iter().enumerate();
            let files = files.map(|(index, name)| file(form, index, name));
            inside = inside.kid_if(!page.files.is_empty(), || flex().wrap().gap(6.).kids(files));
            let listed = !page.accounts.options.is_empty();
            inside = inside.kid(
                row()
                    .kid(form.list("device", "Device", &page.devices))
                    .kid_if(listed, || {
                        let list = form.choose("account", "Account", &page.accounts);
                        titled(p, "Account", list.disabled(!page.any_account), None)
                    }),
            );
            let switch = toggle(p, agent, "Start an agent").on(TaskAction::Agent);
            inside = match (&page.kept, &page.fixed) {
                (Some(words), _) => inside.kid(note(p, Symbol::Lock, words)),
                (None, _) if timed => inside,
                (None, fixed) => inside
                    .kid(
                        row()
                            .kid(text("Start an agent now").grow())
                            .kid(switch.disabled(fixed.is_some())),
                    )
                    .maybe(fixed.as_ref().map(|why| small(p, why))),
            };
            under = under.kid(inside);
        }
        rows = rows.kid(under);
    }
    if agent && !timed && !page.later {
        let of = Session {
            master: page.master.as_ref(),
            groups: &page.groups,
            group: page.group.as_deref(),
            folder: page.folder,
            settled: page.settled,
            path: &page.path,
            shelves: &page.shelves,
            agents: &page.agents,
            mark: page.mark,
        };
        let bare = of.master.is_none() && of.agents.options.is_empty();
        rows = rows.kid(session(form, of, folded.session));
        rows = rows.kid_if(bare, || {
            warning(
                p,
                "Choose an available profile for this account before starting.",
            )
        });
    }
    rows.kids(page.notes.iter().map(|words| small(p, words)))
        .maybe(
            page.trouble
                .as_ref()
                .map(|trouble| form.trouble(trouble, TaskAction::Repair)),
        )
        .kid_if(page.clear, || {
            row().kid(btn(p, Look::Soft, "Clear the draft").on(TaskAction::Clear))
        })
}

/// Where the agent of the task starts, as far as its fields go.
struct Session<'a> {
    master: Option<&'a Master>,
    groups: &'a Choices,
    group: Option<&'a str>,
    folder: &'a mut String,
    settled: bool,
    path: &'a str,
    shelves: &'a Choices,
    agents: &'a Choices,
    mark: Option<AgentMark>,
}

fn session<'a>(form: Fields, of: Session<'a>, chosen: bool) -> El<'a, TaskAction> {
    let p = form.p;
    let bare = of.master.is_none() && of.agents.options.is_empty();
    let homeless = of.groups.options.is_empty() && of.folder.trim().is_empty();
    let open = chosen || bare || homeless;
    let folder_name = of.folder.trim().to_owned();
    let title = match of.group {
        Some(group) => group.to_owned(),
        None if !folder_name.is_empty() => format!("New session · {folder_name}"),
        None => "New session · Choose folder".to_owned(),
    };
    let under = block().kid(summary(form.p, title, open, TaskAction::Session));
    if !open {
        return under;
    }
    let mut inside = form
        .rows()
        .mt(12.)
        .kid_if(!of.groups.options.is_empty(), || {
            form.list("group", "Terminal group", of.groups)
        });
    inside = match of.master {
        Some(master) => inside.kid(form.master(master)),
        None => {
            let input = form.input(folder(), "Project folder", of.folder, "");
            let input = input.when(of.settled, |el| el.disabled(true).opacity(0.7));
            let path = (!of.path.is_empty()).then_some(of.path);
            inside
                .kid_if(!of.shelves.options.is_empty(), || {
                    form.list("shelf", "Group", of.shelves)
                })
                .kid(titled(p, "Project folder", input.id("folder"), path))
                .kid(if bare {
                    row().kid(btn(p, Look::Soft, "Add an agent profile").on(TaskAction::AddAgent))
                } else {
                    form.agent("agent", "Master agent profile", of.agents, of.mark)
                })
        }
    };
    under.kid(inside)
}

/// `<NewWork>`
pub fn dialog<'a>(
    form: Fields,
    page: &'a mut NewTask<'_>,
    folded: Folded,
) -> Dialog<'a, TaskAction> {
    let timed = folded.schedules && page.review.is_none() && timed(page.name);
    let (verb, action) = match timed {
        true => ("Schedule", TaskAction::Schedule),
        false => (page.verb.as_str(), TaskAction::Start),
    };
    let footer = answers(
        form.p,
        &TaskAction::Close,
        verb,
        page.ready && !page.waits,
        action,
    );
    Dialog {
        title: page.title.to_owned(),
        width: 478.,
        body: body(form, page, folded),
        footer,
        close: TaskAction::Close,
    }
}

/// Stands in the place of the form once the message or the call that the task
/// comes from went away, or once this device got another permission for it.
/// Returns whether someone closed it.
pub fn source_gone(ctx: &Context) -> bool {
    let form = Fields::new(ctx);
    let words = "The source, computer or your access changed. Return to the original item to \
                 review a new task.";
    let dialog = Dialog {
        title: "Task source unavailable".into(),
        width: 478.,
        body: form.rows().kid(para(words).alert()),
        footer: vec![btn(form.p, Look::Soft, "Close").on(())],
        close: (),
    };
    let seen = crate::view::dialog(ctx, id(), form.narrow, dialog);
    !seen.actions.is_empty()
}

/// What someone took from the lists in the fields.
pub fn taken(ctx: &Context, page: &NewTask<'_>, seen: &Seen<TaskAction>) -> Vec<TaskAction> {
    type Made = fn(Took) -> TaskAction;
    let lists: [(&str, &Choices, Made); 5] = [
        ("device", &page.devices, TaskAction::Device),
        ("account", &page.accounts, TaskAction::Account),
        ("group", &page.groups, TaskAction::Group),
        ("shelf", &page.shelves, TaskAction::Shelf),
        ("agent", &page.agents, TaskAction::Profile),
    ];
    let taken = lists
        .into_iter()
        .filter_map(|(key, of, made)| of.pick(seen.answer(key)).map(made));
    let mut taken: Vec<_> = taken.collect();
    let written = page.folder.trim().to_lowercase();
    let chosen = page.folders.value().to_lowercase() == written;
    let fits = |option: &str| chosen || option.to_lowercase().contains(&written);
    taken.extend(
        page.folders
            .suggest(ctx, folder(), seen.place("folder"), fits)
            .map(TaskAction::Folder),
    );
    taken
}

/// Shows the dialog and returns what someone did in it.
pub fn show(ctx: &Context, page: &mut NewTask<'_>) -> Vec<TaskAction> {
    let form = Fields::new(ctx);
    let first = if page.review.is_some() {
        details()
    } else {
        name()
    };
    let entered = form.entered(ctx, name());
    let open = folded(ctx);
    let mut seen = crate::view::dialog(ctx, id(), form.narrow, dialog(form, page, open));
    starts_in(ctx, id(), first);
    seen.actions.extend(taken(ctx, page, &seen));
    seen.actions.retain(|action| match action {
        TaskAction::Details => {
            flip(ctx, "details-open");
            false
        }
        TaskAction::Session => {
            flip(ctx, "session-open");
            false
        }
        _ => true,
    });
    if entered && page.ready && !page.waits {
        let timed = open.schedules && page.review.is_none() && timed(page.name);
        seen.actions.push(match timed {
            true => TaskAction::Schedule,
            false => TaskAction::Start,
        });
    }
    seen.actions
}
