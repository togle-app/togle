//! The Meetings page of the desktop: the agenda, one meeting, its call and the dialogs around them. Every part takes plain
//! data and returns what the person asked for. The window turns that into a request to the computer that owns the meeting.
mod calendars;
mod call;
mod calls;
mod editor;
mod give;
mod list;
mod notes;
mod page;
mod parts;
mod recap;
mod recordings;
mod sources;
mod tasks;
mod transcript;
mod week;

pub use calendars::{AccessAccount, AccessForm, AccessList, DirectCard, DirectForm, show_calendar};
pub use call::{CallEvent, CallState, CallTab, CallView};
pub use calls::{CallList, CallListEvent, call_title, call_when};
pub use editor::{EditorEvent, EditorWorld, MeetingEditor, Original, read_time};
pub use give::{
    ASK_LIMIT, AnswerState, CallAgentsEvent, CallAgentsRow, CallAnswer, CallMember, GiveAgent,
    GiveEvent, GiveForm, GiveTask, GiveWorld,
};
pub use list::{AgendaEvent, AgendaGroup, AgendaList, AgendaRow, AgendaState, agenda_width};
pub use notes::{NotesEvent, NotesView, offer, written_by};
pub use page::{
    CallButton, FollowUpRow, MeetingAnswer, MeetingChoice, MeetingEvent, MeetingFoot, MeetingHead,
    MeetingPage, MeetingStage, MeetingState, MeetingTurn, meeting_column,
};
pub use parts::Tint;
pub use recap::{RecapEditor, RecapEvent};
pub use recordings::{RecordingEvent, RecordingsState, RecordingsView};
pub use sources::{SourceEvent, SourcePicker, SourceWorld};
pub use tasks::{OpenTask, TaskEvent, TaskLink, task_key};
pub use transcript::{TranscriptState, transcript};
