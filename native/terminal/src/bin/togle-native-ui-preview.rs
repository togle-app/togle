//! A window with the shared parts of the interface and made-up words. It needs
//! no account and no host.
use eframe::egui::{self, Context, Id, Rect, ThemePreference};
use togle_native_terminal::{
    theme::{self, Palette},
    ui::{AgentMark, Symbol},
    view::{self, Dialog, El, Look, State, *},
};
use togle_session::Provider;

const THEMES: [(ThemePreference, &str); 3] = [
    (ThemePreference::System, "System"),
    (ThemePreference::Light, "Light"),
    (ThemePreference::Dark, "Dark"),
];
const TASKS: [(&str, &str, Provider, State); 5] = [
    (
        "Review the release notes",
        "Codex · 2m",
        Provider::Codex,
        State::Waiting,
    ),
    (
        "Check attendee time zones",
        "Claude Code · 6m",
        Provider::Claude,
        State::Working,
    ),
    (
        "Draft the onboarding handoff",
        "Codex · 15m",
        Provider::Codex,
        State::Ready,
    ),
    (
        "Update the support checklist",
        "No agent · 1h",
        Provider::Hermes,
        State::Todo,
    ),
    (
        "Choose the launch date",
        "Claude Code · 1d",
        Provider::Claude,
        State::Done,
    ),
];

#[derive(Clone)]
enum Press {
    Theme(ThemePreference),
    /// The layout of a phone.
    Compact,
    Task(usize),
    Switch,
    Review,
    Close,
    Nothing,
}

struct Preview {
    compact: bool,
    search: String,
    task: usize,
    on: bool,
    review: bool,
}

impl Preview {
    fn new(ctx: &Context) -> Self {
        theme::apply_desktop_style(ctx);
        ctx.set_theme(ThemePreference::System);
        Self {
            compact: false,
            search: String::new(),
            task: 0,
            on: true,
            review: false,
        }
    }

    fn page(&mut self, ctx: &Context, p: &'static Palette) -> El<'_, Press> {
        let theme = ctx.options(|options| options.theme_preference);
        let themes = THEMES.map(|(theme, name)| (theme, name, None));
        let top = row().wrap().gap(12.).kids([
            h1(p, "Togle UI preview").grow(),
            seg(p, &theme, themes, Press::Theme),
            toggle(p, self.compact, "Compact").on(Press::Compact),
            small(p, "Compact"),
        ]);
        let looks = [
            (Look::Primary, "Primary"),
            (Look::Soft, "Soft"),
            (Look::Outline, "Outline"),
            (Look::Plain, "Plain"),
            (Look::Text, "Text"),
            (Look::Quiet, "Quiet"),
            (Look::Danger, "Danger"),
        ];
        let buttons = looks.map(|(look, name)| btn(p, look, name).on(Press::Nothing));
        let buttons = row().wrap().gap(8.).kids(buttons).kids([
            btn_with(p, Look::Outline, Symbol::Plus, "With a symbol").on(Press::Nothing),
            btn(p, Look::Primary, "Not now").disabled(true),
            btn_icon(p, Look::Plain, Symbol::Settings, 17., "Settings").on(Press::Nothing),
            toggle(p, self.on, "A switch").on(Press::Switch),
            locked_toggle(p, true, "A locked switch"),
        ]);
        let query = self.search.trim().to_lowercase();
        let found = TASKS.iter().enumerate();
        let found = found.filter(|(_, task)| task.0.to_lowercase().contains(&query));
        let rows: Vec<_> = found
            .map(|(at, (title, note, provider, state))| {
                press(p)
                    .wide()
                    .gap(11.)
                    .pad((12., 13.))
                    .when(at == self.task, |el| el.fill(p.picked))
                    .kids([
                        tool_mark(p, AgentMark::from(*provider), 19.),
                        col()
                            .grow()
                            .min_w(0.)
                            .kids([strong(p, *title), small(p, *note)]),
                        status(p, *state, phase(title)),
                    ])
                    .label(*title)
                    .selected(at == self.task)
                    .on(Press::Task(at))
            })
            .collect();
        let none = rows.is_empty();
        let search = Id::new("preview-search");
        let field = field(p, ctx.memory(|memory| memory.has_focus(search)))
            .pad((8., 12.))
            .gap(9.)
            .kids([
                icon(Symbol::Search, 15.).ink(p.muted),
                input(p, search, &mut self.search, "Search tasks", 14.),
            ]);
        let list = col()
            .border(1., p.line)
            .radius(12.)
            .clip()
            .kids(rows)
            .kid_if(none, || {
                empty(
                    p,
                    icon(Symbol::Search, 29.),
                    "No tasks found",
                    "Try a different word.",
                )
            });
        col()
            .gap(18.)
            .pad(if self.compact { 17. } else { 28. })
            .kids([
                top,
                buttons,
                field,
                list,
                row().kid(btn(p, Look::Soft, "Review draft").on(Press::Review)),
            ])
    }

    fn follow(&mut self, ctx: &Context, press: Press) {
        match press {
            Press::Theme(theme) => ctx.set_theme(theme),
            Press::Compact => self.compact = !self.compact,
            Press::Task(at) => self.task = at,
            Press::Switch => self.on = !self.on,
            Press::Review => self.review = true,
            Press::Close => self.review = false,
            Press::Nothing => {}
        }
        ctx.request_repaint();
    }
}

impl eframe::App for Preview {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        let p = theme::palette(&ctx.style().visuals);
        let mut pressed = view::page(ctx, |ui| {
            let room = ui.max_rect();
            ui.painter().rect_filled(room, 0., p.paper);
            let width = room.width().min(if self.compact { 440. } else { 900. });
            let left = room.center().x - width / 2.;
            let place = Rect::from_min_max(
                egui::pos2(left, room.min.y),
                egui::pos2(left + width, room.max.y),
            );
            let page = col().id("preview").scroll().kid(self.page(ctx, p));
            view::show(ui, place, page).actions
        });
        if self.review {
            let dialog = Dialog {
                title: "Approve release notes?".to_owned(),
                width: 478.,
                body: para("This draft lists two corrected installation steps."),
                footer: vec![
                    btn(p, Look::Plain, "Cancel").on(Press::Close),
                    btn(p, Look::Primary, "Approve draft").on(Press::Close),
                ],
                close: Press::Close,
            };
            let compact = self.compact || view::narrow(ctx);
            let seen = view::dialog(ctx, Id::new("preview-review"), compact, dialog);
            pressed.extend(seen.actions);
        }
        for press in pressed {
            self.follow(ctx, press);
        }
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("app.togle.native.ui-preview")
            .with_inner_size([960.0, 740.0])
            .with_min_inner_size([390.0, 450.0]),
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        "Togle UI preview",
        options,
        Box::new(|creation| Ok(Box::new(Preview::new(&creation.egui_ctx)))),
    )
}
