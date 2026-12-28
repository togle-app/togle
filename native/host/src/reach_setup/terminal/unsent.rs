//! What a device gets about a terminal, before its picture is text. The host
//! only asks for the picture while it holds its table. The text of a large
//! screen takes longer than a key may wait, so it is written after that.
use super::{Later, change, gone, links, picture, refused, turned_out};
use anyhow::{Context, Result};
use serde_json::Value;
use std::sync::{Arc, Mutex, Weak};
use togle_native_reach::Sent;

/// The notes come out only together with their picture.
#[derive(Default)]
pub(crate) struct Unsent {
    notes: Vec<Value>,
    shot: Option<Shot>,
}

/// The same with its text. The right to see it can end while that is written.
/// Then the host looks once more before the notes go out.
pub(crate) struct Written {
    notes: Vec<Value>,
    /// Where the picture in them comes from.
    source: Option<Source>,
}

/// The view that a picture comes from.
pub(super) struct Source {
    pub lease: String,
    /// Gone as soon as that view is.
    pub here: Weak<()>,
    /// The request that it answers. The host sends other pictures by itself.
    pub request: Option<String>,
    /// The view ends if its device can't show the picture.
    pub ends: bool,
}

/// The picture of a terminal. It belongs to all the notes beside it.
pub(super) struct Shot {
    pub source: Source,
    pub compressed: bool,
    /// What went out before, if the viewer puts its screens together.
    pub before: Option<Arc<Mutex<Sent>>>,
    pub shown: Later,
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

    /// Writes the text of the picture. The notes keep their order.
    pub(crate) fn written(mut self) -> Written {
        let Some(shot) = self.shot else {
            return Written {
                notes: self.notes,
                source: None,
            };
        };
        let mut source = shot.source;
        match text(shot.shown, shot.compressed, shot.before) {
            Ok((text, new)) => {
                if !new {
                    // The answer goes out alone.
                    self.notes.drain(..self.notes.len().saturating_sub(1));
                }
                for note in &mut self.notes {
                    super::merge(&mut note["frame"], text.clone());
                }
                source.ends = false;
            }
            Err(error) => self.notes = vec![source.refusal(&error)],
        }
        Written {
            notes: self.notes,
            source: Some(source),
        }
    }
}

impl Written {
    /// The view whose picture is in the notes.
    pub(crate) fn lease(&self) -> Option<&str> {
        Some(&self.source.as_ref()?.lease)
    }

    /// Whether the notes can go out without another look at the host. Their
    /// view is still there, and it goes on.
    pub(crate) fn settled(&self) -> bool {
        let source = self.source.as_ref();
        source.is_none_or(|source| !source.ends && source.here.strong_count() > 0)
    }

    /// Whether that view is over, because its device can't show the picture.
    pub(crate) fn ends(&self) -> bool {
        self.source.as_ref().is_some_and(|source| source.ends)
    }

    pub(crate) fn notes(self) -> Vec<Value> {
        self.notes
    }

    /// The view ended meanwhile, so the picture stays here. `input` says
    /// whether the device may still use terminals.
    pub(crate) fn withheld(self, input: bool) -> Vec<Value> {
        let refusal = self.source.map(|source| source.refusal(&gone(input)));
        refusal.into_iter().collect()
    }
}

impl Source {
    fn refusal(&self, error: &anyhow::Error) -> Value {
        match &self.request {
            Some(id) => refused(id, error),
            None => turned_out(&self.lease, error),
        }
    }
}

/// What belongs into the notes, and whether there is a new picture in it.
fn text(shown: Later, compressed: bool, before: Option<Arc<Mutex<Sent>>>) -> Result<(Value, bool)> {
    let (mut text, snapshot) = shown()?;
    let Some(snapshot) = snapshot else {
        return Ok((text, false));
    };
    #[cfg(test)]
    writes();
    let screen = snapshot.screen();
    let frame = snapshot.frame();
    let frame = frame.context("This terminal has no screen")?;
    let view = screen.view.clone().unwrap_or_default();
    if let Some(before) = before {
        let mut sent = before.lock().unwrap();
        change(&mut text, &mut sent, screen.revision, frame, view)?;
    } else {
        picture(&mut text, frame, view.cursor, view.pastes, compressed)?;
        links(&mut text, view.marks);
    }
    Ok((text, true))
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
fn writes() {
    LOOK.with_borrow(|look| {
        if let Some(look) = look {
            look();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::Snapshot;
    use serde_json::json;
    use togle_session::{Cell, CellStyle, Frame, Rgb, Screen};

    /// `here` belongs to the view that it comes from.
    fn shot(here: &Arc<()>, cols: usize, request: Option<&str>, ends: bool) -> Shot {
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
            source: Source {
                lease: "view".into(),
                here: Arc::downgrade(here),
                request: request.map(str::to_owned),
                ends,
            },
            compressed: false,
            before: None,
            shown: Box::new(|| {
                let snapshot = Snapshot::owned(Screen {
                    revision: 4,
                    frame: Some(frame),
                    exit_code: None,
                    history_rows: 0,
                    kept: None,
                    view: None,
                });
                Ok((json!({}), Some(snapshot)))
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
        let here = Arc::default();
        let shot = shot(&here, 20, Some("keys"), false);
        let written = Unsent::new(notes, Some(shot)).written();
        assert!(written.lease() == Some("view") && !written.ends());
        assert!(written.settled());
        let notes = written.notes();
        assert_eq!(notes.len(), 2);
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
        let here = Arc::default();
        let written = Unsent::new(note(), Some(shot(&here, 400, None, true))).written();
        assert!(written.lease() == Some("view") && written.ends());
        // The host still has to end it.
        assert!(!written.settled());
        let notes = written.notes();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0]["lease"], "view");
        assert!(notes[0]["error"].is_string() && notes[0]["frame"].is_null());
        // A page of earlier rows is refused, and the view goes on.
        let page = shot(&here, 400, Some("page"), false);
        let written = Unsent::new(note(), Some(page)).written();
        assert!(!written.ends() && written.settled());
        let notes = written.notes();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0]["kind"], "terminal-response");
        assert_eq!(notes[0]["id"], "page");
        assert!(notes[0]["error"].is_string() && notes[0]["frame"].is_null());
    }

    #[test]
    fn the_host_looks_again_only_if_the_view_is_over() {
        // Notes without a picture never wait.
        assert!(Unsent::from(json!({"closed": true})).written().settled());
        let here = Arc::default();
        let note = json!({"kind": "terminal-output", "frame": {"next": 4}});
        let written = Unsent::new(vec![note], Some(shot(&here, 20, None, true))).written();
        assert!(written.settled());
        drop(here);
        assert!(!written.settled());
    }
}
