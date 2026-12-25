//! Some Codex redraws arrive a whole burst of keystrokes late, even on the
//! same machine. Preview only confirmed, ordinary typing in its input box.
use super::{Frame, Live, Look, Screen, after, screen::Touched};
use eframe::egui::{Event, Id, Modifiers, Ui};
use std::time::Instant;
use togle_native_terminal::{ahead::Ahead, keyboard::Held};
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
        && !live.sending()
}

fn shortcut(modifiers: Modifiers) -> bool {
    modifiers.command || modifiers.mac_cmd || modifiers.ctrl || modifiers.alt
}

fn interrupts(event: &Event) -> bool {
    match event {
        Event::Key {
            pressed: true,
            key,
            modifiers,
            ..
        } => shortcut(*modifiers) || !Held::default().press(*key, *modifiers).is_empty(),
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
/// Require the actual text events to explain every byte of the write.
fn typed(events: &[Event], mut words: &str) -> bool {
    if words.is_empty() || words.len() > 256 || words.chars().any(char::is_control) {
        return false;
    }
    for event in events {
        if let Event::Text(text) = event {
            let Some(rest) = words.strip_prefix(text.as_str()) else {
                return false;
            };
            words = rest;
        }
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
        self.waiting |= self.edit.take().is_some();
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
            && (live.input != Some(edit.next) || !edit.came(frame, Instant::now()))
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
        self.paint(ui, look, screen, live.input)
    }

    fn paint(
        &mut self,
        ui: &mut Ui,
        look: &Look<'_>,
        screen: &mut Screen,
        sequence: Option<u64>,
    ) -> (Touched, Option<Id>) {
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
            Some(edit) => edit.draw(ui, look, screen),
            None => screen.show(ui, look),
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

    /// Input belongs solely to Live. Its next sequence proves this write
    /// went through once. A sequence is never a receipt for visible pixels.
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
        let next = live.input.filter(|_| live_editor(live));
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
                        && edit.focus == focus
                        && (frame.cursor.is_some() || edit.ahead.line(frame, now).is_some())
                },
            )
        {
            let edit = self.edit.get_or_insert_with(|| {
                Box::new(Edit {
                    focus,
                    next,
                    ahead: Ahead::default(),
                })
            });
            edit.next = next;
            edit.ahead.typed(frame, words, now);
            if edit.ahead.line(frame, now).is_some() {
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
        self.ahead.line(frame, now).is_some() || self.ahead.recent_echo(now)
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
    fn paint_restores_host_pixels_and_only_the_new_text_is_sent() {
        let mut preview = Preview::for_session(&codex());
        let mut screen = Screen::default();
        screen.set(prompt(""), Default::default());
        let ctx = egui::Context::default();
        for (focus, keys) in [(true, ""), (false, "abc"), (false, "d")] {
            let look = Look {
                title: "Codex",
                fit: true,
                follows: true,
                writable: true,
                back: 0,
                above: Some(0),
                focus,
                quiet: false,
                keys_taken: false,
                files: Some(true),
                away: false,
            };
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
                    result = Some(preview.paint(ui, &look, &mut screen, Some(sequence)));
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
