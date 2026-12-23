//! Every recording that this computer keeps, with play and remove.
use super::parts::{Sign, hint, ring, sheet_title};
use crate::{
    theme::{palette, semibold},
    ui::{
        Density, Dialog, Icon,
        glyph::Glyph,
        lines::Passage,
        page::{Compact, Face},
    },
};
use egui::{
    Align, Context, FontId, Id, Layout, Rect, Sense, Stroke, Ui, UiBuilder, WidgetInfo, WidgetType,
    pos2, vec2,
};
use togle_session::planner::{Recording, agenda::Clock};

#[derive(Default)]
pub struct RecordingsState {
    /// The recording that someone wants to remove.
    asking: Option<(u64, u64)>,
}

pub struct RecordingsView<'a> {
    pub clock: Clock,
    /// Nothing while the computer still looks.
    pub rows: Option<&'a [Recording]>,
    pub playing: Option<(u64, u64)>,
    pub busy: bool,
    pub problem: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordingEvent {
    Close,
    Play {
        meeting: u64,
        clip: u64,
    },
    Stop {
        meeting: u64,
    },
    Remove {
        meeting: u64,
        clip: u64,
    },
    /// Opens the meeting it belongs to.
    Open {
        meeting: u64,
    },
}

impl RecordingsView<'_> {
    pub fn show(self, ctx: &Context, state: &mut RecordingsState) -> Option<RecordingEvent> {
        let id = Id::new("meeting-recordings");
        let shown = Dialog::new(id, Density::Desktop)
            .sheet(410.)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                if sheet_title(ui, "Recordings") {
                    return Some(RecordingEvent::Close);
                }
                ui.add_space(13.);
                let mut event = None;
                if let Some(text) = self.problem {
                    super::parts::problem(ui, text);
                    ui.add_space(10.);
                }
                match self.rows {
                    None => hint(ui, "Loading recordings…"),
                    Some([]) => hint(
                        ui,
                        "No recordings yet. Choose Record audio during a meeting after everyone agrees.",
                    ),
                    Some(rows) => {
                        for (index, row) in rows.iter().enumerate() {
                            event = event.or(self.row(ui, row, index > 0, state));
                        }
                    }
                }
                event
            });
        if shown.inner.is_none() && shown.should_close() {
            return Some(RecordingEvent::Close);
        }
        shown.inner
    }

    fn row(
        &self,
        ui: &mut Ui,
        row: &Recording,
        line: bool,
        state: &mut RecordingsState,
    ) -> Option<RecordingEvent> {
        let colors = palette(ui.visuals());
        let key = (row.meeting, row.clip);
        let mut event = None;
        let size = vec2(ui.available_width(), 58.);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        if line {
            let line = Stroke::new(1_f32, colors.line);
            ui.painter().hline(rect.x_range(), rect.top() + 0.5, line);
        }
        let playing = self.playing == Some(key);
        let center = rect.left_center() + vec2(16., 0.);
        let place = Rect::from_center_size(center, vec2(32., 32.));
        let label = if playing {
            format!("Stop {}", row.title)
        } else {
            format!("Play {}", row.title)
        };
        let play = ui.interact(place, response.id.with("play"), Sense::click());
        play.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
        let fill = if playing || play.hovered() {
            colors.accent_soft
        } else {
            colors.raised
        };
        ui.painter().circle_filled(center, 16., fill);
        ring(ui, place, 16, &play);
        let sign = Rect::from_center_size(center, vec2(14., 14.));
        let icon = if playing { Icon::Pause } else { Icon::Play };
        icon.paint(ui, sign, colors.accent);
        if play.clicked() {
            event = Some(if playing {
                RecordingEvent::Stop {
                    meeting: row.meeting,
                }
            } else {
                RecordingEvent::Play {
                    meeting: row.meeting,
                    clip: row.clip,
                }
            });
        }
        let asking = state.asking == Some(key);
        let layout = Layout::right_to_left(Align::Center);
        let builder = UiBuilder::new().max_rect(rect).layout(layout);
        let mut end = ui.new_child(builder.id_salt(response.id));
        end.spacing_mut().item_spacing.x = 6.;
        if asking {
            let remove = Face::compact(&end, "Delete recording", Compact::Stop);
            if remove.show(&mut end, !self.busy).clicked() {
                state.asking = None;
                event = Some(RecordingEvent::Remove {
                    meeting: row.meeting,
                    clip: row.clip,
                });
            }
            let keep = Face::compact(&end, "Keep", Compact::Plain);
            if keep.show(&mut end, true).clicked() {
                state.asking = None;
            }
        } else {
            let name = format!("Remove recording {}", row.title);
            let (place, _) = end.allocate_exact_size(vec2(30., 30.), Sense::hover());
            let remove = super::parts::press(&end, place, response.id.with("remove"), &name);
            let over = remove.hovered() || remove.has_focus();
            if over {
                end.painter().rect_filled(place, 8, colors.raised);
            }
            let ink = if over { colors.danger } else { colors.muted };
            Sign::Glyph(Glyph::Trash).paint(&end, place.center(), 16., ink);
            ring(&end, place, 8, &remove);
            if remove.on_hover_text("Remove recording").clicked() {
                state.asking = Some(key);
            }
        }
        let left = rect.left() + 44.;
        let room = (end.min_rect().left() - 10. - left).max(20.);
        let title = row.title.as_str();
        let title = Passage::clamped(ui, title, semibold(13.), colors.ink, 18.2, room, 1);
        let seconds = row.seconds;
        let local = self.clock.local(row.at);
        let day = local.map(|at| at.format("%b %-d, %-I:%M %p · ").to_string());
        let detail = format!(
            "{}{}:{:02}",
            day.unwrap_or_default(),
            seconds / 60,
            seconds % 60
        );
        let small = FontId::proportional(12.);
        let detail = Passage::clamped(ui, detail, small, colors.muted, 16.8, room, 1);
        let words = Rect::from_min_size(pos2(left, rect.top() + 10.), vec2(title.width(), 18.2));
        let open = super::parts::press(ui, words, response.id.with("open"), &row.title);
        ring(ui, words.expand(2.), 4, &open);
        let title = if open.hovered() {
            title.tinted(colors.accent)
        } else {
            title
        };
        title.paint(ui, words.min);
        detail.show(ui, pos2(left, rect.top() + 31.), response.id.with("detail"));
        if open.clicked() {
            event = Some(RecordingEvent::Open {
                meeting: row.meeting,
            });
        }
        event
    }
}
