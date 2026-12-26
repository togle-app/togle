//! The main conversation, and those about one letter or event. Each has its
//! own questions and its own draft, and none of them reads another.
use super::{
    Geni, assistant,
    facts::{Around, Beside, Opened, Thing},
};
use assistant::{Conversation, PromptDraft};
use togle_session::{GeniScreen, geni_threads::Topic};

/// What a conversation is about.
#[derive(Clone, Debug)]
pub(super) struct About {
    /// The name that a computer keeps it under.
    pub topic: Topic,
    pub thing: Thing,
}

impl PartialEq for About {
    fn eq(&self, other: &Self) -> bool {
        self.topic.id == other.topic.id
    }
}

/// A conversation that waits behind the one in front.
#[derive(Default)]
struct Kept {
    messages: Conversation,
    draft: PromptDraft,
    problem: Option<String>,
    offered: Option<GeniScreen>,
}

impl Kept {
    fn is_empty(&self) -> bool {
        self.messages.is_empty() && self.draft.is_empty()
    }
}

/// The conversations that keep their turns here. A computer has the others.
const KEPT: usize = 12;

#[derive(Default)]
pub(super) struct Talks {
    /// None is the main conversation.
    front: Option<About>,
    /// What another page asked about, until its name is known.
    wanted: Option<Option<Thing>>,
    /// The page beside the panel in the last frame.
    page: Beside,
    kept: Vec<(Option<About>, Kept)>,
}

impl Talks {
    /// No other page asked about something that has not come up yet.
    pub(super) fn settled(&self) -> bool {
        self.wanted.is_none()
    }

    /// Another page named an item that has not come up yet.
    pub(super) fn names_item(&self) -> bool {
        matches!(self.wanted, Some(Some(_)))
    }

    pub(super) fn front(&self) -> Option<&About> {
        self.front.as_ref()
    }

    pub(super) fn has_drafts(&self) -> bool {
        self.kept.iter().any(|(_, kept)| !kept.draft.is_empty())
    }

    pub(super) fn forget_wanted(&mut self) {
        self.wanted = None;
    }

    /// These items belong to another agent now, which knows none of the turns.
    fn start_over(&mut self, moved: impl Fn(&Topic) -> bool) {
        for (about, kept) in &mut self.kept {
            if about.as_ref().is_some_and(|about| moved(&about.topic)) {
                kept.messages = Conversation::default();
                kept.draft.connection_changed();
            }
        }
        self.kept.retain(|(_, kept)| !kept.is_empty());
    }

    /// Another account has other conversations. The drafts stay for a review.
    pub(super) fn disconnect(&mut self) {
        for (_, kept) in &mut self.kept {
            kept.messages.disconnect();
            kept.draft.connection_changed();
        }
        self.kept.retain(|(_, kept)| !kept.is_empty());
    }
}

/// The letters and events have conversations of their own. A question about
/// anything else belongs to the main one.
fn own(thing: &Thing) -> bool {
    matches!(thing, Thing::Letter(_) | Thing::Event(_) | Thing::Past(_))
}

impl Opened {
    pub(super) fn about(&self) -> Option<About> {
        own(&self.thing).then(|| About {
            topic: Topic {
                id: self.id.clone(),
                service: self.service,
                account: self.place.clone(),
                title: self.title.clone(),
            },
            thing: self.thing.clone(),
        })
    }
}

impl Geni {
    /// The conversations about these items start again. The main one takes the
    /// place of the one in front, and a draft waits for a review.
    pub(super) fn start_over(&mut self, moved: impl Fn(&Topic) -> bool) {
        let front = self.talks.front.as_ref();
        if front.is_some_and(|about| moved(&about.topic)) {
            self.turn_to(None);
        }
        self.talks.start_over(moved);
    }

    /// Opens the panel with the conversation about a letter or an event, and
    /// asks this there. A question about a task or a session goes to the main
    /// conversation and names it. Without words the panel only opens. When
    /// there is a draft in the box, it stays.
    pub(crate) fn ask_about(&mut self, thing: Thing, words: impl Into<String>) {
        self.ask(words.into());
        self.talks.wanted = Some(Some(thing));
    }

    /// The panel opens with the main conversation.
    pub(super) fn ask_main(&mut self) {
        self.talks.wanted = Some(None);
    }

    /// The thing that the panel has to know more about.
    pub(crate) fn about(&self) -> Option<&Thing> {
        match &self.talks.wanted {
            Some(wanted) => wanted.as_ref(),
            None => Some(&self.talks.front.as_ref()?.thing),
        }
    }

    /// What the conversation in front is about, while its page still has it.
    pub(super) fn topic<'a>(&self, around: &'a Around) -> Option<&'a Opened> {
        let front = self.talks.front.as_ref()?;
        let known = around.about.iter().chain(&around.open);
        known
            .into_iter()
            .find(|one| one.about().as_ref() == Some(front))
    }

    /// Follows what another page asked about. Only such a request, or a
    /// press in the panel, opens the conversation of a letter or an event:
    /// choosing one in a list never changes who gets the words. Another page
    /// brings back the main conversation. Returns what a question to the main
    /// conversation is about.
    pub(super) fn turn(&mut self, around: &Around) -> Option<String> {
        let left = around.beside != self.talks.page;
        self.talks.page = around.beside;
        let Some(wanted) = self.talks.wanted.take() else {
            let shown = around.open.as_ref().and_then(Opened::about);
            // An area keeps the question until someone chooses the item.
            if left && self.talks.front != shown && !self.areas.holds() {
                self.turn_to(None);
            }
            return None;
        };
        let known = around.about.as_ref().filter(|_| wanted.is_some());
        self.turn_to(known.and_then(Opened::about));
        if wanted.is_some() && known.is_none() {
            self.asked = None;
            self.prompt_error =
                Some("This is no longer there. Open it again from its page.".into());
        }
        let main = known.filter(|one| !own(&one.thing));
        main.map(|one| one.named.clone())
    }

    /// Brings a conversation to the front. None is the main one.
    pub(super) fn turn_to(&mut self, about: Option<About>) {
        if about == self.talks.front {
            return;
        }
        self.suppress_navigation();
        self.messages.suspend();
        self.draft.conceal();
        self.asks = None;
        self.focus_after_send = None;
        let kept = &mut self.talks.kept;
        let place = kept.iter().position(|(one, _)| *one == about);
        let mut next = place.map(|place| kept.remove(place).1).unwrap_or_default();
        std::mem::swap(&mut self.messages, &mut next.messages);
        std::mem::swap(&mut self.draft, &mut next.draft);
        std::mem::swap(&mut self.prompt_error, &mut next.problem);
        std::mem::swap(&mut self.offered_screen, &mut next.offered);
        let before = std::mem::replace(&mut self.talks.front, about);
        let kept = &mut self.talks.kept;
        if !next.is_empty() {
            kept.push((before, next));
        }
        // The oldest one that has nothing to lose makes room.
        let spare =
            |(about, kept): &(Option<About>, Kept)| about.is_some() && kept.draft.is_empty();
        if kept.len() > KEPT
            && let Some(place) = kept.iter().position(spare)
        {
            kept.remove(place);
        }
        // The computer that keeps the main one keeps this one too.
        if self.talks.front.is_some() {
            self.messages.configure(self.library.available());
        }
        self.skills.edited(&self.draft.text);
    }

    /// Whether the question that Geni answers now was asked here.
    pub(super) fn waits_here(&self) -> bool {
        let pending = self.pending.as_ref();
        pending.is_some_and(|pending| pending.about == self.talks.front)
    }

    /// Shows a draft that nobody sent, wherever it is.
    pub(super) fn turn_to_draft(&mut self) {
        if self.draft.is_empty()
            && let Some((about, _)) = self
                .talks
                .kept
                .iter()
                .find(|(_, kept)| !kept.draft.is_empty())
        {
            self.turn_to(about.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::LetterKey;
    use togle_native_terminal::ui::Symbol;

    fn letter(id: &str) -> Opened {
        let key = LetterKey::from_id(id);
        Opened {
            id: key.id().to_owned(),
            thing: Thing::Letter(key),
            title: format!("Letter {id}"),
            named: format!("the email “{id}”"),
            place: "Work".into(),
            service: None,
            symbol: Symbol::Mail,
            thread: false,
            linked: None,
            drafted: false,
        }
    }

    fn on(page: Beside, open: Option<Opened>) -> Around {
        Around {
            beside: page,
            open,
            ..Around::default()
        }
    }

    #[test]
    fn each_letter_keeps_its_own_draft_and_turns() {
        let mut geni = Geni::default();
        let (a, b) = (letter("a").about(), letter("b").about());
        geni.turn_to(a.clone());
        geni.draft.text = "About a".into();
        geni.messages
            .known("What is this?".into(), assistant::Known::Agenda);
        geni.turn_to(b);
        assert!(geni.draft.is_empty() && geni.messages.is_empty());
        assert!(geni.reload_reason().is_some(), "a draft waits behind it");
        geni.turn_to(a);
        assert_eq!(geni.draft.text, "About a");
        assert_eq!(geni.messages.past().len(), 1);
    }

    /// MCP-05. The agent that takes a source over gets no turns of the one
    /// before it. What someone wrote waits for a review.
    #[test]
    fn another_agent_of_a_source_takes_over_no_conversation() {
        let mut geni = Geni::default();
        let agents = |agent: &str| crate::geni::Agents {
            own: [(21, agent.to_owned()), (22, "Codex".to_owned())].into(),
            ..Default::default()
        };
        geni.follow_agents(agents("Codex"));
        let topics = ["21/a", "22/b", "agent/21/c"].map(|id| letter(id).about());
        for about in &topics {
            geni.turn_to(about.clone());
            geni.draft.text = "Tell Maya".into();
            geni.messages
                .known("What is this?".into(), assistant::Known::Agenda);
        }
        // The same agents again change nothing.
        geni.follow_agents(agents("Codex"));
        assert_eq!(geni.talks.front(), topics[2].as_ref());

        geni.follow_agents(agents("Claude"));
        assert_eq!(geni.talks.front(), None, "the main conversation");
        assert!(geni.draft.is_empty() && geni.messages.is_empty());
        for (at, past) in [(0, 0), (1, 1), (2, 0)] {
            geni.turn_to(topics[at].clone());
            assert_eq!(geni.messages.past().len(), past, "{at}");
            assert_eq!(geni.draft.needs_review(), past == 0, "{at}");
            assert!(!geni.draft.is_empty(), "{at}");
        }
    }

    #[test]
    fn choosing_in_a_list_never_changes_who_gets_the_words() {
        let mut geni = Geni::default();
        let around = on(Beside::Inbox, Some(letter("a")));
        geni.turn(&around);
        assert!(geni.topic(&around).is_none(), "the main conversation");
        // Someone asks about the open letter, then chooses another one.
        geni.turn_to(letter("a").about());
        geni.turn(&on(Beside::Inbox, Some(letter("b"))));
        assert_eq!(geni.talks.front(), letter("a").about().as_ref());
        geni.turn(&on(Beside::Tasks, None));
        assert_eq!(geni.talks.front(), None, "another page");
    }

    #[test]
    fn a_page_that_shows_the_item_of_the_conversation_keeps_it() {
        let mut geni = Geni::default();
        geni.turn(&on(Beside::Other, None));
        geni.turn_to(letter("a").about());
        geni.turn(&on(Beside::Inbox, Some(letter("a"))));
        assert_eq!(geni.talks.front(), letter("a").about().as_ref());
    }

    #[test]
    fn a_page_can_ask_about_something_that_is_not_open_beside() {
        let mut geni = Geni::default();
        let thing = Thing::Letter(LetterKey::from_id("a"));
        geni.ask_about(thing.clone(), "Draft a reply");
        assert!(geni.open && geni.about() == Some(&thing));
        let around = Around {
            about: Some(letter("a")),
            open: Some(letter("b")),
            ..Around::default()
        };
        assert_eq!(geni.turn(&around), None);
        assert_eq!(geni.take_asked().as_deref(), Some("Draft a reply"));
        geni.turn(&around);
        assert_eq!(geni.topic(&around), around.about.as_ref());
    }

    #[test]
    fn an_item_without_a_question_comes_up_too() {
        let mut geni = Geni::default();
        geni.ask_about(Thing::Letter(LetterKey::from_id("a")), "");
        assert!(
            geni.open && geni.asks(),
            "the list of the sessions gives way"
        );
        geni.turn(&Around {
            about: Some(letter("a")),
            ..Around::default()
        });
        assert!(!geni.asks());
        assert_eq!(geni.talks.front(), letter("a").about().as_ref());
        // The agents of an account lie over the list, which stays behind them.
        geni.ask_main();
        assert!(!geni.asks());
    }

    #[test]
    fn a_question_about_a_task_belongs_to_the_main_conversation() {
        let mut geni = Geni::default();
        let task = Thing::Task(crate::tasks::TaskTarget::Local(3));
        geni.turn_to(letter("a").about());
        geni.ask_about(task.clone(), "What is left?");
        let around = Around {
            about: Some(Opened {
                thing: task,
                named: "the task “Fix dates”".into(),
                ..letter("task")
            }),
            open: Some(letter("a")),
            ..Around::default()
        };
        let named = geni.turn(&around);
        assert_eq!(named.as_deref(), Some("the task “Fix dates”"));
        assert!(geni.topic(&around).is_none());
    }

    #[test]
    fn what_is_gone_is_said_and_nothing_goes_out() {
        let mut geni = Geni::default();
        geni.ask_about(Thing::Letter(LetterKey::from_id("a")), "Draft a reply");
        geni.turn(&Around::default());
        assert!(geni.take_asked().is_none() && geni.prompt_error.is_some());
    }
}
