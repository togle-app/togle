//! The form of a meeting: write it, look at who hears about it, and send the change to the computer that keeps it.
use super::{
    parts::{Foot, FootAnswer, Sign, press, problem, sheet_title},
    week::month_popup,
};
use crate::{
    theme::{display, palette, semibold},
    ui::{
        Density, Dialog, Icon,
        lines::Passage,
        page::{ButtonStyle, Compact, Face, Field, Select, Words},
        paragraph,
    },
};
use chrono::{NaiveDate, NaiveTime, TimeDelta};
use egui::{
    Context, FontId, Id, Key, Modifiers, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder,
    pos2, vec2,
};
use std::collections::BTreeMap;
use togle_session::planner::{
    Busy, Change, Draft, Keeper, TITLE_LIMIT, addresses, agenda::Clock, conflicts, guest_review,
    overlap,
};

/// The meeting as it was when the form opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Original {
    pub id: u64,
    pub version: u64,
    pub draft: Draft,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Write,
    Review,
    Cancel,
}

/// What a person writes before a meeting is saved. A press on Review or Save checks it first.
#[derive(Clone, Debug)]
pub struct MeetingEditor {
    original: Option<Original>,
    title: String,
    keeper: Keeper,
    timed: bool,
    day: NaiveDate,
    time: String,
    minutes: String,
    /// A guest list stays with the calendar where someone entered it.
    guests: BTreeMap<Keeper, String>,
    step: Step,
    problem: Option<String>,
    opened: bool,
}

/// What surrounds the meeting: other meetings, the calendars and the answer of the computer.
#[derive(Clone, Copy)]
pub struct EditorWorld<'a, K> {
    pub clock: Clock,
    /// Time that is taken. Hidden calendars count too.
    pub busy: &'a [Busy<K>],
    /// This meeting, which can't be in its own way.
    pub own: Option<&'a K>,
    /// The calendars that can keep it, with their full names.
    pub keepers: &'a [(Keeper, String)],
    pub working: bool,
    /// The meeting changed somewhere else since the form opened.
    pub stale: bool,
    pub problem: Option<&'a str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorEvent {
    Close,
    /// `notify` says that the person has seen who gets a message.
    Save {
        change: Change,
        notify: bool,
    },
}

/// Reads a time of the day as people write it: `9`, `9:30`, `930`, `2 pm`, `14:05`.
pub fn read_time(text: &str) -> Option<NaiveTime> {
    let text = text.trim().to_lowercase().replace(['.', ' '], "");
    let (digits, half) = if let Some(rest) = text.strip_suffix("am") {
        (rest, Some(false))
    } else if let Some(rest) = text.strip_suffix("pm") {
        (rest, Some(true))
    } else {
        (text.as_str(), None)
    };
    let (hour, minute) = match digits.split_once(':') {
        Some((hour, minute)) if minute.len() == 2 => (hour, minute),
        Some(_) => return None,
        None if digits.len() >= 3 => digits.split_at_checked(digits.len() - 2)?,
        None => (digits, "0"),
    };
    let number = |text: &str| -> Option<u32> {
        let plain = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
        plain.then(|| text.parse().ok()).flatten()
    };
    let (hour, minute) = (number(hour)?, number(minute)?);
    let hour = match half {
        None => hour,
        Some(_) if !(1..=12).contains(&hour) => return None,
        Some(afternoon) => hour % 12 + if afternoon { 12 } else { 0 },
    };
    NaiveTime::from_hms_opt(hour, minute, 0)
}

fn written(time: NaiveTime) -> String {
    time.format("%-I:%M %p").to_string()
}

impl MeetingEditor {
    pub fn new(draft: Draft, clock: &Clock) -> Self {
        let start = draft.start.unwrap_or(clock.now);
        let local = clock.local(start).map(|local| local.naive_local());
        let guests = BTreeMap::from([(draft.keeper, draft.guests.join(", "))]);
        Self {
            original: None,
            title: draft.title,
            keeper: draft.keeper,
            timed: draft.start.is_some(),
            day: local.map_or_else(|| clock.today(), |local| local.date()),
            time: local.map_or_else(String::new, |local| written(local.time())),
            minutes: draft.minutes.to_string(),
            guests,
            step: Step::Write,
            problem: None,
            opened: false,
        }
    }

    pub fn edit(original: Original, clock: &Clock) -> Self {
        let mut editor = Self::new(original.draft.clone(), clock);
        editor.original = Some(original);
        editor
    }

    /// Asks before the meeting leaves its calendar.
    pub fn cancel(original: Original, clock: &Clock) -> Self {
        let mut editor = Self::edit(original, clock);
        editor.step = Step::Cancel;
        editor
    }

    /// The meeting that this form changes.
    pub fn meeting(&self) -> Option<u64> {
        self.original.as_ref().map(|original| original.id)
    }

    /// Whether the form changes the meeting that it was opened with.
    pub fn is_stale(&self, version: Option<u64>) -> bool {
        self.original
            .as_ref()
            .is_some_and(|original| version != Some(original.version))
    }

    /// The draft as the form has it now. A time that nobody can read counts as no time.
    pub fn draft(&self, clock: &Clock) -> Draft {
        let start = self
            .timed
            .then(|| read_time(&self.time).and_then(|time| clock.at(self.day, time)))
            .flatten();
        let guests = match self.keeper {
            Keeper::Togle => Vec::new(),
            keeper => self
                .guests
                .get(&keeper)
                .map_or_else(Vec::new, |list| addresses(list)),
        };
        Draft {
            title: self.title.trim().to_owned(),
            keeper: self.keeper,
            start,
            minutes: self.minutes.trim().parse().unwrap_or(0),
            guests,
        }
    }

    /// Whether someone has to be told about the change.
    fn notifies(&self, draft: &Draft) -> bool {
        let before = self.original.as_ref();
        !draft.guests.is_empty() || before.is_some_and(|before| !before.draft.guests.is_empty())
    }

    /// The main button: checks the draft, then shows the review when guests or other meetings are concerned.
    fn submit<K: PartialEq>(&mut self, world: &EditorWorld<'_, K>) -> Option<EditorEvent> {
        if world.working || world.stale {
            return None;
        }
        let draft = self.draft(&world.clock);
        let notify = self.notifies(&draft);
        if self.step == Step::Cancel {
            let original = self.original.as_ref()?;
            return Some(EditorEvent::Save {
                change: Change::Cancel {
                    id: original.id,
                    version: original.version,
                },
                notify,
            });
        }
        if self.timed && draft.start.is_none() {
            self.problem = Some("Choose a valid time that hasn’t passed.".into());
            return None;
        }
        if let Some(problem) = draft.problem(world.clock.now) {
            self.problem = Some(problem.into());
            return None;
        }
        if !world
            .keepers
            .iter()
            .any(|(keeper, _)| *keeper == draft.keeper)
        {
            self.problem = Some("Connect this calendar first.".into());
            return None;
        }
        if self.step == Step::Write && (notify || !clashes(&draft, world).is_empty()) {
            self.step = Step::Review;
            return None;
        }
        let change = match &self.original {
            Some(original) => Change::Edit {
                id: original.id,
                version: original.version,
                draft,
            },
            None => Change::Create { draft },
        };
        Some(EditorEvent::Save { change, notify })
    }

    /// Draws the dialog.
    pub fn show<K: PartialEq>(
        &mut self,
        ctx: &Context,
        world: &EditorWorld<'_, K>,
    ) -> Option<EditorEvent> {
        let title = match (self.step, self.original.is_some()) {
            (Step::Cancel, _) => "Cancel meeting",
            (Step::Review, _) => "Review meeting",
            (Step::Write, true) => "Edit meeting",
            (Step::Write, false) => "New meeting",
        };
        let id = Id::new("meeting-editor");
        let dialog = Dialog::new(id, Density::Desktop).sheet(410.);
        let shown = dialog.show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            if sheet_title(ui, title) {
                return Some(EditorEvent::Close);
            }
            ui.add_space(13.);
            let mut send = false;
            if self.step == Step::Write {
                send = self.fields(ui, world);
            } else {
                self.review(ui, world);
            }
            if self.step != Step::Cancel {
                self.overlap(ui, world);
            }
            let problem_text = if world.stale {
                Some("This meeting changed on another device. Reopen it to review the current details.")
            } else {
                self.problem.as_deref().or(world.problem)
            };
            if let Some(text) = problem_text {
                ui.add_space(12.);
                problem(ui, text);
            }
            ui.add_space(19.);
            self.foot(ui, world, send)
        });
        self.opened = true;
        if shown.should_close() && shown.inner.is_none() {
            return Some(EditorEvent::Close);
        }
        shown.inner
    }

    /// Returns whether Enter sent the form.
    fn fields<K: PartialEq>(&mut self, ui: &mut Ui, world: &EditorWorld<'_, K>) -> bool {
        let before = (self.title.clone(), self.time.clone(), self.minutes.clone());
        let (keeper, day) = (self.keeper, self.day);
        let list = self.guests.get(&self.keeper).cloned();
        let mut entered = Vec::new();
        let title = Field::line("Title", "Meeting title", TITLE_LIMIT);
        let title = title.show(ui, Density::Desktop, &mut self.title);
        if !self.opened {
            title.request_focus();
        }
        entered.push(title);
        ui.add_space(12.);
        let fixed = self
            .original
            .as_ref()
            .is_some_and(|original| original.draft.keeper != Keeper::Togle);
        let choices: Vec<(Keeper, &str)> = world
            .keepers
            .iter()
            .filter(|(keeper, _)| !fixed || *keeper == self.keeper)
            .map(|(keeper, name)| (*keeper, name.as_str()))
            .collect();
        ui.add_enabled_ui(!fixed, |ui| {
            let select = Select {
                label: "Calendar",
                choices: &choices,
            };
            // Only a meeting that stays in Togle can wait for its time.
            if select.show(ui, Density::Desktop, &mut self.keeper) && self.keeper != Keeper::Togle {
                self.timed = true;
            }
        });
        ui.add_space(12.);
        if self.timed {
            entered.extend(self.when(ui, &world.clock));
        } else {
            let link = Face::compact(ui, "Choose a time", Compact::Option);
            if link.show(ui, true).clicked() {
                self.timed = true;
            }
        }
        ui.add_space(12.);
        if self.keeper == Keeper::Togle {
            let text = "Togle keeps this meeting local. No invitations are sent.";
            small(ui, text);
        } else {
            let hint = "Email addresses, separated by commas";
            let field = Field::line("Guests", hint, 4_000);
            let list = self.guests.entry(self.keeper).or_default();
            entered.push(field.show(ui, Density::Desktop, list));
        }
        let written = |list: &String| !list.trim().is_empty();
        let here = self.guests.get(&self.keeper).is_some_and(written);
        if !here && self.guests.values().any(written) {
            ui.add_space(6.);
            small(
                ui,
                "Your guest list stays with the calendar where you entered it.",
            );
        }
        let after = (self.title.clone(), self.time.clone(), self.minutes.clone());
        let list_now = self.guests.get(&self.keeper).cloned();
        if before != after || keeper != self.keeper || day != self.day || list != list_now {
            self.problem = None;
        }
        let enter = ui.input(|input| input.key_pressed(Key::Enter));
        enter && entered.iter().any(Response::lost_focus)
    }

    /// The date, the start and the length in one row, and the zone they are in.
    fn when(&mut self, ui: &mut Ui, clock: &Clock) -> Vec<Response> {
        let gap = 9.;
        let start = ui.cursor().min;
        let room = ui.available_width() - 2. * gap;
        let widths = [1.55, 1.35, 0.75].map(|share| (room * share / 3.65_f32).floor());
        let mut left = start.x;
        let mut bottom = start.y;
        let mut column = |ui: &mut Ui, width: f32| {
            let place = Rect::from_min_size(pos2(left, start.y), vec2(width, 80.));
            left += width + gap;
            ui.new_child(UiBuilder::new().max_rect(place).id_salt(left.to_bits()))
        };
        let mut date = column(ui, widths[0]);
        date_field(&mut date, "Date", &mut self.day, clock.today());
        bottom = bottom.max(date.min_rect().bottom());
        let mut time = column(ui, widths[1]);
        let field = Field::line("Start", "9:00 AM", 12);
        let began = field.show(&mut time, Density::Desktop, &mut self.time);
        bottom = bottom.max(time.min_rect().bottom());
        self.settle_time(ui, &began);
        let mut length = column(ui, widths[2]);
        let field = Field::line("Minutes", "30", 4);
        let minutes = field.show(&mut length, Density::Desktop, &mut self.minutes);
        bottom = bottom.max(length.min_rect().bottom());
        self.minutes.retain(|letter| letter.is_ascii_digit());
        if let Some(step) = steps(ui, &minutes) {
            let now: i64 = self.minutes.parse().unwrap_or(0);
            // The buttons of a number field stop at round values.
            let next = if step > 0 {
                (now / 5 + 1) * 5
            } else {
                (now + 4) / 5 * 5 - 5
            };
            self.minutes = next.clamp(5, 1_440).to_string();
        }
        ui.advance_cursor_after_rect(Rect::from_min_max(
            start,
            pos2(start.x + ui.available_width(), bottom),
        ));
        ui.add_space(6.);
        small(ui, clock.zone.name());
        vec![began, minutes]
    }

    /// The arrows move the start by a quarter of an hour. A time that can be read gets its usual form.
    fn settle_time(&mut self, ui: &mut Ui, field: &Response) {
        let Some(time) = read_time(&self.time) else {
            return;
        };
        if let Some(step) = steps(ui, field) {
            let (next, _) = time.overflowing_add_signed(TimeDelta::minutes(15 * step));
            self.time = written(next);
        } else if field.lost_focus() {
            self.time = written(time);
        }
    }

    fn review<K: PartialEq>(&self, ui: &mut Ui, world: &EditorWorld<'_, K>) {
        let clock = &world.clock;
        let cancelling = self.step == Step::Cancel;
        let draft = self.draft(clock);
        let ink = palette(ui.visuals()).ink;
        paragraph(ui, draft.title.as_str(), display(16.), ink, 20.);
        ui.add_space(9.);
        let name = world
            .keepers
            .iter()
            .find(|(keeper, _)| *keeper == draft.keeper)
            .map_or(draft.keeper.label(), |(_, name)| name.as_str());
        let when = |draft: &Draft| {
            draft.start.map(|start| {
                let day = clock.day_name(clock.day(start));
                format!("{day} · {}", clock.range(Some(start), draft.minutes))
            })
        };
        let mut line = name.to_owned();
        if let Some(when) = when(&draft) {
            line = format!("{line} · {when}");
        }
        body(ui, &line);
        let before = self.original.as_ref().map(|original| &original.draft);
        if !cancelling
            && let Some(before) = before
            && before.start != draft.start
            && let Some(when) = when(before)
        {
            small(ui, &format!("Previously {when}"));
            ui.add_space(10.);
        }
        let earlier = before.map_or(&[][..], |before| &before.guests);
        let guests = if cancelling {
            guest_review(earlier, &[])
        } else {
            guest_review(earlier, &draft.guests)
        };
        for (names, before, after) in [
            (&guests.invite, "Invite ", ""),
            (&guests.update, "Notify ", " of changes."),
            (&guests.remove, "Send cancellation to ", ""),
        ] {
            if !names.is_empty() {
                body(ui, &format!("{before}{}{after}", names.join(", ")));
            }
        }
        let text = if cancelling {
            "Your private preparation stays in Togle."
        } else {
            "Only the invitation details go to the calendar. Guest availability hasn’t been checked."
        };
        small(ui, text);
    }

    /// What the time overlaps, and the next one that is free.
    fn overlap<K: PartialEq>(&mut self, ui: &mut Ui, world: &EditorWorld<'_, K>) {
        let draft = self.draft(&world.clock);
        let Some(start) = draft.start else {
            return;
        };
        let name = draft.keeper.label();
        let Some(text) = overlap(&clashes(&draft, world), name) else {
            return;
        };
        let clock = &world.clock;
        let free = clock
            .free_time(start, draft.minutes, world.busy, world.own)
            .filter(|_| self.step == Step::Write);
        ui.add_space(14.);
        let colors = palette(ui.visuals());
        let font = FontId::proportional(13.);
        let room = ui.available_width() - 48.;
        let words = Passage::new(ui, text, font, colors.ink, 19.2, room);
        let link = free.map(|at| {
            let words = format!("Use {}", clock.time(at));
            (at, Face::compact(ui, &words, Compact::Option))
        });
        let below = link.as_ref().map_or(0., |(_, face)| face.size.y);
        let size = vec2(ui.available_width(), words.height() + below + 20.);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_filled(rect, 9, colors.bg);
        let corner = rect.min + vec2(12., 10.);
        Sign::Icon(Icon::Clock).paint(ui, corner + vec2(8., 9.), 16., colors.muted);
        let left = corner + vec2(24., 0.);
        let next = left.y + words.height();
        words.show(ui, left, response.id.with("words"));
        if let Some((at, face)) = link {
            let place = Rect::from_min_size(pos2(left.x, next), face.size);
            let id = response.id.with("free");
            if face.place(ui, id, place, true).clicked()
                && let Some(local) = clock.local(at)
            {
                self.day = local.date_naive();
                self.time = written(local.time());
                self.problem = None;
            }
        }
    }

    fn foot<K: PartialEq>(
        &mut self,
        ui: &mut Ui,
        world: &EditorWorld<'_, K>,
        send: bool,
    ) -> Option<EditorEvent> {
        let known = self.original.is_some();
        let draft = self.draft(&world.clock);
        let review = self.notifies(&draft) || !clashes(&draft, world).is_empty();
        let main = match (self.step, known) {
            _ if world.working => "Saving…",
            (Step::Cancel, _) => "Confirm cancellation",
            (Step::Review, true) => "Confirm changes",
            (Step::Review, false) => "Confirm meeting",
            (Step::Write, true) if review => "Review changes",
            (Step::Write, false) if review => "Review meeting",
            (Step::Write, true) => "Save changes",
            (Step::Write, false) => "Create meeting",
        };
        let foot = Foot {
            main,
            style: if self.step == Step::Cancel {
                ButtonStyle::Danger
            } else {
                ButtonStyle::Primary
            },
            enabled: !world.working && !world.stale,
            other: match self.step {
                Step::Write => "Cancel",
                Step::Review => "Back",
                Step::Cancel => "Keep meeting",
            },
            left: (known && self.step == Step::Write).then_some("Cancel meeting"),
        };
        let answer = foot.show(ui);
        match answer {
            None if !send => None,
            None | Some(FootAnswer::Main) => self.submit(world),
            Some(FootAnswer::Other) if self.step == Step::Review => {
                self.step = Step::Write;
                None
            }
            Some(FootAnswer::Other) => Some(EditorEvent::Close),
            Some(FootAnswer::Left) => {
                self.step = Step::Cancel;
                // Only what the calendar has now can be cancelled.
                if let Some(original) = self.original.clone() {
                    let clock = world.clock;
                    *self = Self::cancel(original, &clock);
                }
                None
            }
        }
    }
}

fn clashes<'a, K: PartialEq>(draft: &Draft, world: &EditorWorld<'a, K>) -> Vec<&'a Busy<K>> {
    match draft.start {
        Some(start) => conflicts(start, draft.minutes, world.busy, world.own),
        None => Vec::new(),
    }
}

/// Up and Down in a field of numbers.
fn steps(ui: &mut Ui, field: &Response) -> Option<i64> {
    if !field.has_focus() {
        return None;
    }
    let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    if pressed(Key::ArrowUp) {
        Some(1)
    } else if pressed(Key::ArrowDown) {
        Some(-1)
    } else {
        None
    }
}

fn small(ui: &mut Ui, text: &str) {
    Words::Small.show(ui, Density::Desktop, text);
}

fn body(ui: &mut Ui, text: &str) {
    let ink = palette(ui.visuals()).ink;
    paragraph(ui, text, FontId::proportional(14.), ink, 21.);
    ui.add_space(10.);
}

/// A date with the month behind it.
pub(super) fn date_field(ui: &mut Ui, label: &str, day: &mut NaiveDate, today: NaiveDate) -> bool {
    let colors = palette(ui.visuals());
    ui.spacing_mut().item_spacing.y = 5.;
    paragraph(ui, label, semibold(12.), colors.ink, 17.);
    let size = vec2(ui.available_width(), 35.);
    let (id, rect) = ui.allocate_space(size);
    let text = day.format("%a, %b %-d, %Y").to_string();
    let button = press(ui, rect, id, &format!("{label}: {text}"));
    let edge = if button.has_focus() {
        colors.accent
    } else {
        colors.line
    };
    let line = Stroke::new(1_f32, edge);
    ui.painter()
        .rect(rect, 8, colors.bg, line, StrokeKind::Inside);
    let font = FontId::proportional(13.);
    let words = Passage::clamped(ui, text, font, colors.ink, 18.2, size.x - 38., 1);
    words.paint(ui, rect.min + vec2(10., 8.4));
    let icon = pos2(rect.right() - 18., rect.center().y);
    Sign::Icon(Icon::Calendar).paint(ui, icon, 15., colors.muted);
    match month_popup(&button, *day, today) {
        Some(chosen) if chosen != *day => {
            *day = chosen;
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::Tz;

    fn clock() -> Clock {
        // Wednesday, December 23, 2026, 10:00 in Austin.
        Clock {
            now: 1_798_041_600,
            zone: Tz::America__Chicago,
        }
    }

    fn world<'a>(busy: &'a [Busy<u64>], keepers: &'a [(Keeper, String)]) -> EditorWorld<'a, u64> {
        EditorWorld {
            clock: clock(),
            busy,
            own: None,
            keepers,
            working: false,
            stale: false,
            problem: None,
        }
    }

    fn keepers() -> Vec<(Keeper, String)> {
        vec![
            (Keeper::Togle, "Togle · This device".into()),
            (Keeper::Google, "Google Calendar · dana@example.com".into()),
        ]
    }

    #[test]
    fn times_are_read_as_people_write_them() {
        for (text, hour, minute) in [
            ("9", 9, 0),
            (" 9:30 ", 9, 30),
            ("930", 9, 30),
            ("2 pm", 14, 0),
            ("2:05 P.M.", 14, 5),
            ("12 am", 0, 0),
            ("12pm", 12, 0),
            ("14:05", 14, 5),
            ("0:15", 0, 15),
        ] {
            assert_eq!(
                read_time(text),
                NaiveTime::from_hms_opt(hour, minute, 0),
                "{text}"
            );
        }
        for text in ["", "24:00", "9:5", "13 pm", "0 am", "noon", "9:60", "1:2:3"] {
            assert_eq!(read_time(text), None, "{text}");
        }
    }

    #[test]
    fn a_meeting_with_guests_is_reviewed_before_it_is_sent() {
        let keepers = keepers();
        let world = world(&[], &keepers);
        let mut editor = MeetingEditor::new(
            Draft {
                minutes: 30,
                start: Some(clock().now + 3_600),
                ..Default::default()
            },
            &clock(),
        );
        assert_eq!(editor.time, "11:00 AM");
        assert_eq!(editor.submit(&world), None);
        assert!(editor.problem.as_deref().unwrap().contains("title"));
        editor.title = " Prices ".into();
        editor.keeper = Keeper::Google;
        editor
            .guests
            .insert(Keeper::Google, "Lee@example.com".into());
        editor.problem = None;
        assert_eq!(editor.submit(&world), None);
        assert_eq!(editor.step, Step::Review);
        let Some(EditorEvent::Save {
            change: Change::Create { draft },
            notify: true,
        }) = editor.submit(&world)
        else {
            panic!("the reviewed meeting is sent");
        };
        assert_eq!((draft.title.as_str(), draft.guests.len()), ("Prices", 1));

        // Without a guest or a clash, nothing is left to review.
        editor.step = Step::Write;
        editor.keeper = Keeper::Togle;
        assert!(matches!(
            editor.submit(&world),
            Some(EditorEvent::Save { notify: false, .. })
        ));
        // The list waits for its calendar.
        assert!(editor.draft(&clock()).guests.is_empty());
        editor.keeper = Keeper::Google;
        assert_eq!(editor.draft(&clock()).guests, ["lee@example.com"]);
    }

    #[test]
    fn a_clash_is_reviewed_and_a_past_or_unreadable_time_is_refused() {
        let start = clock().now + 3_600;
        let busy = [Busy {
            key: 7,
            title: "Standup".into(),
            start,
            minutes: 30,
            calendar: "Togle".into(),
        }];
        let keepers = keepers();
        let mut surroundings = world(&busy, &keepers);
        let mut editor = MeetingEditor::edit(
            Original {
                id: 3,
                version: 2,
                draft: Draft {
                    title: "Prices".into(),
                    minutes: 30,
                    start: Some(start),
                    ..Default::default()
                },
            },
            &clock(),
        );
        assert_eq!(editor.submit(&surroundings), None);
        assert_eq!(editor.step, Step::Review);
        editor.step = Step::Write;
        // The meeting itself is no clash.
        surroundings.own = Some(&7);
        assert!(editor.submit(&surroundings).is_some());
        editor.time = "8:00 AM".into();
        assert_eq!(editor.submit(&surroundings), None);
        assert!(editor.problem.take().unwrap().contains("hasn’t passed"));
        editor.time = "soon".into();
        assert_eq!(editor.submit(&surroundings), None);
        assert!(editor.problem.is_some());
        surroundings.stale = true;
        assert_eq!(MeetingEditor::submit(&mut editor, &surroundings), None);
        assert!(editor.is_stale(Some(3)) && !editor.is_stale(Some(2)));
    }

    #[test]
    fn a_calendar_that_was_disconnected_takes_no_meeting() {
        let keepers = keepers();
        let world = world(&[], &keepers[..1]);
        let mut editor = MeetingEditor::new(
            Draft {
                title: "Prices".into(),
                keeper: Keeper::Google,
                minutes: 30,
                start: Some(clock().now + 3_600),
                ..Default::default()
            },
            &clock(),
        );
        assert_eq!(editor.submit(&world), None);
        assert_eq!(
            editor.problem.as_deref(),
            Some("Connect this calendar first.")
        );
    }
}
