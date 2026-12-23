//! The phone's Agents page: every session under the device that runs it. The
//! words and the sizes are those of `mobile/src/Agents.tsx`. It only draws
//! what the phone knows and returns what someone pressed.
use super::{
    Density, Icon, SessionFilter, SessionStatus, UsagePanel, UsageReading,
    lines::Passage,
    page::{ButtonStyle, Face},
    phone_page::{focus, panel, tight},
};
use crate::theme::{display, palette, semibold};
use egui::{
    Align, FontId, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, StrokeKind, TextEdit, Ui,
    UiBuilder, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use std::{borrow::Cow, collections::BTreeSet};
use togle_session::Provider;

mod card;
mod row;
#[cfg(test)]
mod tests;

/// How this phone stands with a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceLink {
    Online,
    /// It did not answer the last time.
    Offline,
    /// This phone asks it now, so nobody knows how its sessions stand.
    Connecting,
    /// It runs another version of Togle.
    Update,
}

pub struct RosterRow<'a> {
    pub key: &'a str,
    pub title: &'a str,
    /// The account of the agent, when it has a name of its own.
    pub account: Option<&'a str>,
    pub provider: Option<Provider>,
    /// The agent's program.
    pub program: &'a str,
    pub folder: &'a str,
    /// Someone runs it in a terminal of their own.
    pub elsewhere: bool,
    pub updated: u64,
    pub status: SessionStatus,
    /// More exact words than those of the status, such as "Question for you".
    pub says: Option<Cow<'a, str>>,
    /// This phone may read its conversation.
    pub chat: bool,
    /// This phone may open its terminal, which a tap prefers.
    pub terminal: bool,
    /// Someone pressed it, and the phone still asks its device.
    pub opening: bool,
}

pub struct RosterDevice<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub server: bool,
    pub link: DeviceLink,
    pub rows: Vec<RosterRow<'a>>,
    /// Someone can start an agent there from this phone.
    pub starts: bool,
    /// A fresh report from this device offers earlier sessions.
    pub history: Option<togle_session::SessionPage>,
    pub usage: UsageReading<'a>,
}

impl RosterDevice<'_> {
    /// Old news can't say that an agent works or waits.
    fn status(&self, row: &RosterRow<'_>) -> SessionStatus {
        if self.link == DeviceLink::Online {
            row.status
        } else {
            SessionStatus::Offline
        }
    }

    fn answers(&self) -> bool {
        matches!(self.link, DeviceLink::Online | DeviceLink::Update)
    }
}

/// What brings back a device that runs another version, in the words of
/// `src/shared/product.ts`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpdateHelp {
    pub computer: &'static str,
    pub server: &'static str,
    /// Where someone finds the version for a server.
    pub label: &'static str,
    pub link: &'static str,
}

impl UpdateHelp {
    pub fn of(channel: &str) -> Self {
        match channel {
            "dev" => Self {
                computer: "Run the same Togle Dev build on both devices to reconnect.",
                server: "Sync Togle Dev to this server from your build checkout to reconnect.",
                label: "Dev sync guide",
                link: "https://github.com/togle-app/togle/blob/build/docs/development.md#daily-controls",
            },
            "beta" => Self {
                computer: "Update Togle Beta on this device to reconnect.",
                server: "Install the latest Togle Beta on this server to reconnect.",
                label: "Linux beta releases",
                link: "https://github.com/togle-app/togle/releases",
            },
            _ => Self {
                computer: "Update Togle on this device to reconnect.",
                server: "Install the latest Togle on this server to reconnect.",
                label: "Latest Linux release",
                link: "https://github.com/togle-app/togle/releases/latest",
            },
        }
    }

    pub fn text(&self, server: bool) -> &'static str {
        if server { self.server } else { self.computer }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RosterPress<'a> {
    Open {
        device: &'a str,
        key: &'a str,
        /// The conversation, though its terminal could open as well.
        chat: bool,
    },
    Start(&'a str),
    History(&'a str, u16),
    /// Read the usage of this device once more.
    Usage(&'a str),
}

/// What someone chose on the page.
#[derive(Default)]
pub struct Roster {
    pub filter: SessionFilter,
    pub priority: bool,
    pub usage: UsagePanel,
    query: String,
    folded: BTreeSet<(String, String)>,
}

/// Only one additional page is kept at a time. The live rows stay visible.
pub fn history_controls(
    ui: &mut Ui,
    density: Density,
    page: togle_session::SessionPage,
) -> Option<u16> {
    use super::page::{button, halves};
    let link = ButtonStyle::Link;
    if !page.browsable() {
        return None;
    }
    if page.page == 0 {
        return button(ui, density, "Show older sessions", link, true)
            .clicked()
            .then_some(1);
    }
    if page.page > 1 || page.more {
        let [newer, older] = halves(
            ui,
            density,
            [
                ("Newer", link, page.page > 1),
                ("Older", link, page.more && page.page < u16::MAX),
            ],
        );
        if newer {
            return page.page.checked_sub(1);
        }
        if older {
            return page.page.checked_add(1);
        }
    }
    button(ui, density, "Recent only", link, true)
        .clicked()
        .then_some(0)
}

/// A device and those of its sessions that the page shows.
struct Shown<'a> {
    device: &'a RosterDevice<'a>,
    rows: Vec<&'a RosterRow<'a>>,
    history: Option<togle_session::SessionPage>,
}

/// The layout for this width.
#[derive(Clone, Copy)]
struct Look {
    compact: bool,
    /// The status stands below the words.
    stacked: bool,
    columns: usize,
    /// The room at both sides of a row.
    side: f32,
}

impl Look {
    fn of(width: f32) -> Self {
        let compact = width <= 390.;
        let columns = if width >= 800. { 2 } else { 1 };
        Self {
            compact,
            stacked: width / (columns as f32) < 360.,
            columns,
            side: if compact { 11. } else { 15. },
        }
    }
}

fn many(count: usize, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

fn counts(devices: &[RosterDevice<'_>], now: u64) -> [usize; 4] {
    let mut counts = [0; 4];
    for device in devices {
        for row in &device.rows {
            SessionFilter::count(&mut counts, device.status(row), row.updated, now);
        }
    }
    counts
}

/// The line under the name of the page.
pub fn roster_summary(devices: &[RosterDevice<'_>]) -> String {
    if devices.is_empty() {
        return "Your computers and servers".into();
    }
    let sessions = devices.iter().map(|device| device.rows.len()).sum();
    let online = devices.iter().filter(|device| device.answers()).count();
    if online == devices.len() {
        format!(
            "{} · {} online",
            many(sessions, "session"),
            many(online, "device")
        )
    } else if online > 0 {
        format!("{online} of {} devices online", devices.len())
    } else {
        many(devices.len(), "paired device")
    }
}

impl Roster {
    /// `channel` is the kind of this app, such as "dev".
    pub fn show<'a>(
        &mut self,
        ui: &mut Ui,
        devices: &'a [RosterDevice<'a>],
        channel: &str,
        now: u64,
    ) -> Option<RosterPress<'a>> {
        let mut press = None;
        if !devices.is_empty() {
            let retry = self.usage.phone(ui, devices, now / 1000);
            press = retry.map(RosterPress::Usage);
        }
        let counts = counts(devices, now);
        if counts[0] > 0 || !self.query.is_empty() {
            self.search(ui);
        }
        if counts[0] > 0 {
            self.chips(ui, counts);
        }
        // Without a session the devices stay in view.
        let filter = if counts[0] > 0 {
            self.filter
        } else {
            SessionFilter::All
        };
        let term = self.query.trim().to_lowercase();
        let mut shown = shown(devices, filter, &term, now);
        let found = shown.iter().any(|entry| !entry.rows.is_empty());
        let look = Look::of(ui.ctx().content_rect().width());
        if self.priority {
            for status in SessionStatus::ORDER {
                press = section(ui, &shown, status, look).or(press);
            }
            shown.retain(|entry| {
                entry.rows.is_empty()
                    || entry.device.link == DeviceLink::Update
                    || entry.history.is_some()
            });
            for entry in &mut shown {
                entry.rows.clear();
            }
        }
        let help = UpdateHelp::of(channel);
        let mut draw = |ui: &mut Ui, entry: &Shown<'a>| {
            let pressed = card::show(ui, entry, &mut self.folded, look, help);
            press = pressed.or(press);
        };
        if look.columns == 1 {
            for entry in &shown {
                draw(ui, entry);
            }
        } else {
            for pair in shown.chunks(look.columns) {
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.x = 18.;
                    ui.columns(look.columns, |columns| {
                        for (column, entry) in columns.iter_mut().zip(pair) {
                            draw(column, entry);
                        }
                    });
                });
            }
        }
        if !term.is_empty() && !found {
            if empty(ui, "No matching sessions", "Clear search") {
                self.query.clear();
            }
        } else if filter != SessionFilter::All && counts[filter as usize] == 0 {
            let text = match filter {
                SessionFilter::Recent => "No sessions updated in the last day.",
                SessionFilter::Waiting => "No agents waiting",
                _ => "No agents working",
            };
            if empty(ui, text, "Show all agents") {
                self.filter = SessionFilter::All;
            }
        }
        press
    }

    fn search(&mut self, ui: &mut Ui) {
        const TALL: f32 = 46.;
        let colors = palette(ui.visuals());
        let edge = Stroke::new(1_f32, colors.line);
        let label = if self.priority {
            "By device"
        } else {
            "By priority"
        };
        let words = Passage::new(ui, label, semibold(13.), colors.accent, 16., f32::INFINITY);
        let order = 2. + 12. + 15. + 6. + words.width().ceil() + 12.;
        let (id, line) = ui.allocate_space(vec2(ui.available_width(), TALL));
        let field = Rect::from_min_size(line.min, vec2(line.width() - order - 8., TALL));
        let button = Rect::from_min_max(pos2(line.right() - order, line.top()), line.max);

        let editor = id.with("find-agent");
        let around = ui.interact(field, id.with("around"), Sense::click());
        ui.painter()
            .rect(field, 12, colors.surface, edge, StrokeKind::Inside);
        let mut inside = field.shrink2(vec2(14., 1.));
        let clears = !self.query.is_empty();
        if clears {
            inside.max.x -= 17. + 6.;
        }
        let mut find = ui.new_child(UiBuilder::new().max_rect(inside));
        let hint = RichText::new("Search sessions").color(colors.muted);
        let response = find.add(
            TextEdit::singleline(&mut self.query)
                .id(editor)
                .hint_text(hint)
                .font(FontId::proportional(14.))
                .char_limit(256)
                .margin(Margin::ZERO)
                .frame(false)
                .vertical_align(Align::Center)
                .desired_width(inside.width())
                .min_size(inside.size()),
        );
        #[cfg(feature = "terminal-accessibility")]
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_label("Search agents"));
        if around.clicked() {
            response.request_focus();
        }
        focus(ui, &response, field, 12);
        if clears {
            let middle = pos2(field.right() - 14. - 8.5, field.center().y);
            let place = Rect::from_center_size(middle, vec2(37., 44.));
            let clear = ui.interact(place, id.with("clear"), Sense::click());
            clear.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Clear search"));
            let cross = Rect::from_center_size(middle, Vec2::splat(17.));
            Icon::Close.paint(ui, cross, colors.muted);
            if clear.clicked() {
                self.query.clear();
            }
        }

        let response = ui.interact(button, id.with("order"), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
        let fill = if self.priority || response.is_pointer_button_down_on() {
            colors.accent_soft
        } else {
            colors.surface
        };
        ui.painter()
            .rect(button, 12, fill, edge, StrokeKind::Inside);
        let middle = button.center().y;
        let mark = pos2(button.left() + 13. + 7.5, middle);
        let mark = Rect::from_center_size(mark, Vec2::splat(15.));
        if self.priority {
            Icon::Computer.paint(ui, mark, colors.accent);
        } else {
            alert(ui, mark, colors.accent);
        }
        words.paint(ui, pos2(mark.right() + 6., middle - 8.));
        focus(ui, &response, button, 12);
        if response.clicked() {
            self.priority = !self.priority;
        }
    }

    fn chips(&mut self, ui: &mut Ui, counts: [usize; 4]) {
        let colors = palette(ui.visuals());
        let pad = if Look::of(ui.ctx().content_rect().width()).compact {
            9.
        } else {
            15.
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(7.);
            for (filter, count) in SessionFilter::ALL.into_iter().zip(counts) {
                let chosen = self.filter == filter;
                let (label, name) = if filter == SessionFilter::All {
                    (String::new(), "All agents".to_owned())
                } else {
                    (format!(" {count}"), filter.label().to_owned())
                };
                let ink = if chosen { colors.accent } else { colors.muted };
                let part = |text: &str, ink| {
                    Passage::new(ui, text, semibold(13.), ink, 16., f32::INFINITY)
                };
                let words = part(&name, ink);
                let number = part(&label, ink.gamma_multiply(0.8));
                let width = 2. + 2. * pad + words.width() + number.width();
                let size = vec2(width.ceil(), 48.);
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                let name = name + &label;
                response.widget_info(|| {
                    WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), chosen, &name)
                });
                let (fill, edge) = if chosen {
                    (colors.accent_soft, colors.accent)
                } else if response.is_pointer_button_down_on() {
                    (colors.raised, colors.line)
                } else {
                    (colors.surface, colors.line)
                };
                let edge = Stroke::new(1_f32, edge);
                ui.painter().rect(rect, 24, fill, edge, StrokeKind::Inside);
                let start = pos2(rect.left() + 1. + pad, rect.center().y - 8.);
                let next = start + vec2(words.width(), 0.);
                words.paint(ui, start);
                number.paint(ui, next);
                focus(ui, &response, rect, 24);
                if response.clicked() {
                    self.filter = filter;
                }
            }
        });
        ui.add_space(7.);
    }
}

/// Devices with sessions come first, then those that answer, then by name.
fn shown<'a>(
    devices: &'a [RosterDevice<'a>],
    filter: SessionFilter,
    term: &str,
    now: u64,
) -> Vec<Shown<'a>> {
    let mut ordered: Vec<_> = devices.iter().collect();
    ordered.sort_by_cached_key(|device| {
        let empty = device.rows.is_empty();
        (empty, !device.answers(), device.name.to_lowercase())
    });
    let entries = ordered.into_iter().map(|device| {
        let rows = device.rows.iter().filter(|row| {
            let words = [device.name, row.program, row.folder, row.title];
            let words = words.into_iter().chain(row.account);
            filter.matches(device.status(row), row.updated, now)
                && (term.is_empty()
                    || words
                        .collect::<Vec<_>>()
                        .join(" ")
                        .to_lowercase()
                        .contains(term))
        });
        Shown {
            device,
            rows: rows.collect(),
            history: device.history.filter(|_| filter == SessionFilter::All),
        }
    });
    let whole = term.is_empty() && filter == SessionFilter::All;
    let stays = |entry: &Shown<'_>| {
        whole
            || !entry.rows.is_empty()
            || entry.device.link == DeviceLink::Update
            || entry.history.is_some()
    };
    entries.filter(stays).collect()
}

/// The sessions of every device that stand the same way.
fn section<'a>(
    ui: &mut Ui,
    shown: &[Shown<'a>],
    status: SessionStatus,
    look: Look,
) -> Option<RosterPress<'a>> {
    let rows: Vec<_> = shown
        .iter()
        .flat_map(|entry| entry.rows.iter().map(|row| (entry.device, *row)))
        .filter(|(device, row)| device.status(row) == status)
        .collect();
    if rows.is_empty() {
        return None;
    }
    panel(ui, 14, |ui| {
        let muted = palette(ui.visuals()).muted;
        let text = format!("{} · {}", status.heading(), rows.len()).to_uppercase();
        let (id, place) = ui.allocate_space(vec2(ui.available_width(), 14. + 15. + 14.));
        let mut style = super::lines::format(semibold(12.), muted, 15.);
        style.extra_letter_spacing = 0.84;
        let job = egui::text::LayoutJob::single_section(text, style);
        let words = Passage::styled(ui, job, semibold(12.), muted);
        words.show(ui, place.min + vec2(16., 14.), id);
        let count = rows.len();
        let mut press = None;
        for (index, (device, row)) in rows.into_iter().enumerate() {
            let place = row::Place {
                look,
                named: true,
                last: index + 1 == count,
            };
            press = row::show(ui, device, row, place).or(press);
        }
        press
    })
}

/// What stands in the place of the sessions. Returns whether someone pressed
/// its button.
fn empty(ui: &mut Ui, text: &str, action: &str) -> bool {
    let colors = palette(ui.visuals());
    Frame::NONE
        .fill(colors.surface)
        .stroke(Stroke::new(1_f32, colors.line))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(18, 26))
        .show(ui, |ui| {
            let width = ui.available_width();
            ui.set_min_width(width);
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.y = 10.;
                let words = tight(ui, text, display(20.), (24., -0.5), width);
                let size = vec2(words.width().ceil(), words.height());
                let (id, place) = ui.allocate_space(size);
                words.show(ui, place.min, id);
                let button = Face::action(ui, Density::Touch, action, ButtonStyle::Secondary);
                button.show(ui, true).clicked()
            })
            .inner
        })
        .inner
}

/// The mark for "By priority".
fn alert(ui: &Ui, place: Rect, ink: egui::Color32) {
    let side = place.width();
    let stroke = Stroke::new(side / 10., ink);
    let center = place.center();
    let painter = ui.painter();
    painter.circle_stroke(center, side * 0.42, stroke);
    painter.line_segment(
        [
            center - vec2(0., side * 0.18),
            center + vec2(0., side * 0.04),
        ],
        stroke,
    );
    painter.circle_filled(center + vec2(0., side * 0.18), side * 0.06, ink);
}
