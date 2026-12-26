//! The picture that goes with a reply, in the reply box of a phone. It stays
//! there, with how far it got, until its computer has it.
use super::{Symbol, banner::place};
use crate::view::{self, *};
use egui::Ui;
use taffy::prelude::JustifyContent;

/// How high a finger needs what it presses.
const HIGH: f32 = 44.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureAction {
    Open,
    /// Takes it out of the reply, or does what `drop` says.
    Drop,
}

#[derive(Clone, Copy, Debug)]
pub struct AttachedPicture<'a> {
    pub name: &'a str,
    /// How far it got, once it is on its way.
    pub state: &'a str,
    /// What a person can do about it then. Before that, a cross removes it.
    pub drop: Option<&'a str>,
}

impl AttachedPicture<'_> {
    pub fn show(self, ui: &mut Ui) -> Option<PictureAction> {
        let p = view::colors(ui);
        let open = press(p)
            .justify(JustifyContent::START)
            // What has no room beside this much of the name goes below it.
            .flexes(1., 1., 120.)
            .min_w(0.)
            .min_h(HIGH)
            .pad((4., 7.))
            .font(13., 510)
            .kids([
                icon(Symbol::Paperclip, 16.).ink(p.muted),
                text(self.name).ellipsis(),
            ])
            .label(self.name)
            .on(PictureAction::Open);
        let waits = self.state.is_empty();
        let state = (!waits).then(|| small(p, self.state).nowrap());
        let drop = match self.drop {
            Some(label) => Some(btn(p, Look::Text, label)),
            None if waits => {
                Some(btn_icon(p, Look::Quiet, Symbol::SmallX, 15., "Remove image").w(HIGH))
            }
            None => None,
        };
        let drop = drop.map(|el| el.min_h(HIGH).on(PictureAction::Drop));
        let chip = row()
            .wrap()
            .gaps(0., 4.)
            .pad((0., 5.))
            .radius(10.)
            .border(1., p.line)
            .fill(p.raised)
            .kid(open)
            .maybe(state)
            .maybe(drop);
        place(ui, "attached-picture", chip)
    }
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::ui::stage::Stage;

    #[test]
    fn a_picture_says_its_name_its_state_and_what_ends_it() {
        let picture = AttachedPicture {
            name: "A long name of a photo from the last summer.png",
            state: "",
            drop: None,
        };
        let sent = AttachedPicture {
            state: "Uploading image…",
            drop: Some("Cancel upload"),
            ..picture
        };
        for width in [190., 330., 700.] {
            let stage = Stage::new(width);
            for (picture, end) in [(picture, "Remove image"), (sent, "Cancel upload")] {
                let shown = stage.show(|ui| picture.show(ui));
                let (name, place) = (shown.at(picture.name), shown.at(end));
                assert!(place.height() >= 39. && name.height() >= 44.);
                assert!(name.right() <= place.left() + 0.5 || name.bottom() <= place.top() + 0.5);
                assert_eq!(shown.has("Uploading image…"), !picture.state.is_empty());
                let open = stage.press(picture.name, |ui| picture.show(ui));
                assert_eq!(open, Some(PictureAction::Open));
                let drop = stage.press(end, |ui| picture.show(ui));
                assert_eq!(drop, Some(PictureAction::Drop));
            }
            // The computer reads it. Nothing can stop that.
            let read = AttachedPicture { drop: None, ..sent };
            let shown = stage.show(|ui| read.show(ui));
            assert_eq!(shown.buttons(), [(read.name, true)]);
        }
    }
}
