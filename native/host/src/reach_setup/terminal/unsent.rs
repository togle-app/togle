//! What a device gets about a terminal, before its picture is text. The host
//! only takes the picture while it holds its table. The text of a large screen
//! takes longer than a key may wait, so it is written after that.
use super::{links, picture, refused, turned_out};
use crate::renderer::Snapshot;
use anyhow::{Context, Result};
use serde_json::{Value, json};

/// The notes come out only together with their picture.
#[derive(Default)]
pub(crate) struct Unsent {
    notes: Vec<Value>,
    shot: Option<Shot>,
}

/// The picture of a terminal. It belongs to all the notes beside it.
pub(super) struct Shot {
    pub lease: String,
    /// The request that it answers. The host sends other pictures by itself.
    pub request: Option<String>,
    /// The view ends if its device can't show this.
    pub ends: bool,
    pub compressed: bool,
    pub snapshot: Snapshot,
}

impl From<Vec<Value>> for Unsent {
    fn from(notes: Vec<Value>) -> Self {
        Self { notes, shot: None }
    }
}

impl From<Value> for Unsent {
    fn from(note: Value) -> Self {
        vec![note].into()
    }
}

impl Unsent {
    pub(super) fn new(notes: Vec<Value>, shot: Option<Shot>) -> Self {
        Self { notes, shot }
    }

    /// What the last note says about its terminal.
    pub(crate) fn frame(&mut self) -> Option<&mut Value> {
        self.notes.last_mut()?.get_mut("frame")
    }

    /// Writes the text of the picture. Returns the notes in their order, and
    /// the view that ends because its device can't show the picture.
    pub(crate) fn written(mut self) -> (Vec<Value>, Option<String>) {
        let Some(shot) = self.shot else {
            return (self.notes, None);
        };
        let error = match shot.text() {
            Ok(text) => {
                for note in &mut self.notes {
                    super::merge(&mut note["frame"], text.clone());
                }
                return (self.notes, None);
            }
            Err(error) => error,
        };
        let note = match &shot.request {
            Some(id) => refused(id, &error),
            None => turned_out(&shot.lease, &error),
        };
        (vec![note], shot.ends.then_some(shot.lease))
    }
}

impl Shot {
    fn text(&self) -> Result<Value> {
        let frame = self.snapshot.frame();
        let frame = frame.context("This terminal has no screen")?;
        let view = self.snapshot.screen().view.clone().unwrap_or_default();
        let mut text = json!({});
        picture(&mut text, frame, view.cursor, view.pastes, self.compressed)?;
        links(&mut text, view.marks);
        Ok(text)
    }
}

#[cfg(test)]
thread_local! {
    static LOOK: std::cell::RefCell<Option<Box<dyn Fn()>>> = const { std::cell::RefCell::new(None) };
}

/// Runs `work`, and `look` whenever this thread writes the text of a picture.
#[cfg(test)]
pub(crate) fn while_writing<T>(look: impl Fn() + 'static, work: impl FnOnce() -> T) -> T {
    struct Back;
    impl Drop for Back {
        fn drop(&mut self) {
            LOOK.set(None);
        }
    }
    LOOK.set(Some(Box::new(look)));
    let _back = Back;
    work()
}

#[cfg(test)]
pub(super) fn writes() {
    LOOK.with_borrow(|look| {
        if let Some(look) = look {
            look();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{Cell, CellStyle, Frame, Rgb, Screen};

    fn shot(cols: usize, request: Option<&str>, ends: bool) -> Shot {
        let cell = Cell {
            style: CellStyle::default(),
            text: "x".into(),
            foreground: Rgb::default(),
            background: Rgb::default(),
            selected: false,
        };
        let frame = Frame {
            rows: vec![vec![cell; cols]; 60],
            background: Rgb::default(),
            cursor: None,
        };
        Shot {
            lease: "view".into(),
            request: request.map(str::to_owned),
            ends,
            compressed: false,
            snapshot: Snapshot::owned(Screen {
                revision: 4,
                frame: Some(frame),
                exit_code: None,
                history_rows: 0,
                kept: None,
                view: None,
            }),
        }
    }

    #[test]
    fn a_screen_and_the_receipt_beside_it_keep_their_order_and_share_the_picture() {
        let frame = json!({"lease": "view", "next": 4, "reset": true});
        let notes = vec![
            json!({"kind": "terminal-output", "frame": frame}),
            json!({"kind": "terminal-response", "id": "keys", "frame": frame}),
        ];
        let (notes, over) = Unsent::new(notes, Some(shot(20, Some("keys"), false))).written();
        assert!(over.is_none() && notes.len() == 2);
        assert_eq!(notes[0]["kind"], "terminal-output");
        assert_eq!(notes[1]["id"], "keys");
        let text = notes[0]["frame"]["data"].as_str().unwrap();
        assert_eq!(text.matches(&"x".repeat(20)).count(), 60);
        assert_eq!(notes[0]["frame"], notes[1]["frame"]);
    }

    #[test]
    fn a_picture_that_a_device_cannot_show_never_goes_out_as_an_empty_one() {
        let note = || vec![json!({"kind": "terminal-output", "frame": {"next": 4}})];
        // The host sent it by itself, so the view ends.
        let (notes, over) = Unsent::new(note(), Some(shot(400, None, true))).written();
        assert_eq!(over.as_deref(), Some("view"));
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0]["lease"], "view");
        assert!(notes[0]["error"].is_string() && notes[0]["frame"].is_null());
        // A page of earlier rows is refused, and the view goes on.
        let page = shot(400, Some("page"), false);
        let (notes, over) = Unsent::new(note(), Some(page)).written();
        assert!(over.is_none() && notes.len() == 1);
        assert_eq!(notes[0]["kind"], "terminal-response");
        assert_eq!(notes[0]["id"], "page");
        assert!(notes[0]["error"].is_string() && notes[0]["frame"].is_null());
    }
}
