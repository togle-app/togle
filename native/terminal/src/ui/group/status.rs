//! One live source list for desktop and touch. Only the open flag survives a
//! frame. A revoked source disappears from the sheet and cannot be selected.
use crate::{
    theme,
    ui::{
        self, Density,
        assistant::setup::Suggestion,
        page::{ButtonStyle, button},
    },
};
use chrono::{DateTime, Local, Utc};
use egui::{RichText, Ui};
use togle_session::{JobState, ScheduledJob, ServiceReport, group_reports::CheckStatus};

struct Line {
    key: egui::Id,
    host: Option<String>,
    check: CheckStatus,
}
#[derive(Default)]
pub struct CheckList(Vec<Line>);

fn time(at: i64) -> Option<String> {
    let at = DateTime::<Utc>::from_timestamp(at, 0)?.with_timezone(&Local);
    Some(at.format("%b %-d at %-I:%M %p").to_string())
}

fn status(check: &CheckStatus) -> &'static str {
    match check.state {
        Some(JobState::Starting | JobState::Working) => "Checking…",
        Some(JobState::Skipped) => "Last check skipped",
        Some(JobState::Failed) => "Last check failed",
        Some(JobState::Interrupted) => "Last check interrupted",
        _ if check.partial => "Partial calendar",
        _ if check.checked_at.is_none() => "No results yet",
        _ if !check.enabled => "Recurring checks off",
        _ => "Scheduled",
    }
}

impl CheckList {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn shared(&mut self, origin: super::Origin<'_>, checks: &[CheckStatus]) {
        self.0
            .extend(checks.iter().enumerate().map(|(i, check)| Line {
                key: egui::Id::new((
                    origin.id,
                    origin.name,
                    i,
                    check.service.key(),
                    &check.source,
                )),
                host: Some(origin.name.to_owned()),
                check: check.clone(),
            }));
    }
    pub fn local(&mut self, job: &ScheduledJob, report: Option<&ServiceReport>) {
        if let Some(check) = CheckStatus::from_job(job, job.schedule.title.clone(), report) {
            self.0.push(Line {
                key: egui::Id::new(("local", job.id, job.version)),
                host: None,
                check,
            });
        }
    }
    fn caption(&self) -> String {
        let total = self.0.len();
        let attention = self.0.iter().filter(|r| r.check.attention()).count();
        match attention {
            0 => format!("Check status · {total}"),
            1 => "Check status · 1 issue".into(),
            _ => format!("Check status · {attention} issues"),
        }
    }

    pub fn show(&self, ui: &mut Ui, density: Density, ask: bool) -> Option<Suggestion> {
        let id = ui.id().with("shared-check-status");
        let touch = density == Density::Touch;
        if self.is_empty() {
            ui.data_mut(|d| d.remove::<bool>(id));
            return None;
        }
        let colors = theme::palette(ui.visuals());
        let warning = self.0.iter().any(|r| r.check.attention());
        let caption = RichText::new(self.caption())
            .font(theme::semibold(13.))
            .color(if warning { colors.wait } else { colors.accent });
        let open = ui
            .add(
                egui::Button::new(caption)
                    .frame(false)
                    .min_size(egui::vec2(0., if touch { 42. } else { 28. })),
            )
            .clicked()
            || ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
        if !open {
            return None;
        }
        let mut selected = None;
        let dialog = ui::touch_sheet(ui.ctx(), id, |ui| {
            ui.label(RichText::new("Background checks").font(theme::display(20.)));
            ui.add_space(5.);
            ui.weak("Times are shown in your local time zone.");
            let mut rows: Vec<_> = self.0.iter().collect();
            rows.sort_by_key(|line| (!line.check.attention(), &line.check.source, &line.host));
            for line in rows {
                let c = &line.check;
                let device = line.host.as_deref().unwrap_or("This computer");
                ui.add_space(12.);
                ui.separator();
                ui.add_space(10.);
                ui.label(
                    RichText::new(format!("{} · {device}", c.source)).font(theme::semibold(15.)),
                );
                ui.add_space(4.);
                ui.colored_label(
                    if c.attention() {
                        colors.wait
                    } else {
                        colors.ink
                    },
                    status(c),
                );
                if let Some(last) = c.checked_at.and_then(time) {
                    ui.weak(format!("Last update · {last}"));
                }
                if let Some(next) = c.next_at.and_then(time) {
                    ui.weak(format!("Next check · {next}"));
                } else if !c.enabled && c.attention() {
                    ui.weak("Recurring checks off");
                }
                if ask && let Some(prompt) = Suggestion::manage(c.service, line.host.as_deref()) {
                    ui.add_space(5.);
                    let title = format!("Manage {} with Geni", c.service.label());
                    if ui
                        .push_id(line.key, |ui| {
                            button(ui, density, &title, ButtonStyle::Link, true).clicked()
                        })
                        .inner
                    {
                        selected = Some(prompt);
                    }
                }
            }
            ui.add_space(12.);
            button(ui, density, "Close", ButtonStyle::Secondary, true).clicked()
        });
        let keep = selected.is_none() && !dialog.inner && !dialog.should_close();
        ui.data_mut(|d| d.insert_temp(id, keep));
        selected
    }
}
