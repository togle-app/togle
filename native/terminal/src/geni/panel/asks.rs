//! What the panel asks before something is lost. It takes the place of the
//! conversation until someone decides.
use super::{Act, Drawing, Geni};
use togle_native_terminal::{
    pages::geni::{self as page, Ask, GeniAction},
    view::{Look, btn},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::geni) enum Asks {
    /// Whether to clear the turns that were there when it came up. None when
    /// there were none.
    Clear(Option<String>),
    /// Whether these words take the place of the draft.
    Replace(String),
}

/// What someone decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::geni) enum Decision {
    Keep,
    Clear,
    Replace,
}

impl Geni {
    pub(in crate::geni) fn ask_clear(&mut self) {
        self.asks = Some(Asks::Clear(self.messages.seen()));
    }

    pub(in crate::geni) fn ask_replace(&mut self, words: String) {
        self.asks = Some(Asks::Replace(words));
    }

    pub(super) fn decide(&mut self, decision: Decision) {
        let asks = self.asks.take();
        self.take_focus = true;
        match (decision, asks) {
            (Decision::Clear, Some(Asks::Clear(Some(seen)))) => {
                if self.messages.clear_seen(&seen) {
                    self.offered_screen = None;
                    self.prompt_error = None;
                }
            }
            (Decision::Replace, Some(Asks::Replace(words))) => self.write(words),
            _ => {}
        }
    }

    pub(super) fn ask_page<'a>(&self, draw: &Drawing<'_>, asks: &Asks) -> Ask<'a, Act> {
        let p = draw.p;
        let decide = |look, words: &str, decision| {
            btn(p, look, words).on(GeniAction::Do(Act::Decide(decision)))
        };
        let keep = |words: &str| decide(Look::Outline, words, Decision::Keep);
        let page = |title: &str, words: Vec<String>, buttons| Ask {
            title: title.to_owned(),
            words,
            warning: None,
            own: None,
            wide: None,
            buttons,
        };
        let seen = match asks {
            Asks::Replace(words) => {
                let more = "The new question will be editable before you send it.";
                return page(
                    "Replace your unsent draft?",
                    vec![words.clone(), more.to_owned()],
                    vec![
                        keep("Keep my draft"),
                        decide(Look::Soft, "Replace draft", Decision::Replace),
                    ],
                );
            }
            Asks::Clear(None) => {
                return page("Nothing to clear", Vec::new(), vec![keep("Done")]);
            }
            Asks::Clear(Some(seen)) => seen,
        };
        let changed = self.messages.seen().as_ref() != Some(seen);
        let host = draw.host();
        let saved = self.messages.is_saved();
        let main = self.talks.front().is_none();
        let what = match (main, saved) {
            (true, true) => format!(
                "This removes the visible messages for this profile on {host} and devices sharing its history."
            ),
            (false, true) => format!(
                "This removes the messages of this conversation on {host} and devices sharing its history."
            ),
            (_, false) => "This removes the visible messages in this window.".to_owned(),
        };
        let stays = if main {
            "Your draft, source conversations and named Geni sessions stay in place."
        } else {
            "Your draft, the original and the main conversation stay in place."
        };
        let (title, clear) = if saved {
            ("Clear saved conversation?", "Clear saved chat")
        } else {
            ("Clear this conversation?", "Clear chat")
        };
        let clear = decide(Look::Danger, clear, Decision::Clear).disabled(changed);
        let mut ask = page(
            title,
            vec![format!("{what} {stays}")],
            vec![keep("Cancel"), clear],
        );
        ask.warning = changed
            .then(|| "The conversation changed. Review it again before clearing.".to_owned());
        ask
    }
}

/// A few words in place of the conversation, with what helps.
pub(super) fn away<'a>(
    draw: &Drawing<'_>,
    words: impl Into<String>,
    help: (&str, GeniAction<Act>),
) -> page::Body<'a, Act> {
    page::Body::Ask(Ask {
        title: draw.host().to_owned(),
        words: vec![words.into()],
        warning: None,
        own: None,
        buttons: Vec::new(),
        wide: Some(btn(draw.p, Look::Soft, help.0).on(help.1)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geni::assistant::Known;

    #[test]
    fn nothing_replaces_a_draft_before_someone_says_so() {
        let mut geni = Geni::default();
        geni.stage("/updates".into());
        assert_eq!(geni.draft.text, "/updates");
        geni.stage("/updates".into());
        assert_eq!(geni.asks, None, "it is there already");
        geni.stage("/tasks".into());
        assert_eq!(geni.asks, Some(Asks::Replace("/tasks".into())));
        geni.decide(Decision::Keep);
        assert_eq!((&*geni.draft.text, &geni.asks), ("/updates", &None));
        geni.stage("/tasks".into());
        geni.decide(Decision::Replace);
        assert_eq!(geni.draft.text, "/tasks");
    }

    #[test]
    fn a_conversation_that_grew_is_not_cleared() {
        let mut geni = Geni::default();
        geni.ask_clear();
        assert_eq!(geni.asks, Some(Asks::Clear(None)));
        geni.messages.known("What is open?".into(), Known::Work);
        geni.ask_clear();
        geni.messages.known("What is today?".into(), Known::Agenda);
        geni.decide(Decision::Clear);
        assert_eq!(geni.messages.past().len(), 2);
        geni.ask_clear();
        geni.draft.text = "A draft".into();
        geni.decide(Decision::Clear);
        assert!(geni.messages.is_empty() && geni.draft.text == "A draft");
    }
}
