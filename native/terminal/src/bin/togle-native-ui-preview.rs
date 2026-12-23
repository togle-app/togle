use egui::{
    Align, Context, Frame, Id, Layout, Rect, RichText, Stroke, ThemePreference, Ui, UiBuilder,
};
use togle_native_terminal::{theme, ui as components};

use components::{
    Answer, Answers, Density, TaskRow, TaskStatus,
    page::{ButtonStyle, Words, button},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Tasks,
    Approvals,
}

const THEMES: [(ThemePreference, &str); 3] = [
    (ThemePreference::System, "System"),
    (ThemePreference::Light, "Light"),
    (ThemePreference::Dark, "Dark"),
];
const PAGES: [(Page, &str); 2] = [(Page::Tasks, "Tasks"), (Page::Approvals, "Approvals")];

struct SampleTask {
    title: &'static str,
    note: &'static str,
    owner: &'static str,
    status: TaskStatus,
    age: &'static str,
}

const TASKS: [SampleTask; 5] = [
    SampleTask {
        title: "Review the release notes",
        note: "The draft includes the updated keyboard shortcuts and two corrected installation steps.",
        owner: "Release checklist",
        status: TaskStatus::NeedsInput,
        age: "2m",
    },
    SampleTask {
        title: "Check attendee time zones",
        note: "The meeting schedule is being checked against the calendar invitation.",
        owner: "Weekly planning",
        status: TaskStatus::Working,
        age: "6m",
    },
    SampleTask {
        title: "Draft the onboarding handoff",
        note: "The onboarding handoff is ready to review with the team.",
        owner: "Team onboarding",
        status: TaskStatus::Ready,
        age: "15m",
    },
    SampleTask {
        title: "Update the support checklist",
        note: "The checklist is open for the next planning session.",
        owner: "Support queue",
        status: TaskStatus::Open,
        age: "1h",
    },
    SampleTask {
        title: "Choose the launch date",
        note: "The team agreed to launch on Tuesday.",
        owner: "Release checklist",
        status: TaskStatus::Resolved,
        age: "1d",
    },
];

struct Preview {
    compact: bool,
    page: Page,
    search: String,
    task: usize,
    review_open: bool,
    approved: bool,
}

impl Preview {
    fn new(ctx: &Context) -> Self {
        theme::apply_desktop_style(ctx);
        ctx.set_theme(ThemePreference::System);
        Self {
            compact: false,
            page: Page::Tasks,
            search: String::new(),
            task: 0,
            review_open: false,
            approved: false,
        }
    }

    fn task_list(&mut self, ui: &mut Ui, density: Density) {
        let editor = egui::TextEdit::singleline(&mut self.search);
        components::search_field(ui, density, editor, "Search tasks");
        ui.add_space(8.0);
        let query = self.search.trim().to_lowercase();
        let mut any = false;
        for (index, task) in TASKS.iter().enumerate() {
            if !task.title.to_lowercase().contains(&query) {
                continue;
            }
            any = true;
            let row = TaskRow {
                title: task.title,
                detail: Some(task.owner),
                status: if index == 0 && self.approved {
                    TaskStatus::Resolved
                } else {
                    task.status
                },
                age: Some(task.age),
                selected: self.task == index,
                owner: None,
                controls: Default::default(),
            };
            if row.show(ui, density).is_some() {
                self.task = index;
            }
        }
        if !any {
            ui.weak("No matching tasks.");
        }
    }

    fn task_detail(&mut self, ui: &mut Ui, density: Density) {
        let task = &TASKS[self.task];
        ui.weak(task.owner);
        ui.label(RichText::new(task.title).font(theme::display(20.0)));
        ui.label(task.note);
        if self.task == 0 {
            ui.add_space(8.0);
            self.review_button(ui, density);
        }
    }

    fn review_button(&mut self, ui: &mut Ui, density: Density) {
        if self.approved {
            ui.colored_label(theme::palette(ui.visuals()).ok, "Approved in this preview");
        } else if button(ui, density, "Review draft", ButtonStyle::Secondary, true).clicked() {
            self.review_open = true;
        }
    }

    fn gallery(&mut self, ui: &mut Ui, density: Density) {
        let page = ui
            .horizontal(|ui| components::tabs(ui, density, &PAGES, self.page))
            .inner;
        if let Some(page) = page {
            self.page = page;
        }
        ui.separator();
        ui.add_space(10.0);
        match self.page {
            Page::Tasks if !self.compact && ui.available_width() >= 660.0 => {
                ui.columns(2, |columns| {
                    self.task_list(&mut columns[0], density);
                    columns[1].horizontal_top(|ui| {
                        ui.add_space(12.0);
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            self.task_detail(ui, density);
                        });
                    });
                });
            }
            Page::Tasks => {
                self.task_list(ui, density);
                ui.add_space(12.0);
                ui.separator();
                self.task_detail(ui, density);
            }
            Page::Approvals => {
                ui.weak("Release checklist");
                ui.label(RichText::new("Publish release notes").font(theme::display(20.0)));
                if !self.approved {
                    ui.label("A draft is waiting for approval.");
                }
                ui.add_space(8.0);
                self.review_button(ui, density);
            }
        }
    }

    fn review_dialog(&mut self, ctx: &Context, density: Density) {
        if !self.review_open {
            return;
        }
        let modal = components::dialog(ctx, Id::new("preview-review-draft"), density, |ui| {
            Words::Title.show(ui, density, "Approve release notes?");
            Words::Note.show(
                ui,
                density,
                "This draft lists the updated keyboard shortcuts and corrected installation steps.",
            );
            let choice = Answers::new("Approve draft", ButtonStyle::Primary).show(ui, density);
            self.approved |= choice == Some(Answer::Confirm);
            choice.is_some()
        });
        self.review_open = !(modal.inner || modal.should_close());
    }
}

impl eframe::App for Preview {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        let palette = theme::palette(&ctx.style().visuals);
        egui::TopBottomPanel::top("preview-controls")
            .frame(Frame::new().fill(palette.surface).inner_margin(14.0))
            .show(ctx, |ui| {
                ui.label(RichText::new("Togle UI preview").font(theme::display(22.0)));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Theme");
                    let current = ctx.options(|options| options.theme_preference);
                    if let Some(preference) =
                        components::tabs(ui, Density::Desktop, &THEMES, current)
                    {
                        ctx.set_theme(preference);
                    }
                    ui.checkbox(&mut self.compact, "Compact");
                });
            });

        let density = if self.compact {
            Density::Touch
        } else {
            Density::Desktop
        };
        egui::CentralPanel::default()
            .frame(Frame::new().fill(palette.bg).inner_margin(16.0))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let available = ui.available_rect_before_wrap();
                        let width = available
                            .width()
                            .min(if self.compact { 440.0 } else { 900.0 });
                        let left = available.center().x - width * 0.5;
                        let rect = Rect::from_min_max(
                            egui::pos2(left, available.min.y),
                            egui::pos2(left + width, available.max.y),
                        );
                        ui.scope_builder(
                            UiBuilder::new()
                                .max_rect(rect)
                                .layout(Layout::top_down(Align::Min)),
                            |ui| {
                                ui.set_width(width);
                                Frame::new()
                                    .fill(palette.surface)
                                    .stroke(Stroke::new(1.0_f32, palette.line))
                                    .corner_radius(10.0)
                                    .inner_margin(16.0)
                                    .show(ui, |ui| self.gallery(ui, density));
                            },
                        );
                    });
            });
        self.review_dialog(ctx, density);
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
