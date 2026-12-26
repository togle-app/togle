//! What the page of a task and the conversation on it tell each other. The
//! same words serve agents here and on paired computers.
use togle_native_terminal::pages::tasks::TasksAction;

pub(crate) const REPLY_HINT: &str = "Reply to task…";

/// What a conversation has to know about its task.
pub(crate) struct About<'a> {
    pub notes: &'a str,
    /// What the agent did before everything else, such as the project that it
    /// opened.
    pub first: Option<String>,
    pub done: bool,
    /// The page is as narrow as a phone.
    pub small: bool,
    /// Someone came to the task and types next.
    pub focus: bool,
}

/// What someone did on the page of a task.
#[derive(Default)]
pub(crate) struct Answered {
    /// Everything that is not about the conversation.
    pub actions: Vec<TasksAction>,
    /// A reply or an answer is on its way to the agent.
    pub sent: bool,
    /// Someone asked for the agent's own screen.
    pub terminal: bool,
    /// The keys went into the reply box, as [`About::focus`] asked.
    pub focused: bool,
}

/// The words under the name of a task. The first message is left out of the
/// conversation only when it stands there. Task notes can describe something
/// else entirely.
pub(crate) fn heading_brief<'a>(
    notes: &'a str,
    opening: Option<&'a str>,
) -> (Option<&'a str>, bool) {
    let notes = notes.trim();
    let brief = (!notes.is_empty()).then_some(notes).or(opening);
    let shown = opening.is_some_and(|text| Some(text.trim()) == brief.map(str::trim));
    (brief, shown)
}

#[test]
fn task_notes_never_hide_a_different_first_message() {
    let first = Some("Show the draft");
    assert_eq!(
        heading_brief("  Due Monday  ", first),
        (Some("Due Monday"), false)
    );
    assert_eq!(heading_brief("Show the draft", first), (first, true));
    assert_eq!(heading_brief("  ", first), (first, true));
    assert_eq!(heading_brief("", None), (None, false));
    assert_eq!(heading_brief("Notes", None), (Some("Notes"), false));
}
