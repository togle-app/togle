//! The name of the assistant in the settings: those of the computer where it
//! runs, and those of a phone that looks after a server.
use super::{Button, End, Field, Line, Mark, Row};
use crate::view::Look;
use togle_session::assistant::{DEFAULT_NAME, INVALID, Identity, Rename, valid};

/// The most letters of a name.
const LONGEST: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// Someone left the field or pressed Enter in it.
    Save,
    /// Another device saved a name meanwhile. Takes that one.
    Take,
    /// Saves the own words over the name from the other device.
    Keep,
}

/// The name in the field, and the saved one that it changes.
#[derive(Default)]
pub struct Naming {
    text: String,
    was: Option<Identity>,
    /// The name that the computer has now.
    saved: Option<Identity>,
    /// The computer still saves these words.
    waits: bool,
}

impl Naming {
    /// Follows the saved name as long as nobody types another one.
    pub fn follow(&mut self, saved: &Identity) {
        if !self.edited() || self.text.trim() == saved.name {
            self.text.clone_from(&saved.name);
            self.was = Some(saved.clone());
        }
        self.saved = Some(saved.clone());
    }

    /// Someone typed a name that no computer has yet.
    pub fn edited(&self) -> bool {
        let was = self.was.as_ref();
        was.is_some_and(|was| self.text.trim() != was.name)
    }

    /// The name that another device saved while someone types one here.
    fn other(&self) -> Option<&Identity> {
        let changed = self.edited() && self.was != self.saved;
        self.saved.as_ref().filter(|_| changed)
    }

    /// Does what a press means here. Returns the name for the computer, once.
    /// Fails with the words for the person.
    pub fn act(&mut self, press: Press) -> Result<Option<Rename>, &'static str> {
        match press {
            Press::Save if self.other().is_some() => Ok(None),
            Press::Save => self.change(),
            Press::Take => {
                if let Some(saved) = self.saved.clone() {
                    self.settle(saved);
                }
                Ok(None)
            }
            Press::Keep => {
                self.was.clone_from(&self.saved);
                self.change()
            }
        }
    }

    fn change(&mut self) -> Result<Option<Rename>, &'static str> {
        let Some(was) = self.was.as_ref().filter(|_| !self.waits) else {
            return Ok(None);
        };
        let name = match self.text.trim() {
            "" => DEFAULT_NAME,
            name => name,
        };
        let name = name.to_owned();
        if name == was.name {
            self.text = name;
            return Ok(None);
        }
        if !valid(&name) {
            return Err(INVALID);
        }
        let at = was.at.clone();
        self.waits = true;
        Ok(Some(Rename { at, name }))
    }

    /// The computer has this name now.
    pub fn settle(&mut self, saved: Identity) {
        self.text.clone_from(&saved.name);
        self.was = Some(saved.clone());
        self.saved = Some(saved);
        self.waits = false;
    }

    /// The words stay in the field for another try.
    pub fn failed(&mut self) {
        self.waits = false;
    }

    pub fn waits(&self) -> bool {
        self.waits
    }

    /// The row with the field. `free` says whether the computer can answer.
    pub fn lines<'a, K: 'a>(
        &'a mut self,
        free: bool,
        wrap: impl Fn(Press) -> K,
    ) -> Vec<Line<'a, K>> {
        if self.was.is_none() {
            return Vec::new();
        }
        let other = self.other().map(|saved| saved.name.clone());
        let free = free && !self.waits;
        let field = Field::new("Assistant name", &mut self.text)
            .limit(LONGEST)
            .enabled(free)
            .enter(wrap(Press::Save))
            .leave(wrap(Press::Save));
        let note = match self.waits {
            true => "Saving…",
            false => "Used in your conversation.",
        };
        let row = Row::new("Assistant name")
            .mark(Mark::Geni)
            .note(note)
            .end(End::Field(field));
        let mut lines = vec![Line::Row(row)];
        lines.extend(other.map(|name| {
            let button =
                |words: &str, press| Button::new(Look::Soft, words, wrap(press)).when(free);
            Line::Review(vec![
                Line::Strong(format!("The saved name changed to {name}.")),
                Line::Buttons(vec![
                    button("Use saved name", Press::Take),
                    button("Save my name", Press::Keep),
                ]),
            ])
        }));
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(name: &str) -> Identity {
        Identity {
            name: name.into(),
            at: format!("revision-{name}"),
        }
    }

    fn typed(words: &str) -> Naming {
        let mut naming = Naming::default();
        naming.follow(&saved("Geni"));
        naming.text = words.into();
        naming
    }

    #[test]
    fn an_empty_name_is_geni_again_and_a_wrong_one_stays_in_the_field() {
        let mut naming = typed("Geni");
        assert!(!naming.edited());
        assert_eq!(naming.act(Press::Save), Ok(None), "nothing changed");
        naming.settle(saved("Mira"));
        naming.text = " ".into();
        let change = naming.act(Press::Save).unwrap().expect("a change");
        assert_eq!(
            (change.name.as_str(), change.at.as_str()),
            ("Geni", "revision-Mira")
        );
        naming.failed();
        naming.text = "7 of 9".into();
        assert_eq!(naming.act(Press::Save), Err(INVALID));
        assert!(naming.edited(), "the words stay for another try");
        // The answer of the computer doesn't take away what someone types.
        naming.follow(&saved("Mira"));
        assert_eq!(naming.text, "7 of 9");
    }

    #[test]
    fn a_name_goes_out_once() {
        let mut naming = typed(" Éva ");
        let change = naming.act(Press::Save).unwrap().expect("a change");
        assert_eq!(change.name, "Éva");
        // Enter also takes the focus out of the field.
        assert_eq!(naming.act(Press::Save), Ok(None));
        naming.settle(saved("Éva"));
        assert!(!naming.edited() && !naming.waits());
        assert_eq!(naming.act(Press::Save), Ok(None));
    }

    /// Two devices change the name at the same time. Neither one loses its
    /// words, and the later one decides on purpose.
    #[test]
    fn a_name_from_another_device_is_never_overwritten_by_leaving_the_field() {
        let mut naming = typed("Éva");
        naming.follow(&saved("Nora"));
        assert!(naming.other().is_some() && naming.text == "Éva");
        assert_eq!(naming.act(Press::Save), Ok(None));
        let change = naming.act(Press::Keep).unwrap().expect("a change");
        assert_eq!(
            (change.name.as_str(), change.at.as_str()),
            ("Éva", "revision-Nora")
        );

        let mut naming = typed("Éva");
        naming.follow(&saved("Nora"));
        assert_eq!(naming.act(Press::Take), Ok(None));
        assert!(naming.text == "Nora" && !naming.edited());
        // Both devices chose the same one.
        let mut naming = typed("Nora");
        naming.follow(&saved("Nora"));
        assert!(naming.other().is_none() && !naming.edited());
    }
}
