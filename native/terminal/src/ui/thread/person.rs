//! The pictures of a message on a phone, and how far a message got.
use super::picture::{Loaded, SMALL, small};
use crate::ui::{
    Density, Ticks,
    page::{Face, Words},
};
use egui::{Id, Ui, vec2};

const TOUCH: Density = Density::Touch;

/// How far a message got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reached<'a> {
    Ticks(Ticks),
    /// It waits in the queue of the agent.
    Queued,
    /// Nobody knows whether the agent has it.
    Unconfirmed,
    /// It did not go out, and why.
    Failed(&'a str),
}

impl Default for Reached<'_> {
    fn default() -> Self {
        Self::Ticks(Ticks::Sent)
    }
}

/// A picture that came with a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture<'a> {
    pub name: &'a str,
    /// Asks its computer for it. Without one, only the name shows.
    pub id: Option<&'a str>,
    /// It is on this device and shows with the message.
    pub loaded: Option<Loaded>,
}

/// The room between two pictures.
const GAP: f32 = 8.;

/// How wide the pictures of a message are side by side.
pub fn attachments_width(ui: &Ui, pictures: &[Picture<'_>]) -> f32 {
    let widths = pictures.iter().map(|picture| match picture {
        Picture { id: None, name, .. } => Words::Note.width(ui, TOUCH, name),
        Picture {
            loaded: Some(_), ..
        } => SMALL,
        Picture { name, .. } => Face::link(ui, TOUCH, &format!("View {name}")).size.x,
    });
    let gaps = GAP * pictures.len().saturating_sub(1) as f32;
    // A part of a point less would put the last one on a line of its own.
    (widths.sum::<f32>() + gaps).ceil() + 1.
}

/// The pictures of a message, side by side. Returns the one someone pressed.
pub fn attachments<'a>(ui: &mut Ui, id: Id, pictures: &[Picture<'a>]) -> Option<Picture<'a>> {
    let mut chosen = None;
    let most = ui.available_width();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        for (index, picture) in pictures.iter().enumerate() {
            if picture.id.is_none() {
                Words::Note.show(ui, TOUCH, picture.name);
                continue;
            }
            let id = id.with(("picture", index));
            let pressed = if let Some(loaded) = picture.loaded {
                small(ui, id, picture.name, loaded, most)
            } else {
                let face = Face::link(ui, TOUCH, &format!("View {}", picture.name));
                let (_, place) = ui.allocate_space(face.size);
                face.place(ui, id, place, true).clicked()
            };
            if pressed {
                chosen = Some(*picture);
            }
        }
    });
    chosen
}
