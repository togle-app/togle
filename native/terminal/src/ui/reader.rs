//! What a screen reader is told about the keyboard focus and about texts.
use egui::{
    Context, Event, FullOutput, Id, ImeEvent, Plugin, ViewportId,
    accesskit::{NodeId, Role, TreeUpdate},
};
use std::{collections::HashMap, time::Duration};

/// How many seconds a text that keeps changing waits for the reader. Windows
/// passes on one change in about two frames, and the others queue up. A text
/// that changed in every frame would still arrive after it had stopped. The
/// first change goes out at once, and the last one always arrives.
const PACE: f64 = 0.1;

/// egui lets a control have the focus for one frame before it is drawn. When
/// a dialog goes away in a frame that draws nothing, because the window hides
/// or closes, the focus is on the page behind it, which isn't there either.
/// accesskit ends the program when the focus is on a control that it was not
/// told about, so the reader hears of the window itself until the control is
/// there. Only what the reader is told changes. The focus stays as it is.
#[derive(Default)]
struct Reader {
    /// The texts of the terminals, as the reader knows them and in this frame.
    known: HashMap<Id, Id>,
    shown: HashMap<Id, Id>,
    /// When one of them last changed for the reader.
    changed: Option<f64>,
    /// Who had the keyboard then, as far as the reader knows.
    focus: Option<Id>,
    /// This frame lacks a text. The reader would lose the one that it has, so
    /// it hears nothing of the frame.
    waits: bool,
    /// The next frame has news that can't wait for a text.
    hurries: bool,
    /// Only the main window has a reader. Others are drawn in the middle of
    /// its frame.
    main: bool,
}

impl Reader {
    /// How long the reader still waits for this text of a terminal.
    fn left(&mut self, terminal: Id, text: Id, now: f64) -> Option<f64> {
        self.shown.insert(terminal, text);
        let moved = self.known.get(&terminal).is_some_and(|old| *old != text);
        let left = self.changed? + PACE - now;
        let waits = moved && !self.hurries && 0. < left && left <= PACE;
        self.waits |= waits;
        waits.then_some(left)
    }
}

impl Plugin for Reader {
    fn debug_name(&self) -> &'static str {
        "screen reader"
    }

    fn on_end_pass(&mut self, ctx: &Context) {
        self.main = ctx.viewport_id() == ViewportId::ROOT;
        if !self.main {
            return;
        }
        let focus = ctx.memory(|memory| memory.focused());
        let shown = std::mem::take(&mut self.shown);
        // A program answers a key only later. News of the key alone would
        // start the wait again, just before its answer.
        let terminal = |id: Id| self.known.contains_key(&id) || shown.contains_key(&id);
        let typed = focus.is_some_and(|id| !terminal(id))
            && ctx.input(|input| input.events.iter().any(types));
        let news = typed || focus != self.focus;
        if !self.waits && ctx.will_discard() {
            // Nobody hears of this pass. The next one of the same frame has
            // the news, but not the events.
            self.hurries |= news;
            return;
        }
        self.hurries = self.waits && news;
        if self.hurries {
            ctx.request_repaint();
        }
        if self.waits {
            return;
        }
        let old = std::mem::replace(&mut self.known, shown);
        let mut texts = self.known.iter();
        if texts.any(|(id, text)| old.get(id).is_some_and(|old| old != text)) {
            self.changed = Some(ctx.input(|input| input.time));
        }
        self.focus = focus;
    }

    fn output_hook(&mut self, output: &mut FullOutput) {
        if self.main && std::mem::take(&mut self.waits) {
            output.platform_output.accesskit_update = None;
            return;
        }
        let Some(update) = &mut output.platform_output.accesskit_update else {
            return;
        };
        let there = update.nodes.iter().any(|(id, _)| *id == update.focus);
        if !there && let Some(tree) = &update.tree {
            update.focus = tree.root;
            if self.main {
                // The control itself is news as soon as it is there.
                self.focus = None;
            }
        }
        close_texts(update);
    }
}

/// Whether this can change a text field or move the cursor in it.
fn types(event: &Event) -> bool {
    matches!(
        event,
        Event::Key { pressed: true, .. }
            | Event::Text(_)
            | Event::Paste(_)
            | Event::Cut
            | Event::Ime(ImeEvent::Preedit(_) | ImeEvent::Commit(_))
    )
}

/// A text that ends with a line break has an empty last line. From the end of
/// the line before it, accesskit takes a step of one letter into that line,
/// where no letter is, and the program ends when the reader asks where that
/// is. So the reader gets the lines that have something in them. The text
/// stays the same, and a cursor in the empty line is behind the line break.
fn close_texts(update: &mut TreeUpdate) {
    // How many letters each line has, with its line break.
    let lines: HashMap<NodeId, usize> = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::TextRun)
        .map(|(id, node)| (*id, node.character_lengths().len()))
        .collect();
    let mut gone = Vec::new();
    for (_, text) in &mut update.nodes {
        let [.., before, last] = text.children() else {
            continue;
        };
        let (before, last) = (*before, *last);
        let (Some(end), Some(0)) = (lines.get(&before), lines.get(&last)) else {
            continue;
        };
        if let Some(mut selection) = text.text_selection().copied() {
            for place in [&mut selection.anchor, &mut selection.focus] {
                if place.node == last {
                    (place.node, place.character_index) = (before, *end);
                }
            }
            text.set_text_selection(selection);
        }
        let mut kept = text.children().to_vec();
        kept.pop();
        text.set_children(kept);
        gone.push(last);
    }
    if !gone.is_empty() {
        update.nodes.retain(|(id, _)| !gone.contains(id));
    }
}

/// Once for each context. egui ignores the plugin when it has it already.
pub fn prepare(ctx: &Context) {
    ctx.add_plugin(Reader::default());
}

/// Whether the reader hears of this text only later. The frame then needs no
/// rows for it, and another frame follows in time. Nobody has measured a
/// phone, so it tells every change.
pub fn waits(ctx: &Context, terminal: Id, text: &str) -> bool {
    if ctx.viewport_id() != ViewportId::ROOT || crate::theme::on_phone(ctx) {
        return false;
    }
    let now = ctx.input(|input| input.time);
    let text = Id::new(text);
    let left = ctx.with_plugin(|reader: &mut Reader| reader.left(terminal, text, now));
    let Some(left) = left.flatten() else {
        return false;
    };
    crate::canvas::after(ctx, Duration::from_secs_f64(left));
    true
}

#[cfg(test)]
mod pace;
#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Id, RawInput, TextEdit, accesskit::NodeId};

    /// Which control has the focus, for the reader, and whether it is there.
    /// A frame without the field gives it the focus, as a dialog that closes.
    fn told(ctx: &Context, draws: bool) -> (NodeId, bool) {
        let output = ctx.run(RawInput::default(), |ctx| {
            if !draws {
                ctx.memory_mut(|memory| memory.request_focus(Id::new("field")));
            } else {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.add(TextEdit::singleline(&mut String::new()).id(Id::new("field")));
                });
            }
        });
        let update = output.platform_output.accesskit_update.expect("a tree");
        let there = update.nodes.iter().any(|(id, _)| *id == update.focus);
        (update.focus, there)
    }

    #[test]
    fn the_focus_is_always_on_something_that_is_there() {
        for prepared in [false, true] {
            let ctx = Context::default();
            ctx.enable_accesskit();
            if prepared {
                prepare(&ctx);
                prepare(&ctx);
            }
            let field = Id::new("field");
            told(&ctx, true);
            // Without help egui names a field that this frame didn't draw.
            assert_eq!(told(&ctx, false).1, prepared);
            let kept = ctx.memory(|memory| memory.focused());
            assert_eq!(kept, Some(field), "the focus itself stays");
            let shown = told(&ctx, true);
            assert_eq!(shown, (NodeId(field.value()), true));
        }
    }

    /// One line break is the smallest text that ended the program.
    #[test]
    fn a_reader_can_step_to_the_end_of_a_text_with_an_empty_last_line() {
        for words in ["\n", "a\n", "a\n\n", "a\nb", "a", ""] {
            let ctx = Context::default();
            ctx.enable_accesskit();
            prepare(&ctx);
            let field = Id::new("field");
            let frame = || {
                let output = ctx.run(RawInput::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let mut text = words.to_owned();
                        let shown = TextEdit::multiline(&mut text).id(field).show(ui);
                        shown.response.request_focus();
                        // The cursor is behind the last letter.
                        let end = egui::text::CCursor::new(words.chars().count());
                        let mut state = shown.state;
                        let range = egui::text::CCursorRange::one(end);
                        state.cursor.set_char_range(Some(range));
                        state.store(ui.ctx(), field);
                    });
                });
                output.platform_output.accesskit_update.expect("a tree")
            };
            frame();
            let tree = accesskit_consumer::Tree::new(frame(), true);
            let id = NodeId(field.value());
            let node = tree.state().node_by_id(id).expect("the field");
            let text = node.document_range();
            assert_eq!(text.text(), words);
            let cursor = node.text_selection().expect("a cursor");
            assert!(cursor.end().is_document_end(), "{words:?}");
            // As `MoveEndpointByUnit` of Windows, which first asks for the end.
            for (mut from, line) in [(text.start(), true), (text.start(), false)] {
                for _ in 0..10 {
                    if from.is_document_end() {
                        break;
                    }
                    let to = match line {
                        true => from.forward_to_line_end(),
                        false => from.forward_to_character_end(),
                    };
                    let mut part = from.to_degenerate_range();
                    part.set_end(to);
                    let _ = (part.text(), part.bounding_boxes());
                    let _ = to.to_degenerate_range().bounding_boxes();
                    from = to;
                }
                assert!(from.is_document_end(), "{words:?}");
            }
        }
    }
}
