//! What a screen reader is told about the keyboard focus.
use egui::{Context, FullOutput, Plugin};

/// egui lets a control have the focus for one frame before it is drawn. When
/// a dialog goes away in a frame that draws nothing, because the window hides
/// or closes, the focus is on the page behind it, which isn't there either.
/// accesskit ends the program when the focus is on a control that it was not
/// told about, so the reader hears of the window itself until the control is
/// there. Only what the reader is told changes. The focus stays as it is.
struct Reader;

impl Plugin for Reader {
    fn debug_name(&self) -> &'static str {
        "screen reader"
    }

    fn output_hook(&mut self, output: &mut FullOutput) {
        let Some(update) = &mut output.platform_output.accesskit_update else {
            return;
        };
        let there = update.nodes.iter().any(|(id, _)| *id == update.focus);
        if !there && let Some(tree) = &update.tree {
            update.focus = tree.root;
        }
    }
}

/// Once for each context. egui ignores the plugin when it has it already.
pub fn prepare(ctx: &Context) {
    ctx.add_plugin(Reader);
}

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
}
