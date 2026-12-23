//! The calls that were written down, under the meetings of today and in a search.
use super::parts::{group_label, press, quiet, ring, shade};
use crate::{
    theme::{palette, semibold},
    ui::{
        Answer, Answers, Density, MenuItem, dialog,
        lines::Passage,
        page::{ButtonStyle, Compact, Face, Words},
    },
};
use chrono::Datelike;
use egui::{FontId, Id, Popup, Rect, Sense, Ui, pos2, vec2};
use togle_session::{
    calls::{CallHit, CallRow, CallStatus, NotesState, speech, title},
    planner::agenda::Clock,
};

/// The calls that this computer keeps.
#[derive(Clone, Copy)]
pub struct CallList<'a> {
    pub clock: Clock,
    /// Nothing while the computer still reads them.
    pub calls: Option<&'a [CallRow]>,
    pub query: &'a str,
    /// Where the words of the query were said. Nothing while the computer still looks.
    pub hits: Option<&'a [CallHit]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallListEvent {
    Open {
        call: u64,
        /// At its transcript, where the words were found.
        said: bool,
    },
    Rename(u64),
    Remove(u64),
}

/// The name of a call. A call that nobody named says when it was.
pub fn call_title(row: &CallRow, clock: &Clock) -> String {
    if !row.title.trim().is_empty() && row.title != title::UNTITLED {
        return row.title.clone();
    }
    clock.local(row.started_at / 1000).map_or_else(
        || title::UNTITLED.to_owned(),
        |at| format!("Call on {}", at.format("%b %-d, %-I:%M %p")),
    )
}

/// `Today 2:05 PM`, `Yesterday`, a weekday within a week, or a date.
pub fn call_when(at: i64, clock: &Clock) -> String {
    let day = clock.day(at / 1000);
    let days = (clock.today() - day).num_days();
    match days {
        0 => format!("Today {}", clock.time(at / 1000)),
        1 => "Yesterday".into(),
        2..7 => day.format("%A").to_string(),
        _ if day.year() == clock.today().year() => day.format("%b %-d").to_string(),
        _ => day.format("%b %-d, %Y").to_string(),
    }
}

fn state(row: &CallRow) -> String {
    if row.status == CallStatus::Live {
        return "live".into();
    }
    let length = speech::length(row.duration());
    let rest = if row.status == CallStatus::Interrupted {
        "interrupted".to_owned()
    } else if row.names_to_confirm > 0 {
        let count = row.names_to_confirm;
        let names = if count == 1 { "name" } else { "names" };
        format!("{count} {names} to confirm")
    } else if row.notes == NotesState::Writing {
        "writing the notes".to_owned()
    } else {
        "done".to_owned()
    };
    format!("{length} · {rest}")
}

/// One row before it has a place.
struct Line {
    call: u64,
    title: String,
    detail: String,
    color: egui::Color32,
    said: Vec<String>,
    live: bool,
}

impl CallList<'_> {
    /// Whether the list says something, so the meetings above it don't have to.
    pub(super) fn shows_rows(self) -> bool {
        if self.query.trim().is_empty() {
            self.calls
                .is_some_and(|calls| calls.iter().any(|row| row.meeting.is_none()))
        } else {
            self.hits.is_some_and(|hits| !hits.is_empty())
        }
    }

    /// Shows the rows. `asking` is the call that someone wants to remove.
    pub fn show(self, ui: &mut Ui, asking: &mut Option<(u64, String)>) -> Option<CallListEvent> {
        let mut event = None;
        if self.query.trim().is_empty() {
            event = self.history(ui, asking);
        } else {
            group_label(ui, "Transcript matches", 18.);
            match self.hits {
                None => quiet(ui, "Searching…"),
                Some([]) => quiet(ui, "Nothing said in your recent calls has these words."),
                Some(hits) => {
                    for hit in hits {
                        event = event.or(self.found(ui, hit, asking));
                    }
                }
            }
        }
        event.or(remove(ui, asking))
    }

    fn history(self, ui: &mut Ui, asking: &mut Option<(u64, String)>) -> Option<CallListEvent> {
        let Some(calls) = self.calls else {
            quiet(ui, "Loading calls…");
            return None;
        };
        // The notes of a meeting are on its own page.
        let mut rows: Vec<&CallRow> = calls.iter().filter(|row| row.meeting.is_none()).collect();
        if calls.is_empty() {
            return empty(ui);
        }
        if rows.is_empty() {
            return None;
        }
        group_label(ui, "Call history", 18.);
        rows.sort_by_key(|row| {
            let live = row.status == CallStatus::Live;
            (!live, std::cmp::Reverse(row.started_at))
        });
        let mut event = None;
        for row in rows {
            let line = self.line(ui, row, Vec::new());
            event = event.or(draw(ui, line, asking));
        }
        event
    }

    fn line(self, ui: &Ui, row: &CallRow, said: Vec<String>) -> Line {
        let colors = palette(ui.visuals());
        let color = match row.status {
            CallStatus::Live => colors.accent,
            CallStatus::Interrupted => colors.muted,
            CallStatus::Ended if row.names_to_confirm > 0 => colors.wait,
            CallStatus::Ended if row.notes == NotesState::Writing => colors.accent,
            CallStatus::Ended => colors.ok,
        };
        Line {
            call: row.id,
            title: call_title(row, &self.clock),
            detail: format!(
                "{} · {}",
                call_when(row.started_at, &self.clock),
                state(row)
            ),
            color,
            said,
            live: row.status == CallStatus::Live,
        }
    }

    fn found(
        self,
        ui: &mut Ui,
        hit: &CallHit,
        asking: &mut Option<(u64, String)>,
    ) -> Option<CallListEvent> {
        let said: Vec<String> = hit
            .lines
            .iter()
            .take(3)
            .map(|line| format!("{}: {}", line.who, line.text))
            .collect();
        let row = self
            .calls
            .and_then(|calls| calls.iter().find(|row| row.id == hit.call));
        let line = if let Some(row) = row {
            self.line(ui, row, said)
        } else {
            Line {
                call: hit.call,
                title: hit.title.clone(),
                detail: call_when(hit.started_at, &self.clock),
                color: palette(ui.visuals()).ok,
                said,
                live: false,
            }
        };
        draw(ui, line, asking)
    }
}

fn empty(ui: &mut Ui) -> Option<CallListEvent> {
    let colors = palette(ui.visuals());
    group_label(ui, "Call history", 18.);
    let room = ui.available_width() - 16.;
    let title = Passage::new(ui, "No calls yet", semibold(13.), colors.ink, 18.2, room);
    let text = "Write down a call and it shows here, with its notes and who spoke.";
    let font = FontId::proportional(12.);
    let text = Passage::new(ui, text, font, colors.muted, 16.8, room);
    let size = vec2(ui.available_width(), title.height() + text.height() + 14.);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let at = rect.min + vec2(8., 4.);
    let below = at + vec2(0., title.height() + 2.);
    title.show(ui, at, response.id.with("title"));
    text.show(ui, below, response.id.with("text"));
    None
}

fn draw(ui: &mut Ui, line: Line, asking: &mut Option<(u64, String)>) -> Option<CallListEvent> {
    let colors = palette(ui.visuals());
    let width = ui.available_width();
    let remove =
        Face::compact(ui, "Remove", Compact::Quiet).named(format!("Remove {}", line.title));
    // The dot stands under the rails of the meetings.
    let left = 37.;
    let room = (width - left - remove.size.x - 22.).max(40.);
    let small = FontId::proportional(12.);
    let title = Passage::clamped(
        ui,
        line.title.as_str(),
        semibold(13.),
        colors.ink,
        18.2,
        room,
        2,
    );
    let detail = Passage::clamped(ui, line.detail, small.clone(), colors.muted, 16.8, room, 1);
    let said: Vec<Passage> = line
        .said
        .iter()
        .map(|text| {
            let text = text.as_str();
            Passage::clamped(ui, text, small.clone(), colors.muted, 16.8, room, 2)
        })
        .collect();
    let words = title.height() + detail.height();
    let quoted: f32 = said.iter().map(|text| text.height() + 4.).sum();
    let height = (words + quoted + 17.).round();
    let (id, rect) = ui.allocate_space(vec2(width, height));
    ui.add_space(2.);
    let label = format!("Open call: {}", line.title);
    let open = press(ui, rect, id, &label);
    let inside = ui.rect_contains_pointer(rect);
    if inside {
        ui.painter().rect_filled(rect, 10, shade(colors, 0.05));
    }
    ring(ui, rect, 10, &open);
    let dot = pos2(
        rect.left() + 22.,
        rect.top() + 8. + title.height().min(18.2) / 2. + 0.5,
    );
    ui.painter().circle_filled(dot, 4., line.color);
    let mut at = pos2(rect.left() + left, rect.top() + 8.);
    for (index, text) in [title, detail].into_iter().chain(said).enumerate() {
        let height = text.height();
        if index >= 2 {
            at.y += 4.;
        }
        text.show(ui, at, id.with(("words", index)));
        at.y += height;
    }
    let mut event = open.clicked().then_some(CallListEvent::Open {
        call: line.call,
        said: !line.said.is_empty(),
    });
    let mut gone = false;
    if !line.live {
        let button = id.with("remove");
        let corner = pos2(
            rect.right() - remove.size.x - 8.,
            rect.center().y - remove.size.y / 2.,
        );
        let place = Rect::from_min_size(corner, remove.size);
        // Only the row under the pointer, or the one that the keyboard reached, shows it.
        let near = inside || open.has_focus() || ui.memory(|memory| memory.has_focus(button));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(place));
        child.set_opacity(if near { 1. } else { 0. });
        gone = remove.place(&mut child, button, place, true).clicked();
    }
    Popup::context_menu(&open).show(|ui| {
        ui.set_min_width(170.);
        if MenuItem::new("Rename").show(ui, true) {
            event = Some(CallListEvent::Rename(line.call));
        }
        if MenuItem::new("Delete call").danger().show(ui, !line.live) {
            gone = true;
        }
    });
    if gone {
        *asking = Some((line.call, line.title));
        event = None;
    }
    event
}

/// Asks before a call is gone with everything that belongs to it.
pub(super) fn remove(ui: &Ui, asking: &mut Option<(u64, String)>) -> Option<CallListEvent> {
    let (call, title) = asking.clone()?;
    let id = Id::new("remove-call");
    let first = ui.data(|data| data.get_temp::<u64>(id)) != Some(call);
    ui.data_mut(|data| data.insert_temp(id, call));
    let shown = dialog(ui.ctx(), id, Density::Desktop, |ui| {
        let text = format!(
            "Remove “{title}”, its notes and its transcript from this computer? This can’t be undone."
        );
        Words::Body.show(ui, Density::Desktop, &text);
        Answers::new("Remove meeting", ButtonStyle::Danger)
            .cancel("Keep meeting")
            .guard(first)
            .show(ui, Density::Desktop)
    });
    let answer = shown.inner;
    let closed = shown.should_close();
    if answer.is_none() && !closed {
        return None;
    }
    *asking = None;
    ui.data_mut(|data| data.remove::<u64>(id));
    (answer == Some(Answer::Confirm)).then_some(CallListEvent::Remove(call))
}
