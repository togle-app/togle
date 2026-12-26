//! How a computer writes down its own recordings: what it still needs, how
//! far it is, and what someone can do about it. The recap in the panel of
//! Geni and the recordings of a meeting show the same.
use crate::{theme::Palette, ui::Symbol, view::*};
use egui::Color32;
use taffy::prelude::{AlignItems, percent};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WritingAction {
    /// This computer writes down what has no words yet.
    Here,
    /// The AI account does it, and gets the recording for that.
    Online,
    /// Ends what runs. The recording stays.
    Stop,
    /// Fetches speech recognition first.
    Download,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Plain,
    Working,
    Problem,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Writing {
    /// What happens now, what is missing, or what went wrong.
    pub text: String,
    pub tone: Tone,
    /// Of a hundred.
    pub part: Option<u8>,
    /// Where the sound goes.
    pub note: Option<String>,
    /// The buttons, the best one first.
    pub offers: Vec<(WritingAction, String)>,
}

fn track<'a, A: 'a>(p: &'static Palette, part: u8) -> El<'a, A> {
    let done = f32::from(part.min(100)) / 100.;
    block().wide().h(4.).radius(2.).fill(p.hair).kid(
        block()
            .h(4.)
            .radius(2.)
            .fill(p.accent)
            .css(|css| css.size.width = percent(done)),
    )
}

/// `act` turns a press into what the page around it understands.
pub fn writing<'a, A: Clone + 'a>(
    p: &'static Palette,
    one: &'a Writing,
    act: impl Fn(WritingAction) -> A,
) -> El<'a, A> {
    let words = |ink: Color32| {
        text(&one.text)
            .px(13.)
            .line(1.5)
            .ink(ink)
            .words(Wrap::Normal)
    };
    let first = match one.tone {
        Tone::Plain => words(p.body),
        Tone::Problem => row()
            .wide()
            .align(AlignItems::START)
            .gap(8.)
            .ink(p.warn)
            .kids([
                icon(Symbol::Alert, 16.).fixed().mt(2.),
                words(p.warn).grow(),
            ]),
        Tone::Working => row()
            .wide()
            .align(AlignItems::START)
            .gap(8.)
            .ink(p.accent)
            .kids([
                state_mark(p, State::Working, 17., 0.).fixed().mt(1.),
                words(p.accent).grow(),
            ]),
    };
    let offers = one.offers.iter().enumerate().map(|(at, (action, words))| {
        let look = match action {
            WritingAction::Stop => Look::Quiet,
            WritingAction::Online => Look::Text,
            _ if at == 0 => Look::Soft,
            _ => Look::Quiet,
        };
        btn(p, look, words).on(act(*action))
    });
    col()
        .align(AlignItems::START)
        .gap(8.)
        .wide()
        .kid(first)
        .maybe(one.part.map(|part| track(p, part)))
        .maybe(one.note.as_ref().map(|note| small(p, note)))
        .kid_if(!one.offers.is_empty(), || {
            row().wrap().gap(8.).kids(offers.collect::<Vec<_>>())
        })
}

/// Someone recorded, and all of it was silence.
pub const SILENT: &str = "Nobody spoke in this recording.";
