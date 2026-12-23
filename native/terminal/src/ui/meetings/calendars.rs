//! Parts of the Calendars dialog: which calendars show, a calendar that Togle is signed in to, and the agent accounts
//! that may tell something about its meetings.
use super::parts::{Tint, problem, ring};
use crate::{
    theme::{bold, palette, semibold},
    ui::{
        Density, Icon,
        lines::Passage,
        page::{Compact, Face, Field},
        paragraph,
    },
};
use egui::{
    FontId, Id, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType, pos2, vec2,
};
use std::collections::BTreeSet;
use togle_session::{
    SecretText,
    planner::{
        Keeper,
        agenda::Clock,
        direct::{DirectCalendar, DirectCommand, DirectState},
    },
};

/// A row that shows or hides a calendar. Returns whether that changed.
pub fn show_calendar(ui: &mut Ui, tint: Tint, label: &str, shown: &mut bool) -> bool {
    let colors = palette(ui.visuals());
    let words = format!("Show {label}");
    let room = ui.available_width() - 25. - 16.;
    let text = Passage::new(ui, label, semibold(13.), colors.ink, 19.2, room);
    let size = vec2(ui.available_width(), text.height().max(20.));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *shown, &words)
    });
    let place = Rect::from_center_size(rect.left_center() + vec2(8., 0.), vec2(16., 16.));
    let (fill, edge) = if *shown {
        (colors.accent, colors.accent)
    } else {
        (colors.surface, colors.muted)
    };
    let line = Stroke::new(1_f32, edge);
    ui.painter().rect(place, 4, fill, line, StrokeKind::Inside);
    if *shown {
        let sign = Rect::from_center_size(place.center(), vec2(11., 11.));
        Icon::Check.paint(ui, sign, colors.surface);
    }
    ring(ui, place.expand(3.), 5, &response);
    let left = rect.left() + 25.;
    let end = left + text.width();
    let top = rect.center().y - text.height() / 2.;
    text.paint(ui, pos2(left, top));
    tint.dot(ui, pos2(end + 12., rect.center().y), 8.);
    if response.clicked() {
        *shown = !*shown;
    }
    response.clicked()
}

/// What someone types to connect one calendar.
#[derive(Default)]
pub struct DirectForm {
    open: bool,
    client: String,
    secret: String,
    /// The person thinks about disconnecting it.
    leaving: bool,
}

pub struct DirectCard<'a> {
    pub calendar: &'a DirectCalendar,
    pub clock: Clock,
    pub busy: bool,
}

impl DirectCard<'_> {
    /// Shows how the calendar stands, and what comes next.
    pub fn show(self, ui: &mut Ui, id: Id, form: &mut DirectForm) -> Option<DirectCommand> {
        let colors = palette(ui.visuals());
        let keeper = self.calendar.keeper;
        let connected = matches!(
            self.calendar.state,
            DirectState::Connected | DirectState::Syncing
        );
        let mut event = None;
        ui.spacing_mut().item_spacing = vec2(12., 8.);
        ui.horizontal(|ui| {
            paragraph(ui, keeper.label(), bold(13.), colors.ink, 19.2);
            if connected {
                chip(ui, "Connected");
            }
        });
        if let Some(account) = &self.calendar.account {
            small(ui, account);
        }
        if let Some(text) = &self.calendar.problem {
            problem(ui, text);
        }
        if connected {
            form.open = false;
            let syncing = self.calendar.state == DirectState::Syncing;
            let words = match self.calendar.synced_at {
                _ if syncing => "Syncing…".to_owned(),
                Some(at) => {
                    let day = self.clock.day_name(self.clock.day(at));
                    format!("Last sync · {day}, {}", self.clock.time(at))
                }
                None => "Ready to sync".into(),
            };
            small(ui, &words);
            if form.leaving {
                let text = "Disconnect this calendar? Events stay in your calendar and private prep stays in Togle.";
                paragraph(ui, text, FontId::proportional(13.), colors.ink, 19.2);
            }
            ui.horizontal(|ui| {
                let (words, style) = if form.leaving {
                    ("Confirm disconnect", Compact::Stop)
                } else {
                    ("Sync now", Compact::Plain)
                };
                let main =
                    Face::compact(ui, words, style).named(format!("{words}: {}", keeper.label()));
                let main = if form.leaving {
                    main
                } else {
                    main.icon(Icon::Refresh)
                };
                if main
                    .show(ui, !self.busy && (form.leaving || !syncing))
                    .clicked()
                {
                    event = Some(if form.leaving {
                        DirectCommand::Disconnect { keeper }
                    } else {
                        DirectCommand::Sync { keeper }
                    });
                    form.leaving = false;
                }
                let words = if form.leaving { "Keep" } else { "Disconnect" };
                let other = Face::compact(ui, words, Compact::Option)
                    .named(format!("{words}: {}", keeper.label()));
                if other.show(ui, !self.busy).clicked() {
                    form.leaving = !form.leaving;
                }
            });
            return event;
        }
        if self.calendar.state == DirectState::SigningIn {
            paragraph(
                ui,
                "Finish sign-in in your browser.",
                FontId::proportional(13.),
                colors.ink,
                19.2,
            );
            let stop = Face::compact(ui, "Cancel sign-in", Compact::Plain);
            if stop.show(ui, true).clicked() {
                event = Some(DirectCommand::CancelSignIn { keeper });
            }
            return event;
        }
        let configured = self.calendar.configured;
        if form.open && !configured {
            let text = match keeper {
                Keeper::Outlook => {
                    "Use your organization’s Microsoft desktop app with the http://localhost redirect."
                }
                _ => "Use your organization’s Google desktop OAuth client.",
            };
            paragraph(ui, text, FontId::proportional(13.), colors.ink, 19.2);
            ui.push_id(id, |ui| {
                let field = Field::line("Client ID", "", 500);
                field.show(ui, Density::Desktop, &mut form.client);
                if keeper == Keeper::Google {
                    let label = "Desktop client secret (if required)";
                    let field = Field::line(label, "", 500).secret();
                    let field = field.show(ui, Density::Desktop, &mut form.secret);
                    ui.data_mut(|data| data.insert_temp(id, field.id));
                }
            });
        }
        let ready = configured || !form.open || !form.client.trim().is_empty();
        let words = if configured || form.open {
            "Connect calendar"
        } else {
            "Set up connection"
        };
        let button = Face::compact(ui, words, Compact::Plain)
            .icon(Icon::External)
            .named(format!("{words}: {}", keeper.label()));
        if button.show(ui, ready && !self.busy).clicked() {
            if configured || form.open {
                let secret = form.secret.trim();
                event = Some(DirectCommand::Connect {
                    keeper,
                    client_id: form.client.trim().to_owned(),
                    client_secret: (!secret.is_empty()).then(|| SecretText(secret.to_owned())),
                });
                // The secret stays in no field after it was sent.
                form.secret.clear();
                form.open = false;
                if let Some(field) = ui.data(|data| data.get_temp::<Id>(id)) {
                    crate::ui::page::forget(ui, field);
                }
            } else {
                form.open = true;
            }
        }
        event
    }
}

/// An agent account that could tell something about meetings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccessAccount {
    /// `AgentProfile::schedule_key`.
    pub key: String,
    pub label: String,
}

/// The accounts that the person ticked and did not save yet.
#[derive(Default)]
pub struct AccessForm {
    /// The saved list that the ticks started from, and the ticks.
    draft: Option<(String, BTreeSet<String>)>,
}

pub struct AccessList<'a> {
    /// The account of the calendar.
    pub account: &'a str,
    pub accounts: &'a [AccessAccount],
    /// The saved list and what names it.
    pub allowed: &'a [String],
    pub revision: &'a str,
    pub busy: bool,
}

impl AccessList<'_> {
    /// Returns the new list once someone saves it.
    pub fn show(self, ui: &mut Ui, id: Id, form: &mut AccessForm) -> Option<Vec<String>> {
        let muted = palette(ui.visuals()).muted;
        let saved: BTreeSet<String> = self.allowed.iter().cloned().collect();
        let label = format!("Agent profiles · {} allowed", saved.len());
        if !super::parts::fold(ui, id, &label, muted) {
            form.draft = None;
            return None;
        }
        // A change from another window starts over from the list that is saved now.
        let current = form.draft.as_ref().map(|(revision, _)| revision.as_str());
        if current != Some(self.revision) {
            form.draft = Some((self.revision.to_owned(), saved.clone()));
        }
        let (_, draft) = form.draft.as_mut()?;
        ui.spacing_mut().item_spacing.y = 6.;
        let text = format!(
            "Choose which profiles you can use for {} meetings. You’ll still choose sources in each meeting.",
            self.account
        );
        small(ui, &text);
        if self.accounts.is_empty() {
            small(
                ui,
                "Sign in to a verified agent profile in Settings → Agents first.",
            );
        }
        for account in self.accounts {
            let mut on = draft.contains(&account.key);
            if check(ui, &account.label, on, !self.busy).clicked() {
                on = !on;
                if on {
                    draft.insert(account.key.clone());
                } else {
                    draft.remove(&account.key);
                }
            }
        }
        if *draft == saved {
            return None;
        }
        let save = Face::compact(ui, "Save access", Compact::Main);
        let pressed = save.show(ui, !self.busy).clicked();
        pressed.then(|| draft.iter().cloned().collect())
    }
}

fn check(ui: &mut Ui, label: &str, on: bool, enabled: bool) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let colors = palette(ui.visuals());
        let font = FontId::proportional(13.);
        let room = ui.available_width() - 32.;
        let words = Passage::new(ui, label, font, colors.ink, 18.2, room);
        let size = vec2(ui.available_width(), words.height() + 6.);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, on, label));
        let place = Rect::from_center_size(rect.left_center() + vec2(8., 0.), vec2(16., 16.));
        let (fill, edge) = if on {
            (colors.accent, colors.accent)
        } else {
            (colors.surface, colors.muted)
        };
        let line = Stroke::new(1_f32, edge);
        ui.painter().rect(place, 4, fill, line, StrokeKind::Inside);
        if on {
            let sign = Rect::from_center_size(place.center(), vec2(11., 11.));
            Icon::Check.paint(ui, sign, colors.surface);
        }
        ring(ui, place.expand(3.), 5, &response);
        words.paint(ui, rect.min + vec2(24., 3.));
        response
    })
    .inner
}

fn small(ui: &mut Ui, text: &str) {
    let muted = palette(ui.visuals()).muted;
    paragraph(ui, text, FontId::proportional(12.), muted, 17.4);
}

fn chip(ui: &mut Ui, text: &str) {
    let colors = palette(ui.visuals());
    let words = Passage::new(ui, text, semibold(11.), colors.ok, 15.4, f32::INFINITY);
    let size = vec2(words.width() + 14., 19.);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, 9.5, colors.ok_soft);
    words.show(ui, rect.min + vec2(7., 1.8), response.id.with("words"));
}
