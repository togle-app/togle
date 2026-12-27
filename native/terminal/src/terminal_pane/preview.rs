//! Some Codex redraws arrive a whole burst of keystrokes late, even on the
//! same machine. Preview only confirmed, ordinary typing in its input box.
use super::{Frame, Live, Look, Screen, screen::Touched};
use eframe::egui::{Event, Id, Key, Modifiers, Ui};
use std::time::Instant;
use togle_native_terminal::{ahead::Ahead, canvas::after, keyboard::Held};
use togle_session::{Provider, Session};

#[derive(Default)]
pub(super) struct Preview {
    enabled: bool,
    /// After a command, paste or interrupted edit the old box may no longer
    /// be the program's input. Wait for real pixels before starting again.
    waiting: bool,
    edit: Option<Box<Edit>>,
}

struct Edit {
    focus: Id,
    next: u64,
    submitted: bool,
    ahead: Ahead,
}

fn live_editor(live: &Live) -> bool {
    live.agent_pid.is_some()
        && live.host_screen
        && live.revision.is_some()
        && live.view.is_some()
        && live.history_rows == 0
        && !live.handed_back
        && !live.ended
}

fn shortcut(modifiers: Modifiers) -> bool {
    modifiers.command || modifiers.mac_cmd || modifiers.ctrl || modifiers.alt
}

/// These keys have a known meaning in a verified Codex editor. The keyboard
/// encoder remains the only source of bytes sent to the host.
fn edit_key(key: Key, modifiers: Modifiers) -> Option<&'static str> {
    if modifiers != Modifiers::NONE {
        return None;
    }
    match key {
        Key::Enter => Some("\r"),
        Key::Backspace => Some("\x7f"),
        Key::Delete => Some("\x1b[3~"),
        _ => None,
    }
}

fn interrupts(event: &Event) -> bool {
    match event {
        Event::Key {
            pressed: true,
            key,
            modifiers,
            ..
        } => {
            shortcut(*modifiers)
                || (edit_key(*key, *modifiers).is_none()
                    && !Held::default().press(*key, *modifiers).is_empty())
        }
        Event::Copy
        | Event::Cut
        | Event::Paste(_)
        | Event::Ime(_)
        | Event::MouseWheel { .. }
        | Event::PointerButton { pressed: true, .. }
        | Event::WindowFocused(false) => true,
        _ => false,
    }
}

/// A clipboard read can finish on a later frame, even with no paste event.
/// Require the actual text and editing events to explain every byte.
fn typed(events: &[Event], mut words: &str) -> bool {
    if words.is_empty() || words.len() > 256 {
        return false;
    }
    for event in events {
        let text = match event {
            Event::Text(text) if !text.chars().any(char::is_control) => text.as_str(),
            Event::Key {
                pressed: true,
                key,
                modifiers,
                ..
            } => {
                let Some(text) = edit_key(*key, *modifiers) else {
                    continue;
                };
                text
            }
            _ => continue,
        };
        let Some(rest) = words.strip_prefix(text) else {
            return false;
        };
        if text == "\r" && !rest.is_empty() {
            return false;
        }
        words = rest;
    }
    words.is_empty()
}

impl Preview {
    pub(super) fn for_session(session: &Session) -> Self {
        Self {
            enabled: session.agent_item()
                && session.outside.is_none()
                && !session.ended
                && session
                    .cli
                    .as_ref()
                    .is_some_and(|cli| cli.provider == Provider::Codex),
            ..Default::default()
        }
    }

    pub(super) fn cancel(&mut self) {
        self.waiting |= self
            .edit
            .take()
            .is_some_and(|edit| edit.ahead.has_pending_input());
    }

    pub(super) fn rejected(&mut self) {
        // A failed acquisition produces no host echo to wait for.
        self.edit = None;
        self.waiting = false;
    }

    /// Send plain edits before painting the focused Codex editor. All
    /// ambiguous input stays on the usual post-layout keyboard path.
    pub(super) fn early(
        &mut self,
        ui: &Ui,
        look: &mut Look<'_>,
        screen: &Screen,
        live: Option<&Live>,
    ) -> Option<(String, Id)> {
        if !self.enabled || self.waiting {
            return None;
        }
        let live = live.filter(|l| l.input.is_some() && live_editor(l))?;
        self.early_keys(ui, look, screen, live.queue_serial())
    }

    fn early_keys(
        &mut self,
        ui: &Ui,
        look: &mut Look<'_>,
        screen: &Screen,
        sequence: u64,
    ) -> Option<(String, Id)> {
        if !look.writable
            || !look.fit
            || look.quiet
            || look.focus
            || look.keys_taken
            || look.away
            || look.back != 0
            || ui.input(|i| i.events.is_empty())
        {
            return None;
        }
        let id = screen.settled_focus(ui)?;
        let words = ui.input(|i| {
            if !i.focused
                || i.pointer.any_down()
                || shortcut(i.modifiers)
                || !i.raw.dropped_files.is_empty()
                || !i.raw.hovered_files.is_empty()
                || i.events.iter().any(|e| {
                    interrupts(e)
                        || matches!(
                            e,
                            Event::PointerButton { .. }
                                | Event::Touch { .. }
                                | Event::WindowFocused(_)
                                | Event::Key {
                                    key: Key::Enter,
                                    ..
                                }
                                | Event::Zoom(_)
                        )
                })
            {
                return None;
            }
            let words = togle_native_terminal::keyboard::capture(
                &i.events,
                &mut false,
                &mut Held::default(),
            )
            .ok()?;
            typed(&i.events, &words).then_some(words)
        })?;
        self.expire(Instant::now());
        let frame = screen.frame.as_ref()?;
        if !self.edit.as_ref().map_or_else(
            || frame.cursor.is_some() && Ahead::codex_editor(frame),
            |edit| edit.focus == id && edit.next == sequence && !edit.submitted,
        ) {
            return None;
        }
        look.keys_taken = true;
        Some((words, id))
    }

    fn expire(&mut self, now: Instant) {
        // A static editor may not deliver another frame after a complete
        // echo. Release its short redraw guard on a blink or the next key.
        self.edit.take_if(|edit| {
            !edit.ahead.has_pending_input()
                && !edit.ahead.recent_echo(now)
                && edit.ahead.changes_in(now).is_none()
        });
    }

    pub(super) fn came(&mut self, live: &Live, frame: &Frame) {
        if !self.enabled {
            return;
        }
        if !live_editor(live) {
            self.cancel();
            return;
        }
        self.waiting = false;
        if let Some(edit) = &mut self.edit
            && (live.preview_serial() != Some(edit.next) || !edit.came(frame, Instant::now()))
        {
            self.edit = None;
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        look: &Look<'_>,
        screen: &mut Screen,
        live: Option<&Live>,
    ) -> (Touched, Option<Id>) {
        if !self.enabled || self.waiting {
            return (screen.show(ui, look), None);
        }
        let Some(live) = live.filter(|live| live_editor(live)) else {
            self.cancel();
            return (screen.show(ui, look), None);
        };
        self.paint(
            ui,
            look,
            screen,
            live.preview_serial(),
            live.input.is_some(),
        )
    }

    fn paint(
        &mut self,
        ui: &mut Ui,
        look: &Look<'_>,
        screen: &mut Screen,
        sequence: Option<u64>,
        owned: bool,
    ) -> (Touched, Option<Id>) {
        self.expire(Instant::now());
        if !look.writable
            || !look.fit
            || look.quiet
            || look.focus
            || look.back != 0
            || screen.busy()
            || ui.input(|i| !i.focused || shortcut(i.modifiers) || i.events.iter().any(interrupts))
            || self.edit.as_ref().is_some_and(|edit| {
                sequence != Some(edit.next) || !ui.memory(|m| m.has_focus(edit.focus))
            })
        {
            self.cancel();
            return (screen.show(ui, look), None);
        }
        let touched = match &self.edit {
            // Retain the first burst after idle while the host acquires
            // input, but only show it after ownership is confirmed.
            Some(edit) if owned => edit.draw(ui, look, screen),
            _ => screen.show(ui, look),
        };
        if !touched.response.has_focus()
            || !touched.rests
            || touched.files.is_some()
            || touched.scroll != 0
            || !touched.turns.is_empty()
            || screen.busy()
        {
            self.cancel();
            return (touched, None);
        }
        let typing = (!touched.words.is_empty() && ui.input(|i| typed(&i.events, &touched.words)))
            .then_some(touched.response.id);
        (touched, typing)
    }

    /// Only Live owns input. A local queue serial says which edit was
    /// accepted, never which letters the program has already drawn.
    pub(super) fn sent(
        &mut self,
        live: &Live,
        frame: Option<&Frame>,
        focus: Option<Id>,
        words: &str,
        sequence: Option<u64>,
    ) {
        if !self.enabled || self.waiting {
            return;
        }
        let next = live.preview_serial().filter(|_| live_editor(live));
        self.record(frame, focus, words, sequence, next, Instant::now());
    }

    fn record(
        &mut self,
        frame: Option<&Frame>,
        focus: Option<Id>,
        words: &str,
        sequence: Option<u64>,
        next: Option<u64>,
        now: Instant,
    ) {
        if let (Some(frame), Some(focus), Some(next)) = (frame, focus, next)
            && sequence.and_then(|old| old.checked_add(1)) == Some(next)
            && self.edit.as_ref().map_or_else(
                || frame.cursor.is_some() && Ahead::codex_editor(frame),
                |edit| {
                    Some(edit.next) == sequence
                        && !edit.submitted
                        && edit.focus == focus
                        && (frame.cursor.is_some() || edit.ahead.line(frame, now).is_some())
                },
            )
        {
            let edit = self.edit.get_or_insert_with(|| {
                Box::new(Edit {
                    focus,
                    next,
                    submitted: false,
                    ahead: Ahead::default(),
                })
            });
            edit.next = next;
            edit.submitted = words.ends_with('\r');
            edit.ahead.typed(frame, words, now);
            if edit.ahead.line(frame, now).is_some() || edit.submitted {
                return;
            }
        }
        self.edit = None;
        self.waiting = true;
    }
}

impl Edit {
    fn came(&mut self, frame: &Frame, now: Instant) -> bool {
        if !Ahead::codex_editor(frame) {
            return false;
        }
        self.ahead.came(frame, None, now);
        self.ahead.line(frame, now).is_some()
            || self.ahead.recent_echo(now)
            || (self.submitted && self.ahead.has_pending_input())
    }

    fn draw(&self, ui: &mut Ui, look: &Look<'_>, screen: &mut Screen) -> Touched {
        let now = Instant::now();
        let Some(frame) = &mut screen.frame else {
            return screen.show(ui, look);
        };
        let Some(line) = self.ahead.line(frame, now) else {
            return screen.show(ui, look);
        };
        if let Some(delay) = self.ahead.changes_in(now) {
            after(ui.ctx(), delay);
        }
        // Borrow one row for this paint only. Selection, links, the host's
        // next update and the next key must all see the original screen.
        let row = std::mem::replace(&mut frame.rows[line.row], line.cells.to_vec());
        let cursor = std::mem::replace(&mut frame.cursor, line.cursor);
        let touched = screen.show_with_preview(ui, look, Some(line.row));
        if let Some(frame) = &mut screen.frame {
            frame.rows[line.row] = row;
            frame.cursor = cursor;
        }
        touched
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui;
    use serde_json::Value;
    use std::time::Duration;
    use togle_session::{Cell, CellStyle, Rgb};

    fn codex() -> Session {
        serde_json::from_value(serde_json::json!({
            "id": 1, "pid": 2, "folder": ".",
            "cli": {"id": "work", "name": "Work", "provider": "codex"}
        }))
        .unwrap()
    }

    #[test]
    fn only_host_owned_codex_sessions_opt_in() {
        let mut session = codex();
        assert!(Preview::for_session(&session).enabled);
        session.outside = Some(togle_session::Outside::Terminal);
        assert!(!Preview::for_session(&session).enabled);
        session.outside = None;
        session.parent = Some(3);
        assert!(!Preview::for_session(&session).enabled);
        session.parent = None;
        session.cli.as_mut().unwrap().provider = Provider::Claude;
        assert!(!Preview::for_session(&session).enabled);
    }

    fn prompt(words: &str) -> Frame {
        let background = Rgb(0, 0, 0);
        let row = |text: &str| -> Vec<Cell> {
            text.chars()
                .chain(std::iter::repeat(' '))
                .take(100)
                .map(|ch| Cell {
                    text: ch.to_string(),
                    foreground: Rgb(255, 255, 255),
                    background,
                    selected: false,
                    style: Default::default(),
                })
                .collect()
        };
        let rule = row(&"─".repeat(100));
        Frame {
            rows: vec![
                rule.clone(),
                row(&format!("› {words}")),
                rule,
                row("  ? for shortcuts"),
            ],
            cursor: Some((2 + words.len() as u16, 1)),
            background,
        }
    }

    #[test]
    fn codex_burst_is_visible_through_the_second_of_silence() {
        // Actual key batches, echo timing and two intermediate edits from
        // the local Codex trace. Stop just before the CLI wraps the row.
        let steps = include_str!("../ahead/recorded/codex.jsonl")
            .lines()
            .skip_while(|line| !line.contains(r#""name":"burst""#))
            .skip(1)
            .map(|line| serde_json::from_str::<Value>(line).unwrap());
        let mut preview = Preview::for_session(&codex());
        let mut frame = prompt("");
        let start = Instant::now();
        let mut expected = String::new();
        let mut sequence = 0;
        for step in steps {
            let ms = step["t"].as_u64().unwrap();
            if ms > 3071 {
                break;
            }
            let now = start + Duration::from_millis(ms);
            if let Some(keys) = step["keys"].as_str() {
                let events = [Event::Text(keys.to_owned())];
                assert!(typed(&events, keys));
                preview.record(
                    Some(&frame),
                    Some(Id::new("codex")),
                    keys,
                    Some(sequence),
                    Some(sequence + 1),
                    now,
                );
                sequence += 1;
                expected.push_str(keys);
            } else if ms > 0 {
                let text = step["rows"]["26"][1].as_str().unwrap().trim_start();
                frame = prompt(text);
                if !preview.edit.as_mut().unwrap().came(&frame, now) {
                    preview.edit = None;
                }
            }
            let line = preview
                .edit
                .as_ref()
                .and_then(|edit| edit.ahead.line(&frame, now));
            let cells = line.map_or(frame.rows[1].as_slice(), |line| line.cells);
            let text: String = cells.iter().map(|cell| cell.text.as_str()).collect();
            assert_eq!(
                text.trim_end(),
                format!("› {expected}").trim_end(),
                "at {ms}ms"
            );
            assert_eq!(
                line.map_or(frame.cursor, |line| line.cursor),
                Some((2 + expected.len() as u16, 1))
            );
        }
        assert_eq!(expected.len(), 93);
        let settled = prompt(&expected);
        let now = start + Duration::from_millis(3200);
        let edit = preview.edit.as_mut().unwrap();
        edit.came(&settled, now);
        assert!(edit.ahead.line(&settled, now).is_none());
    }

    #[test]
    fn a_cursor_hide_and_a_partial_redraw_do_not_erase_a_burst() {
        let mut preview = Preview::for_session(&codex());
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let id = Some(Id::new("editor"));
        let mut frame = prompt("go:");
        preview.record(Some(&frame), id, "s", Some(1), Some(2), at(0));
        frame.cursor = None;
        assert!(preview.edit.as_mut().unwrap().came(&frame, at(33)));
        preview.record(Some(&frame), id, "l", Some(2), Some(3), at(37));
        let edit = preview.edit.as_mut().unwrap();
        let complete = prompt("go:sl");
        let partial = prompt("go:s");
        let visible = |edit: &Edit, frame: &Frame, now| {
            let line = edit.ahead.line(frame, now).unwrap();
            assert_eq!(line.cursor, Some((7, 1)));
            assert_eq!(line.cells[6].text, "l");
        };
        visible(edit, &frame, at(37));
        assert!(edit.came(&partial, at(50)));
        visible(edit, &partial, at(50));
        assert!(edit.came(&complete, at(80)));
        assert!(edit.ahead.line(&complete, at(80)).is_none());
        assert!(edit.came(&partial, at(90)));
        visible(edit, &partial, at(90));
        assert!(!edit.came(&complete, at(500)));
    }

    #[test]
    fn settled_echo_cannot_block_new_typing_after_focus_or_lease_changes() {
        let now = Instant::now();
        let id = Some(Id::new("codex"));
        for expire in [false, true] {
            let mut preview = Preview::for_session(&codex());
            preview.record(Some(&prompt("")), id, "a", Some(1), Some(2), now);
            let echoed = prompt("a");
            assert!(
                preview
                    .edit
                    .as_mut()
                    .unwrap()
                    .came(&echoed, now + Duration::from_millis(20))
            );
            let later = now + Duration::from_secs(16);
            if expire {
                preview.expire(later);
                assert!(preview.edit.is_none());
            }
            preview.cancel();
            assert!(!preview.waiting);
            // Reacquiring a lease can start with a different serial.
            preview.record(Some(&echoed), id, "bc", Some(8), Some(9), later);
            let line = preview
                .edit
                .as_ref()
                .unwrap()
                .ahead
                .line(&echoed, later)
                .unwrap();
            assert_eq!(line.cursor, Some((5, 1)));
            preview.cancel();
            assert!(preview.waiting);
        }
    }

    #[test]
    fn backspace_and_enter_keep_the_verified_burst_until_the_editor_clears() {
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let mut preview = Preview::for_session(&codex());
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let id = Some(Id::new("editor"));
        let frame = prompt("qu");
        preview.record(Some(&frame), id, "ick!", Some(1), Some(2), at(0));
        for (serial, event, text) in [(2, key(Key::Backspace), "\x7f"), (3, key(Key::Enter), "\r")]
        {
            assert!(!interrupts(&event));
            assert!(typed(&[event], text));
            let now = at(serial * 10);
            preview.record(Some(&frame), id, text, Some(serial), Some(serial + 1), now);
            let line = preview
                .edit
                .as_ref()
                .unwrap()
                .ahead
                .line(&frame, now)
                .unwrap();
            assert_eq!(line.cursor, Some((7, 1)));
            assert_eq!(line.cells[6].text, "k");
        }
        let edit = preview.edit.as_mut().unwrap();
        assert!(edit.submitted);
        let part = prompt("qui");
        assert!(edit.came(&part, at(55)));
        assert_eq!(edit.ahead.line(&part, at(55)).unwrap().cursor, Some((7, 1)));
        let empty = prompt("");
        edit.came(&empty, at(95));
        assert!(edit.ahead.line(&empty, at(95)).is_none());
        assert!(!typed(
            &[key(Key::Enter), Event::Text("answer".into())],
            "\ranswer"
        ));
    }

    #[test]
    fn windows_codex_double_chevron_replaces_the_dim_hint() {
        let mut frame = prompt("Ask about this workspace");
        frame.rows[1][0].text = "»".to_owned();
        frame.rows[1][0].style.flags = CellStyle::BOLD;
        for cell in &mut frame.rows[1][2..26] {
            cell.style.flags = CellStyle::FAINT;
        }
        frame.cursor = Some((2, 1));
        frame.rows[3]
            .iter_mut()
            .for_each(|cell| cell.text = " ".into());
        frame.rows[3][0].text = "·".into();
        let mut preview = Preview::for_session(&codex());
        let now = Instant::now();
        preview.record(
            Some(&frame),
            Some(Id::new("editor")),
            "hi",
            Some(1),
            Some(2),
            now,
        );
        let line = preview
            .edit
            .as_ref()
            .unwrap()
            .ahead
            .line(&frame, now)
            .unwrap();
        let text = line
            .cells
            .iter()
            .map(|cell| cell.text.as_str())
            .collect::<String>();
        assert_eq!(text.trim_end(), "» hi");
        let mut password = prompt("Password: ");
        password.rows[1][0].text = "»".into();
        assert!(!Ahead::codex_editor(&password));
    }

    #[test]
    fn only_the_ordinary_codex_editor_can_preview() {
        assert!(Ahead::codex_editor(&prompt("hi")));
        let mut frame = prompt("");
        frame.rows[1][0].text = "❯".to_owned();
        assert!(!Ahead::codex_editor(&frame));
        frame.rows[1][0].text = "›".to_owned();
        frame.rows[1][2].style.flags = CellStyle::HIDDEN;
        assert!(!Ahead::codex_editor(&frame));
        assert!(!Ahead::codex_editor(&prompt("Password: ")));
        let mut frame = prompt("");
        frame.rows[3][0].text = "Enter to accept".to_owned();
        assert!(!Ahead::codex_editor(&frame));
        frame.rows.truncate(2);
        assert!(!Ahead::codex_editor(&frame));
        assert!(!typed(&[Event::Paste("xyz".into())], "xyz"));
        assert!(!typed(&[], "xyz"));
        assert!(!typed(&[Event::Text("x".into())], "x\r"));
        assert!(interrupts(&Event::WindowFocused(false)));
        assert!(interrupts(&Event::Key {
            key: egui::Key::ArrowLeft,
            pressed: true,
            physical_key: None,
            repeat: false,
            modifiers: Modifiers::NONE
        }));
    }

    #[test]
    fn refused_input_needs_no_echo_before_the_next_edit() {
        let mut preview = Preview::for_session(&codex());
        let frame = prompt("");
        let now = Instant::now();
        preview.record(Some(&frame), None, "paste", Some(0), Some(1), now);
        assert!(preview.waiting);
        preview.rejected();
        assert!(!preview.waiting && preview.edit.is_none());
        preview.record(
            Some(&frame),
            Some(Id::new("grid")),
            "abc",
            Some(1),
            Some(2),
            now,
        );
        assert!(preview.edit.is_some());
    }

    fn editor_look(focus: bool) -> Look<'static> {
        Look {
            title: "Codex",
            fit: true,
            follows: true,
            writable: true,
            back: 0,
            shown: 0,
            above: Some(0),
            focus,
            quiet: false,
            keys_taken: false,
            files: Some(true),
            away: false,
            uploads: false,
        }
    }

    #[test]
    fn can_paint_received_keys_in_the_same_pass_and_waits_for_ownership_after_idle() {
        let mut preview = Preview::for_session(&codex());
        let mut screen = Screen::default();
        screen.set(prompt(""), Default::default());
        let ctx = egui::Context::default();
        let mut sequence = 0;
        // The host picture never changes during this test.
        for (focus, owned, keys, expected) in [
            (true, false, "", ""),
            (false, false, "ab", ""),
            (false, false, "c", ""),
            (false, true, "", "abc"),
            (false, true, "d", "abcd"),
            (false, true, "ef", "abcdef"),
        ] {
            let input = egui::RawInput {
                focused: true,
                events: if keys.is_empty() {
                    vec![]
                } else {
                    vec![Event::Text(keys.into())]
                },
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(950., 440.),
                )),
                ..Default::default()
            };
            let mut sent = String::new();
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let mut look = editor_look(focus);
                    if owned
                        && let Some((words, id)) =
                            preview.early_keys(ui, &mut look, &screen, sequence)
                    {
                        preview.record(
                            screen.frame.as_ref(),
                            Some(id),
                            &words,
                            Some(sequence),
                            Some(sequence + 1),
                            Instant::now(),
                        );
                        sequence += 1;
                        sent += &words;
                    }
                    assert_eq!(look.keys_taken, owned && !keys.is_empty());
                    let (touched, typing) =
                        preview.paint(ui, &look, &mut screen, Some(sequence), owned);
                    if !touched.words.is_empty() {
                        preview.record(
                            screen.frame.as_ref(),
                            typing,
                            &touched.words,
                            Some(sequence),
                            Some(sequence + 1),
                            Instant::now(),
                        );
                        sequence += 1;
                        sent += &touched.words;
                    }
                });
            });
            assert_eq!(sent, keys, "each key must reach the writer exactly once");
            let text: String = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.text()),
                    _ => None,
                })
                .collect();
            if expected.is_empty() {
                assert!(!text.contains("ab"), "{text:?}");
            } else {
                assert!(text.contains(expected), "expected {expected} in {text:?}");
            }
            let frame = screen.frame.as_ref().unwrap();
            assert_eq!(frame.cursor, Some((2, 1)));
            assert_eq!(frame.rows[1][2].text, " ");
        }
    }

    #[test]
    fn focus_transfers_paste_and_resize_stay_on_the_layout_path() {
        let mut preview = Preview::for_session(&codex());
        let mut screen = Screen::default();
        screen.set(prompt(""), Default::default());
        let ctx = egui::Context::default();
        for (focus, width, events) in [
            (true, 950., vec![]),
            (
                false,
                950.,
                vec![Event::Text("a".into()), Event::Paste("b".into())],
            ),
            (
                false,
                950.,
                vec![
                    Event::PointerButton {
                        pos: egui::pos2(5., 10.),
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Modifiers::NONE,
                    },
                    Event::Text("c".into()),
                ],
            ),
            (false, 740., vec![Event::Text("d".into())]),
        ] {
            let input = egui::RawInput {
                focused: true,
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 440.),
                )),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let mut look = editor_look(focus);
                    assert!(preview.early_keys(ui, &mut look, &screen, 0).is_none());
                    assert!(!look.keys_taken);
                    screen.show(ui, &look);
                });
            });
        }
    }

    #[test]
    fn paint_restores_host_pixels_and_only_the_new_text_is_sent() {
        let mut preview = Preview::for_session(&codex());
        let mut screen = Screen::default();
        screen.set(prompt(""), Default::default());
        let ctx = egui::Context::default();
        for (focus, keys) in [(true, ""), (false, "abc"), (false, "d")] {
            let look = editor_look(focus);
            let input = egui::RawInput {
                focused: true,
                events: vec![Event::Text(keys.into())],
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(950., 440.),
                )),
                ..Default::default()
            };
            let mut result = None;
            let sequence = preview.edit.as_ref().map_or(0, |edit| edit.next);
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    result = Some(preview.paint(ui, &look, &mut screen, Some(sequence), true));
                });
            });
            let (touched, typing) = result.unwrap();
            assert_eq!(touched.words, keys);
            let frame = screen.frame.as_ref().unwrap();
            assert_eq!(frame.cursor, Some((2, 1)));
            assert_eq!(frame.rows[1][2].text, " ");
            if !focus {
                assert_eq!(typing, Some(touched.response.id));
                preview.record(
                    Some(frame),
                    typing,
                    keys,
                    Some(sequence),
                    Some(sequence + 1),
                    Instant::now(),
                );
                assert!(preview.edit.is_some());
            }
        }
        // A rejected write or lease change must throw the guess away.
        preview.record(
            screen.frame.as_ref(),
            Some(Id::new("other")),
            "e",
            Some(2),
            None,
            Instant::now(),
        );
        assert!(preview.edit.is_none() && preview.waiting);
    }
}
