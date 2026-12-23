//! One account: its name, what it used in a week, and a bar for every limit
//! with the time until it starts again. The sidebar and the phone draw the
//! same row, each in its own sizes.
use super::{compact, countdown, current, exact, money, side, window_label};
use crate::{
    theme::{palette, semibold},
    ui::{
        Density, Icon,
        lines::{Passage, format, paragraph},
        phone_page::{focus, fold_arrow, rule},
    },
};
use egui::{
    Color32, FontId, Frame, Id, Margin, Pos2, Rect, Sense, Ui, Vec2, WidgetInfo, WidgetType, pos2,
    text::LayoutJob, vec2,
};
use togle_session::ProfileUsage;

/// What an account says, before and after a press on its row.
#[derive(Debug, PartialEq)]
pub(super) struct Reading {
    pub name: String,
    /// The name for a narrow row. The mark beside it shows the program.
    pub account: String,
    /// The same figure in fewer and fewer words. Nothing for an account that
    /// only reports its limits.
    pub summary: Vec<String>,
    pub partial: bool,
    pub limits: Vec<Limit>,
    /// What a press on the row adds.
    pub details: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub(super) struct Limit {
    pub label: String,
    pub used: u16,
    /// "Resets in 5d 5h".
    pub reset: Option<String>,
}

impl Reading {
    pub fn of(density: Density, profile: &ProfileUsage, now: u64) -> Self {
        let limits: Vec<_> = current(profile.limits.iter(), now)
            .into_iter()
            .map(|window| Limit {
                label: window_label(window),
                used: window.used_percent.min(100),
                reset: window
                    .resets_at
                    .map(|at| format!("Resets in {}", countdown(at.saturating_sub(now)))),
            })
            .collect();
        let summary = match profile.weekly_tokens.map(compact) {
            Some(tokens) => {
                let forms: &[&str] = match density {
                    Density::Desktop => &[" tokens · 7d", " · 7d", ""],
                    Density::Touch => &[" tokens · Last 7 days", " tokens · 7d"],
                };
                forms.iter().map(|form| tokens.clone() + form).collect()
            }
            None if limits.is_empty() => vec!["Not reported".into(), "No data".into()],
            None => Vec::new(),
        };
        let partial = profile.partial && profile.weekly_tokens.is_some();
        let mut details = Vec::new();
        if let Some(tokens) = profile.weekly_tokens.filter(|&tokens| tokens >= 10_000) {
            details.push(format!("{} tokens · Last 7 days", exact(tokens.into())));
        }
        if partial {
            let why = "Some records could not be read, so the real number may be higher.";
            details.push(why.into());
        }
        let costs = profile.session_costs.iter();
        details.extend(costs.map(|cost| format!("Session · {}", money(cost))));
        let provider = profile.provider.label();
        let named = !profile.name.is_empty() && profile.name != provider;
        let account = if named { &profile.name } else { provider };
        Self {
            name: if named {
                format!("{provider} · {account}")
            } else {
                provider.to_owned()
            },
            account: account.to_owned(),
            summary,
            partial,
            limits,
            details,
        }
    }

    /// The whole row for a screen reader.
    #[cfg(feature = "terminal-accessibility")]
    fn spoken(&self) -> String {
        let mut parts: Vec<String> = self.summary.first().cloned().into_iter().collect();
        if self.partial {
            parts.push("Partial".into());
        }
        for limit in &self.limits {
            parts.push(format!("{} {}% used", limit.label, limit.used));
            parts.extend(limit.reset.clone());
        }
        parts.join(" · ")
    }
}

fn tone(ui: &Ui, percent: u16) -> Color32 {
    let colors = palette(ui.visuals());
    match percent {
        95.. => colors.danger,
        80.. => colors.wait,
        _ => colors.accent,
    }
}

/// The sizes of a row.
struct Look {
    mark: f32,
    gap: f32,
    name: (f32, f32),
    meta: (f32, f32),
    arrow: f32,
    /// The room above and below.
    pad: f32,
    least: f32,
}

impl Look {
    const fn of(density: Density) -> Self {
        match density {
            Density::Desktop => Self {
                mark: 16.,
                gap: 8.,
                name: (12.5, 17.),
                meta: (11.5, 15.),
                arrow: 12.,
                pad: 9.,
                least: 0.,
            },
            Density::Touch => Self {
                mark: 29.,
                gap: 9.,
                name: (14., 19.),
                meta: (12., 17.),
                arrow: 13.,
                pad: 10.,
                least: 58.,
            },
        }
    }

    fn quiet(&self) -> FontId {
        FontId::proportional(self.meta.0)
    }
}

/// The room between the parts of a row, one below the other.
const APART: f32 = 7.;
/// The room between a limit's words and its bar, and the height of the bar.
const BAR: (f32, f32) = (4., 4.);

/// The words over the bar of one limit.
struct Meter {
    words: Passage,
    reset: Option<Passage>,
    used: u16,
}

impl Meter {
    fn new(ui: &Ui, look: &Look, limit: &Limit, width: f32) -> Self {
        let colors = palette(ui.visuals());
        let line = look.meta.1;
        let mut words = LayoutJob::default();
        let quiet = format(look.quiet(), colors.muted, line);
        words.append(&format!("{} ", limit.label), 0., quiet);
        // A narrow row has no room for a word that the full bar also says.
        let used = if width >= 210. { " used" } else { "" };
        let strong = format(semibold(look.meta.0), colors.ink, line);
        words.append(&format!("{}%{used}", limit.used), 0., strong);
        words.wrap.max_width = width;
        let reset = limit.reset.as_deref();
        let reset =
            reset.map(|words| Passage::new(ui, words, look.quiet(), colors.muted, line, width));
        Self {
            words: Passage::styled(ui, words, look.quiet(), colors.muted),
            reset,
            used: limit.used,
        }
    }

    /// Whether the time fits beside the label.
    fn fits(&self, width: f32) -> bool {
        let reset = self.reset.as_ref().map_or(0., |reset| 8. + reset.width());
        self.words.width() + reset <= width
    }

    fn height(&self, stacked: bool) -> f32 {
        let below = self.reset.as_ref().filter(|_| stacked);
        self.words.height() + below.map_or(0., Passage::height) + BAR.0 + BAR.1
    }

    fn paint(self, ui: &Ui, place: Rect, stacked: bool) {
        let label = self.words.height();
        self.words.paint(ui, place.min);
        if let Some(reset) = self.reset {
            let start = if stacked {
                pos2(place.left(), place.top() + label)
            } else {
                pos2(place.right() - reset.width(), place.top())
            };
            reset.paint(ui, start);
        }
        let start = pos2(place.left(), place.bottom() - BAR.1);
        let track = Rect::from_min_size(start, vec2(place.width(), BAR.1));
        ui.painter()
            .rect_filled(track, 2, palette(ui.visuals()).line);
        let mut used = track;
        used.set_width(track.width() * f32::from(self.used) / 100.);
        ui.painter().rect_filled(used, 2, tone(ui, self.used));
    }
}

/// Where a row is and what it belongs to.
pub(super) struct Place<'a> {
    pub id: Id,
    /// Empty for the only device on the page.
    pub device: &'a str,
    /// A line parts it from what is above.
    pub ruled: bool,
    pub open: bool,
}

/// One account. Returns whether someone pressed it.
pub(super) fn row(
    ui: &mut Ui,
    density: Density,
    place: &Place<'_>,
    profile: &ProfileUsage,
    now: u64,
) -> bool {
    let look = Look::of(density);
    let colors = palette(ui.visuals());
    let reading = Reading::of(density, profile, now);
    let folds = !reading.details.is_empty();
    let width = ui.available_width();
    let side = side(density, width);
    let inside = width - 2. * side;
    let beside = look.mark + look.gap;
    let end = if folds { look.gap + look.arrow } else { 0. };
    let room = (inside - beside - end).max(1.);

    let (size, line) = look.name;
    let written = |words: &str, width: f32| {
        let font = semibold(size);
        Passage::clamped(ui, words, font, colors.ink, line, width, 1)
    };
    let shortened = written(&reading.name, f32::INFINITY).width() > room;
    let name = if shortened {
        written(&reading.account, room)
    } else {
        written(&reading.name, room)
    };
    let summary = summary(ui, &look, &reading, room);
    let words = name.height() + summary.as_ref().map_or(0., |words| 2. + words.height());
    let head = words.max(look.mark);

    // The bars stand below the words. A narrow row gives them all its room.
    let indent = if inside - beside >= 150. { beside } else { 0. };
    let column = (inside - indent).max(1.);
    let meters = reading.limits.iter();
    let meters: Vec<_> = meters
        .map(|limit| Meter::new(ui, &look, limit, column))
        .collect();
    let stacked = !meters.iter().all(|meter| meter.fits(column));
    let bars = meters.iter().map(|meter| APART + meter.height(stacked));
    let used = head + bars.sum::<f32>();
    let height = (2. * look.pad + used).max(look.least);
    let (_, rect) = ui.allocate_space(vec2(width, height));

    let sense = if folds {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, place.id, sense);
    let about = if profile.limits.is_empty() {
        "usage"
    } else {
        "account limits"
    };
    let label = if place.device.is_empty() {
        format!("{} {about}", reading.name)
    } else {
        format!("{} {about} on {}", reading.name, place.device)
    };
    let kind = if folds {
        WidgetType::CollapsingHeader
    } else {
        WidgetType::Label
    };
    response.widget_info(|| WidgetInfo::selected(kind, ui.is_enabled(), place.open, &label));
    #[cfg(feature = "terminal-accessibility")]
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_description(reading.spoken()));
    let lit = match density {
        Density::Desktop => folds && response.hovered(),
        Density::Touch => response.is_pointer_button_down_on(),
    };
    if lit && density == Density::Desktop {
        let place = rect.shrink2(vec2(4., 3.));
        ui.painter().rect_filled(place, 6, colors.raised);
    } else if lit {
        ui.painter().rect_filled(rect, 0, colors.raised);
    }
    if place.ruled {
        rule(ui, rect.shrink2(vec2(side, 0.)));
    }

    let start = rect.min + vec2(side, (height - used) / 2.);
    let middle = start.y + head / 2.;
    match density {
        // The small mark belongs to the name.
        Density::Desktop => {
            let center = pos2(start.x + look.mark / 2., start.y + line / 2.);
            let place = Rect::from_center_size(center, Vec2::splat(look.mark));
            Icon::from(profile.provider).paint(ui, place, colors.ink);
        }
        Density::Touch => {
            let center = pos2(start.x + look.mark / 2., middle);
            tile(ui, Icon::from(profile.provider), center, look.mark);
        }
    }
    let text = pos2(start.x + beside, middle - words / 2.);
    let below = text + vec2(0., name.height() + 2.);
    name.paint(ui, text);
    if let Some(summary) = summary {
        summary.paint(ui, below);
    }
    if folds {
        let center = pos2(rect.right() - side - look.arrow / 2., middle);
        fold_arrow(ui, place.id, center, look.arrow, place.open);
    }
    let mut top = start.y + head;
    for meter in meters {
        let size = vec2(column, meter.height(stacked));
        let place = Rect::from_min_size(pos2(start.x + indent, top + APART), size);
        top = place.bottom();
        meter.paint(ui, place, stacked);
    }
    focus(ui, &response, rect, 6);

    if place.open && folds {
        let margin = Margin {
            left: (side + indent) as i8,
            right: side as i8,
            top: 0,
            bottom: look.pad as i8,
        };
        Frame::NONE.inner_margin(margin).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.;
            for line in &reading.details {
                paragraph(ui, line, look.quiet(), colors.muted, look.meta.1);
            }
        });
    }
    let pressed = response.clicked();
    if shortened {
        response.on_hover_text(&reading.name);
    }
    pressed
}

/// The words below the name, as many as fit in one line.
fn summary(ui: &Ui, look: &Look, reading: &Reading, room: f32) -> Option<Passage> {
    let colors = palette(ui.visuals());
    let quiet = |ink| format(look.quiet(), ink, look.meta.1);
    let job = |words: &str, between: &str, width: f32| {
        let mut job = LayoutJob::default();
        job.append(words, 0., quiet(colors.muted));
        if !between.is_empty() {
            job.append(&format!("{between}Partial"), 0., quiet(colors.wait));
        }
        job.wrap.max_width = width;
        Passage::styled(ui, job, look.quiet(), colors.muted)
    };
    let fits = |words: &str, between: &str| job(words, between, f32::INFINITY).width() <= room;
    let mut forms = reading.summary.iter();
    let words = forms.find(|words| fits(words, ""));
    let words = words.or(reading.summary.last())?;
    let between = match reading.partial {
        false => "",
        true if fits(words, " · ") => " · ",
        true => "\n",
    };
    Some(job(words, between, room))
}

/// A mark on a tile, as the phone shows it.
pub(super) fn tile(ui: &Ui, icon: Icon, center: Pos2, side: f32) {
    let colors = palette(ui.visuals());
    let tile = Rect::from_center_size(center, Vec2::splat(side));
    let radius = (side * 0.28).round() as u8;
    ui.painter().rect_filled(tile, radius, colors.raised);
    let icon_side = Vec2::splat((side * 0.64).round());
    icon.paint(ui, Rect::from_center_size(center, icon_side), colors.ink);
}
