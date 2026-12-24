//! One session. A tap opens its terminal when this phone may, and its
//! conversation has a button of its own then.
use super::{DeviceLink, Look, RosterDevice, RosterPress, RosterRow};
use crate::{
    theme::{palette, semibold},
    ui::{
        Density, Icon, SessionStatus,
        activity::local_time,
        lines::{Passage, format},
        phone_page::{focus, rule, tight},
    },
};
use egui::{
    CornerRadius, FontId, Rect, Sense, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType, pos2,
    text::LayoutJob, vec2,
};

/// The button for the conversation.
const CHAT: f32 = 44.;
/// The middle of what stands at the end of a row, from the end of its words.
const TAIL: f32 = 9.;

pub(super) struct Place {
    pub look: Look,
    /// Rows of several devices stand together, so each names its own.
    pub named: bool,
    /// It ends at the round corners of its card.
    pub last: bool,
}

pub(super) fn show<'a>(
    ui: &mut Ui,
    device: &'a RosterDevice<'a>,
    row: &'a RosterRow<'a>,
    place: Place,
) -> Option<RosterPress<'a>> {
    let colors = palette(ui.visuals());
    let Look { compact, side, .. } = place.look;
    let (mark, gap, size) = if compact {
        (27., 8., 14.)
    } else {
        (31., 10., 15.)
    };
    let status = device.status(row);
    // Nobody knows how it stands until its device answers.
    let pill = (device.link != DeviceLink::Connecting).then(|| {
        let says = row.says.as_deref();
        let words = says.filter(|_| status != SessionStatus::Offline);
        words.unwrap_or(status.word(Density::Touch))
    });
    let pill_width = pill.map_or(0., |words| status.width_of(ui, Density::Touch, words));
    let stacked =
        place.look.stacked || matches!(status, SessionStatus::Watching | SessionStatus::Ready);
    let both = row.chat && row.terminal;
    let tail = if both {
        TAIL + CHAT / 2.
    } else if compact {
        0.
    } else {
        15. + gap
    };
    let width = ui.available_width();
    let mut room = width - 2. * side - mark - gap - tail;
    if pill.is_some() && !stacked {
        room -= pill_width + gap;
    }

    let title = tight(ui, row.title, semibold(size), (20., -0.35), room);
    let meta = FontId::proportional(12.);
    let context = [
        Some(row.program),
        place.named.then_some(device.name),
        Some(row.folder),
        row.elsewhere.then_some("terminal"),
    ];
    let context: Vec<_> = context
        .into_iter()
        .flatten()
        .filter(|words| !words.trim().is_empty())
        .collect();
    let context = context.join(" · ");
    let mut job = LayoutJob::default();
    if let Some(account) = row.account {
        job.append(account, 0., format(semibold(12.), colors.accent, 17.));
        job.append(" · ", 0., format(meta.clone(), colors.muted, 17.));
    }
    job.append(&context, 0., format(meta.clone(), colors.muted, 17.));
    job.wrap.max_width = room.max(1.);
    let context = Passage::styled(ui, job, meta.clone(), colors.muted);
    let updated = local_time(Some(row.updated))
        .map(|time| time.format("Updated %b %-d, %Y, %H:%M").to_string());
    let time = updated
        .as_deref()
        .map(|time| Passage::new(ui, time, meta, colors.muted, 17., room));
    let below = pill.is_some() && stacked;
    let text = title.height()
        + 3.
        + context.height()
        + time.as_ref().map_or(0., Passage::height)
        + if below { 5. + 22. } else { 0. };
    let height = (1. + 22. + text).max(65.);

    let (_, rect) = ui.allocate_space(vec2(width, height));
    let id = ui.id().with(("session", device.id, row.key));
    let mut main = rect;
    if both {
        main.max.x -= side + tail;
    }
    let works = row.chat || row.terminal;
    let sense = if works {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(main, id, sense);
    let label = format!("{} on {} · {}", row.title, device.name, status.heading());
    response
        .widget_info(|| WidgetInfo::labeled(WidgetType::Button, works && ui.is_enabled(), &label));
    #[cfg(feature = "terminal-accessibility")]
    {
        let parts = [
            row.account,
            Some(row.program),
            Some(row.folder),
            row.elsewhere.then_some("terminal"),
            pill,
            updated.as_deref(),
        ];
        let parts: Vec<_> = parts
            .into_iter()
            .flatten()
            .filter(|words| !words.trim().is_empty())
            .collect();
        let parts = parts.join(" · ");
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_description(parts.as_str()));
    }
    let open = |chat| {
        Some(RosterPress::Open {
            device: device.id,
            key: row.key,
            chat,
        })
    };
    let mut press = None;
    if works && response.clicked() {
        press = open(!row.terminal);
    }
    let middle = rect.center().y;
    let end = rect.right() - side - TAIL;
    let chat = Rect::from_center_size(pos2(end, middle), Vec2::splat(CHAT));
    let chat = chat.intersect(rect);
    let read = both.then(|| ui.interact(chat, id.with("chat"), Sense::click()));
    if let Some(read) = &read {
        read.widget_info(|| {
            WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), "View conversation")
        });
        #[cfg(feature = "terminal-accessibility")]
        ui.ctx()
            .accesskit_node_builder(read.id, |node| node.set_description(label.as_str()));
        if read.clicked() {
            press = open(true);
        }
    }
    if !ui.is_rect_visible(rect) {
        return press;
    }

    let corner = if place.last { 13 } else { 0 };
    let down = |response: &egui::Response| response.is_pointer_button_down_on();
    if row.opening || down(&response) {
        let corners = CornerRadius {
            sw: corner,
            se: corner,
            ..CornerRadius::ZERO
        };
        ui.painter().rect_filled(rect, corners, colors.raised);
    }
    rule(ui, rect);
    let badge = pos2(rect.left() + side + mark / 2., middle);
    let badge = Rect::from_center_size(badge, Vec2::splat(mark));
    let radius = (mark * 0.28).round() as u8;
    ui.painter().rect_filled(badge, radius, colors.raised);
    let drawn = (mark * 0.64).round();
    let drawn = Rect::from_center_size(badge.center(), Vec2::splat(drawn));
    match row.provider {
        Some(provider) => Icon::from(provider).paint(ui, drawn, colors.ink),
        None => {
            let letter = row.program.trim().chars().next();
            let letter: String = letter.into_iter().flat_map(char::to_uppercase).collect();
            let letter = Passage::new(ui, letter, semibold(13.), colors.ink, 16., mark);
            let start = badge.center() - vec2(letter.width(), 16.) / 2.;
            letter.paint(ui, start);
        }
    }
    let left = badge.right() + gap;
    let mut top = middle - text / 2.;
    for (words, space) in [(Some(title), 3.), (Some(context), 0.), (time, 0.)] {
        if let Some(words) = words {
            let next = top + words.height() + space;
            words.paint(ui, pos2(left, top));
            top = next;
        }
    }
    if let Some(words) = pill {
        let start = if stacked {
            pos2(left, top + 5.)
        } else {
            pos2(rect.right() - side - tail - pill_width, middle - 11.)
        };
        let place = Rect::from_min_size(start, vec2(pill_width, 22.));
        let mut child = ui.new_child(UiBuilder::new().max_rect(place).id_salt(id.with("status")));
        status.pill_saying(&mut child, Density::Touch, words);
    }
    if let Some(read) = read {
        if down(&read) {
            ui.painter().rect_filled(chat, 9, colors.accent_soft);
        }
        let place = Rect::from_center_size(pos2(end, middle), Vec2::splat(18.));
        Icon::Chat.paint(ui, place, colors.accent);
        focus(ui, &read, chat, 9);
    } else if !compact && works {
        let place = pos2(rect.right() - side - 7.5, middle);
        let place = Rect::from_center_size(place, Vec2::splat(15.));
        Icon::Right.paint(ui, place, colors.muted);
    }
    focus(ui, &response, main, corner);
    press
}
