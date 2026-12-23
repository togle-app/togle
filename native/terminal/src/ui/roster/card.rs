//! One device with its sessions.
use super::{DeviceLink, Look, RosterDevice, RosterPress, RosterRow, Shown, UpdateHelp, row};
use crate::{
    theme::{display, palette, semibold},
    ui::{
        Density, Icon, SessionStatus,
        lines::Passage,
        page::{ButtonStyle, Face},
        phone_page::{focus, fold_arrow, panel, rule, tight},
    },
};
use egui::{
    CornerRadius, FontId, Id, OpenUrl, Rect, Response, Sense, Stroke, Ui, Vec2, WidgetInfo,
    WidgetType, pos2, vec2,
};
use std::collections::BTreeSet;

type Folded = BTreeSet<(String, String)>;

/// The corner of what fills the card to its border.
const INSIDE: u8 = 13;

/// Where the page remembers something about one part of a card.
fn part(ui: &Ui, device: &str, name: &str) -> Id {
    ui.id().with((device, name))
}

pub(super) fn show<'a>(
    ui: &mut Ui,
    entry: &Shown<'a>,
    folded: &mut Folded,
    look: Look,
    help: UpdateHelp,
) -> Option<RosterPress<'a>> {
    let device = entry.device;
    panel(ui, 14, |ui| {
        let key = (device.id.to_owned(), String::new());
        let open = !folded.contains(&key);
        if head(ui, device, open, look).clicked() {
            turn(folded, key);
        }
        if !open {
            return None;
        }
        let mut press = None;
        if entry.rows.is_empty() && (entry.history.is_none() || device.rows.is_empty()) {
            let text = match device.link {
                DeviceLink::Update => help.text(device.server),
                DeviceLink::Connecting => "Loading shared sessions…",
                DeviceLink::Offline => "Shared sessions appear when this device is online.",
                DeviceLink::Online => "No recent sessions shared.",
            };
            note(ui, part(ui, device.id, "note"), text);
        } else if !entry.rows.is_empty() {
            press = sessions(ui, entry, folded, look);
        }
        if device.link == DeviceLink::Online
            && let Some(history) = entry.history
            && let Some(page) = super::history_controls(ui, Density::Touch, history)
        {
            press = Some(RosterPress::History(device.id, page));
        }
        if device.starts && device.link == DeviceLink::Online && start(ui) {
            press = Some(RosterPress::Start(device.id));
        }
        if device.server && device.link == DeviceLink::Update {
            link(ui, part(ui, device.id, "link"), help);
        }
        press
    })
}

fn turn(folded: &mut Folded, key: (String, String)) {
    if !folded.remove(&key) {
        folded.insert(key);
    }
}

fn head(ui: &mut Ui, device: &RosterDevice<'_>, open: bool, look: Look) -> Response {
    const TILE: f32 = 39.;
    const GAP: f32 = 12.;
    const ARROW: f32 = 19.;
    let colors = palette(ui.visuals());
    let (ink, fill) = match (device.answers(), device.server) {
        (false, _) => (colors.muted, colors.raised),
        (true, true) => (colors.ok, colors.ok_soft),
        (true, false) => (colors.accent, colors.accent_soft),
    };
    let width = ui.available_width();
    let room = width - 2. * look.side - TILE - 2. * GAP - ARROW;
    let name = tight(ui, device.name, display(18.), (22., -0.45), room);
    let state = match device.link {
        DeviceLink::Online => "Online",
        DeviceLink::Offline => "Offline",
        DeviceLink::Connecting => "Connecting…",
        DeviceLink::Update => "Update required",
    };
    let role = if device.server { "Server" } else { "Computer" };
    let font = FontId::proportional(12.);
    let state = format!("{state} · {role}");
    let state = Passage::new(ui, state, font, colors.muted, 17., room - 12.);
    let text = name.height() + 3. + state.height();
    let height = (30. + text.max(TILE)).max(73.);
    let (id, rect) = ui.allocate_space(vec2(width, height));
    let id = part(ui, device.id, "head").with(id);
    let response = ui.interact(rect, id, Sense::click());
    let action = if open { "Collapse" } else { "Expand" };
    let label = format!("{action} sessions on {}", device.name);
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), open, &label));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    if response.is_pointer_button_down_on() {
        let below = if open { 0 } else { INSIDE };
        let corners = CornerRadius {
            nw: INSIDE,
            ne: INSIDE,
            sw: below,
            se: below,
        };
        ui.painter().rect_filled(rect, corners, colors.raised);
    }
    let middle = rect.center().y;
    let tile = pos2(rect.left() + look.side + TILE / 2., middle);
    let tile = Rect::from_center_size(tile, Vec2::splat(TILE));
    ui.painter().rect_filled(tile, 12, fill);
    let icon = Rect::from_center_size(tile.center(), Vec2::splat(19.));
    Icon::host(device.server).paint(ui, icon, ink);
    let left = tile.right() + GAP;
    let mut top = middle - text / 2.;
    let line = top + name.height() + 3.;
    name.show(ui, pos2(left, top), id.with("name"));
    top = line;
    let dot = pos2(left + 3., top + 8.5);
    if device.answers() {
        ui.painter().circle_filled(dot, 3., colors.ok);
    } else {
        let ring = Stroke::new(1_f32, colors.muted);
        ui.painter().circle_stroke(dot, 2.5, ring);
    }
    state.show(ui, pos2(left + 12., top), id.with("state"));
    let center = pos2(rect.right() - look.side - ARROW / 2., middle);
    fold_arrow(ui, id, center, ARROW, open);
    focus(ui, &response, rect, INSIDE);
    response
}

/// The sessions, under their folders when there are several. Those that wait
/// for someone come first.
fn sessions<'a>(
    ui: &mut Ui,
    entry: &Shown<'a>,
    folded: &mut Folded,
    look: Look,
) -> Option<RosterPress<'a>> {
    let device = entry.device;
    let folders: BTreeSet<_> = device.rows.iter().map(|row| row.folder).collect();
    let several = folders.len() > 1;
    let mut rows = entry.rows.clone();
    rows.sort_by_key(|row| device.status(row) != SessionStatus::Waiting);
    let mut groups: Vec<(&str, Vec<&RosterRow<'_>>)> = Vec::new();
    for row in rows {
        let folder = if several { row.folder } else { "" };
        match groups.iter_mut().find(|(name, _)| *name == folder) {
            Some((_, rows)) => rows.push(row),
            None => groups.push((folder, vec![row])),
        }
    }
    let ends = !((device.starts || entry.history.is_some()) && device.link == DeviceLink::Online);
    let count = groups.len();
    let mut press = None;
    for (index, (folder, rows)) in groups.into_iter().enumerate() {
        let last = ends && index + 1 == count;
        if !folder.is_empty() {
            let key = (device.id.to_owned(), folder.to_owned());
            let open = !folded.contains(&key);
            if folder_head(ui, device, folder, open, last).clicked() {
                turn(folded, key);
            }
            if !open {
                continue;
            }
        }
        let inside = rows.len();
        for (index, row) in rows.into_iter().enumerate() {
            let place = row::Place {
                look,
                named: false,
                last: last && index + 1 == inside,
            };
            press = row::show(ui, device, row, place).or(press);
        }
    }
    press
}

fn folder_head(
    ui: &mut Ui,
    device: &RosterDevice<'_>,
    folder: &str,
    open: bool,
    last: bool,
) -> Response {
    let colors = palette(ui.visuals());
    let width = ui.available_width();
    let room = width - 28. - 14. - 8.;
    let words = Passage::new(ui, folder, semibold(13.), colors.muted, 16., room);
    let height = (11. + words.height()).max(48.);
    let (_, rect) = ui.allocate_space(vec2(width, height));
    let id = part(ui, device.id, "folder").with(folder);
    let response = ui.interact(rect, id, Sense::click());
    let action = if open { "Collapse" } else { "Expand" };
    let label = format!("{action} {folder} on {}", device.name);
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), open, &label));
    if response.is_pointer_button_down_on() {
        let below = if last && !open { INSIDE } else { 0 };
        let corners = CornerRadius {
            sw: below,
            se: below,
            ..CornerRadius::ZERO
        };
        ui.painter().rect_filled(rect, corners, colors.raised);
    }
    rule(ui, rect);
    let middle = rect.center().y;
    let arrow = pos2(rect.left() + 14. + 7., middle);
    fold_arrow(ui, id, arrow, 14., open);
    let start = pos2(rect.left() + 14. + 14. + 8., middle - words.height() / 2.);
    words.paint(ui, start);
    focus(ui, &response, rect, 0);
    response
}

/// Words in the place of the sessions.
fn note(ui: &mut Ui, id: Id, text: &str) {
    let muted = palette(ui.visuals()).muted;
    let width = ui.available_width();
    let words = Passage::new(ui, text, FontId::proportional(13.), muted, 20., width - 30.);
    let (_, rect) = ui.allocate_space(vec2(width, 1. + 30. + words.height()));
    rule(ui, rect);
    words.show(ui, rect.min + vec2(15., 16.), id);
}

fn start(ui: &mut Ui) -> bool {
    let button = Face::action(ui, Density::Touch, "New session", ButtonStyle::Link);
    let button = button.named("New session on this device".into());
    let width = ui.available_width();
    let height = button.size.y;
    let (id, rect) = ui.allocate_space(vec2(width, 1. + 12. + height));
    rule(ui, rect);
    let corner = rect.min + vec2(12., 7.);
    let place = Rect::from_min_size(corner, vec2(width - 24., height));
    button.place(ui, id, place, true).clicked()
}

/// Leads to the version that a server needs.
fn link(ui: &mut Ui, id: Id, help: UpdateHelp) {
    let accent = palette(ui.visuals()).accent;
    let width = ui.available_width();
    let font = FontId::proportional(13.);
    let words = Passage::new(ui, help.label, font, accent, 20., width - 30.);
    let (_, rect) = ui.allocate_space(vec2(width, 30. + words.height()));
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Link, ui.is_enabled(), help.label));
    words.paint(ui, rect.min + vec2(15., 15.));
    focus(ui, &response, rect, INSIDE);
    if response.clicked() {
        ui.ctx().open_url(OpenUrl::new_tab(help.link));
    }
}
