//! Jump to: one field that finds pages, sessions, tasks, messages, meetings
//! and commands. What it can't find, someone can ask Geni.
use crate::{theme::Palette, ui::Symbol, view::*};
use egui::{Context, Id, Key, Modifiers};
use taffy::prelude::JustifyContent;

/// Something that Jump to can open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub symbol: Symbol,
    pub name: String,
    /// Where it belongs, or the keys that open it.
    pub detail: String,
}

/// What the dialog shows.
pub struct Jump<'a> {
    pub text: &'a mut String,
    /// What fits the text.
    pub found: &'a [&'a Found],
    /// The one that Enter opens.
    pub chosen: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JumpAction {
    /// Another one is the chosen one now.
    Choose(usize),
    Open(usize),
    /// Hands the text to Geni.
    Ask,
    Close,
}

/// Which of them fit the text, by their places.
pub fn find(all: &[Found], text: &str) -> Vec<usize> {
    let text = text.to_lowercase();
    let fits = |found: &Found| {
        let words = format!("{} {}", found.name, found.detail);
        words.to_lowercase().contains(&text)
    };
    (0..all.len()).filter(|&at| fits(&all[at])).collect()
}

/// Shows the dialog. While it is open the arrows and Enter belong to it.
pub fn jump(ctx: &Context, narrow: bool, jump: Jump<'_>) -> Seen<JumpAction> {
    let p = crate::theme::palette(&ctx.style().visuals);
    let id = Id::new("jump-to");
    let field = id.with("text");
    let many = jump.found.len();
    let mut keys = Vec::new();
    ctx.input_mut(|input| {
        let mut chosen = jump.chosen;
        while many > 0 && input.consume_key(Modifiers::NONE, Key::ArrowDown) {
            chosen = (chosen + 1) % many;
            keys.push(JumpAction::Choose(chosen));
        }
        while many > 0 && input.consume_key(Modifiers::NONE, Key::ArrowUp) {
            chosen = (chosen + many - 1) % many;
            keys.push(JumpAction::Choose(chosen));
        }
        if input.consume_key(Modifiers::NONE, Key::Enter) {
            keys.push(match many {
                0 => JumpAction::Ask,
                _ => JumpAction::Open(chosen.min(many - 1)),
            });
        }
    });
    let moved = keys.iter().rev().find_map(|key| match key {
        JumpAction::Choose(at) => Some(*at),
        _ => None,
    });
    let chosen = moved.unwrap_or(jump.chosen);
    let tall = (ctx.content_rect().height() * 0.51).min(435.);
    let asks = format!("Ask Geni about “{}”", jump.text);
    let rows = jump.found.iter().enumerate().map(|(at, found)| {
        line(p, found.symbol, at == chosen)
            .id(("found", at))
            .when(moved == Some(at), El::nearest)
            .selected(at == chosen)
            .on(JumpAction::Open(at))
            .kids([
                text(&found.name).ellipsis().grow(),
                small(p, &found.detail).px(11.5).max_w_part(0.4),
            ])
    });
    let focused = ctx.memory(|memory| memory.has_focus(field));
    let search = row()
        .gap(8.)
        .pad((8., 12.))
        .mb(10.)
        .radius(8.)
        .fill(p.field)
        .ink(p.muted)
        .border(1., if focused { p.accent } else { p.border })
        .kids([
            icon(Symbol::Search, 17.),
            row().h(24.).grow().kid(input(
                p,
                field,
                jump.text,
                "Find a command, task, person or session…",
                13.,
            )),
        ]);
    let list = col()
        .id("found")
        .align(taffy::prelude::AlignItems::STRETCH)
        .max_h(tall)
        .scroll()
        .kids(rows)
        .kid_if(many == 0, || {
            line(p, Symbol::GeniSpark, false)
                .on(JumpAction::Ask)
                .kid(text(asks).min_w(0.))
        });
    let shown = Dialog {
        title: "Search and commands".to_owned(),
        width: 555.,
        body: block().kids([search, list]),
        footer: Vec::new(),
        close: JumpAction::Close,
    };
    let form = Form {
        pad: (!narrow).then_some(14.),
        start: Some(field),
        ..Form::default()
    };
    let mut seen = dialog_as(ctx, id, narrow, shown, form);
    // The pointer chooses only when it moves, so that the arrows can go on
    // under a pointer that rests.
    if ctx.input(|input| input.pointer.delta() != egui::Vec2::ZERO) {
        let under = (0..many).find(|at| {
            let answer = seen.answer(("found", *at));
            answer.is_some_and(egui::Response::contains_pointer)
        });
        if let Some(at) = under.filter(|at| *at != chosen) {
            seen.actions.push(JumpAction::Choose(at));
        }
    }
    seen.actions.extend(keys);
    seen
}

fn line<'a>(p: &'static Palette, symbol: Symbol, chosen: bool) -> El<'a, JumpAction> {
    press(p)
        .wide()
        .no_shrink()
        .justify(JustifyContent::FLEX_START)
        .gap(13.)
        .pad((11., 12.))
        .radius(9.)
        .px(14.)
        .when(chosen, |el| el.fill(p.tint).ink(p.accent).hover(|_| {}))
        .kid(icon(symbol, 17.))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, RawInput, Rect, pos2, vec2};

    fn found(name: &str, detail: &str) -> Found {
        Found {
            symbol: Symbol::Tasks,
            name: name.to_owned(),
            detail: detail.to_owned(),
        }
    }

    #[test]
    fn a_text_finds_names_and_places_in_any_case() {
        let all = [
            found("Write the release notes", "VEGA"),
            found("Local shell", "Studio PC"),
            found("Can we ship?", "Email · Maya Chen"),
        ];
        assert_eq!(find(&all, ""), [0, 1, 2]);
        assert_eq!(find(&all, "RELEASE"), [0]);
        assert_eq!(find(&all, "studio"), [1]);
        assert_eq!(find(&all, "ship? email"), [2]);
        assert!(find(&all, "zebra").is_empty());
    }

    struct Try {
        ctx: Context,
        text: String,
        all: Vec<Found>,
        chosen: usize,
        /// Where the rows were in the last frame, and the list around them.
        places: (Vec<Rect>, Rect),
    }

    impl Try {
        fn new(many: usize) -> Self {
            let ctx = Context::default();
            crate::theme::apply_desktop_style(&ctx);
            let all = (0..many).map(|at| found(&format!("Task {at}"), "VEGA"));
            Self {
                ctx,
                text: String::new(),
                all: all.collect(),
                chosen: 0,
                places: (Vec::new(), Rect::NOTHING),
            }
        }

        fn frame(&mut self, events: Vec<Event>) -> Vec<JumpAction> {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(900., 700.))),
                time: Some(self.ctx.cumulative_pass_nr() as f64 * 0.1),
                focused: true,
                events,
                ..Default::default()
            };
            let fits: Vec<&Found> = self.all.iter().collect();
            let mut actions = Vec::new();
            let _ = self.ctx.run(input, |ctx| {
                let shown = Jump {
                    text: &mut self.text,
                    found: &fits,
                    chosen: self.chosen,
                };
                let seen = jump(ctx, false, shown);
                let rows = (0..self.all.len()).map(|at| seen.place(("found", at)));
                let rows = rows.map(|row| row.unwrap_or(Rect::NOTHING)).collect();
                self.places = (rows, seen.place("found").unwrap_or(Rect::NOTHING));
                actions.extend(seen.actions);
            });
            for action in &actions {
                if let JumpAction::Choose(at) = action {
                    self.chosen = *at;
                }
            }
            actions
        }

        fn press(&mut self, key: Key) -> Vec<JumpAction> {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }])
        }
    }

    #[test]
    fn the_field_takes_the_letters_and_the_arrows_choose() {
        let mut one = Try::new(3);
        one.frame(vec![]);
        one.frame(vec![]);
        one.frame(vec![Event::Text("rel".to_owned())]);
        assert_eq!(one.text, "rel", "the field has the focus at once");
        assert_eq!(one.press(Key::ArrowDown), [JumpAction::Choose(1)]);
        assert_eq!(one.press(Key::Enter), [JumpAction::Open(1)]);
        assert_eq!(one.press(Key::ArrowUp), [JumpAction::Choose(0)]);
        assert_eq!(one.press(Key::ArrowUp), [JumpAction::Choose(2)]);
        assert_eq!(one.press(Key::ArrowDown), [JumpAction::Choose(0)]);
        assert_eq!(one.press(Key::Escape), [JumpAction::Close]);
    }

    #[test]
    fn the_list_moves_only_as_far_as_the_chosen_one_needs() {
        let mut one = Try::new(30);
        for _ in 0..4 {
            one.frame(vec![]);
        }
        for at in 1..20 {
            one.press(Key::ArrowDown);
            // Each press shows its effect in its own frame.
            let (row, list) = (one.places.0[at], one.places.1);
            assert!(row.top() >= list.top() - 0.6 && row.bottom() <= list.bottom() + 0.6);
        }
        let below = one.places.1.bottom() - one.places.0[19].bottom();
        assert!(below.abs() < 0.6, "{below}");
        for _ in 0..3 {
            one.press(Key::ArrowUp);
        }
        let stays = one.places.1.bottom() - one.places.0[19].bottom();
        assert!((stays - below).abs() < 0.1, "it moved without need");
    }

    #[test]
    fn a_text_that_fits_nothing_goes_to_geni() {
        let mut one = Try::new(0);
        one.frame(vec![]);
        assert_eq!(one.press(Key::ArrowDown), []);
        assert_eq!(one.press(Key::Enter), [JumpAction::Ask]);
    }

    #[test]
    fn a_pointer_that_rests_leaves_the_choice_to_the_arrows() {
        let mut one = Try::new(3);
        for _ in 0..4 {
            one.frame(vec![]);
        }
        let over = pos2(450., 410.);
        let moved = one.frame(vec![Event::PointerMoved(over)]);
        let moved = [
            moved,
            one.frame(vec![Event::PointerMoved(over + vec2(3., 0.))]),
        ]
        .concat();
        assert!(
            matches!(moved[..], [JumpAction::Choose(at), ..] if at > 0),
            "{moved:?}"
        );
        for _ in 0..12 {
            one.frame(vec![]);
        }
        let before = one.chosen;
        assert_eq!(one.press(Key::ArrowUp), [JumpAction::Choose(before - 1)]);
        assert!(one.frame(vec![]).is_empty());
    }
}
