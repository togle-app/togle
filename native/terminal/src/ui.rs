pub(crate) mod activity;
pub use activity::moment;
mod asked;
mod banner;
pub(crate) mod day;
mod dialog;
mod menu;
pub mod motion;
#[cfg(feature = "terminal-accessibility")]
pub(crate) mod reader;
pub mod roster;
pub mod schedule;
mod shadow;
#[cfg(feature = "window")]
pub mod show;
pub(crate) mod sight;
pub use banner::{BannerButton, banner, foot_note, foot_problem, next_key, offers, remark};
pub use dialog::{Answer, Answers, Dialog, dialog, titled_sheet};
pub use menu::{MenuItem, menu, menu_divider, menu_heading, show_menu};
pub(crate) use menu::{list as wide_menu, suggestions as suggestion_menu};
pub use system_back::{arrow_back, press_back, take_back};
#[cfg(all(test, feature = "terminal-accessibility"))]
mod stage;
pub(crate) mod steps;
mod symbol;
pub use symbol::Symbol;
mod system_back;
pub mod thread;
mod ticks;
#[cfg(feature = "window")]
mod toast;
pub use ticks::Ticks;
#[cfg(feature = "window")]
pub use toast::toast;
#[cfg(feature = "window")]
mod pane_note;
#[cfg(feature = "window")]
pub use pane_note::{NoteAction, PaneNote};
mod vacant;
pub use vacant::Vacant;
mod icon;
#[cfg(feature = "window")]
pub mod keys;
mod lines;
pub mod typing;
#[cfg(feature = "window")]
pub mod voice_bar;
pub use icon::Icon;
pub use lines::paragraph;
mod geni_mark;
pub use geni_mark::GeniMark;
mod conversation;
mod dock;
pub(crate) mod edges;
mod glyph;
pub(crate) mod markdown;
mod plain;
pub use plain::plain;
mod message;
mod queue;
mod replies;
pub use conversation::{ComposerResponse, MessageAction, ReplyBox, TalkKey, Turn};
pub use dock::ReplyDock;
pub use edges::{Edges, set_edges};
pub use queue::{MessageQueue, QueueAction, Waiting};
mod queued;
pub use queued::{QueuedReply, QueuedState, queued_replies};
mod attached;
mod file_tag;
pub use attached::{AttachedPicture, PictureAction};
pub use file_tag::{FileAction, FileTag, file_tags, file_tags_width};
#[cfg(feature = "window")]
mod talk;
#[cfg(feature = "window")]
pub mod task_box;
pub(crate) use conversation::keys as reply_keys;
pub use replies::{Earlier, quote_bar, reply_quote};
#[cfg(feature = "window")]
pub use replies::{ReplyAction, Uncertain, YouCard, unconfirmed_note};
pub(crate) use replies::{parts as message_parts, to_end};
#[cfg(feature = "window")]
pub use talk::{PANE_MARGIN, Said, Talk, agent_pane, chat_band, chat_foot};
pub mod agenda;
mod agent_mark;
mod agent_row;
pub mod answer;
pub use agent_mark::AgentMark;
pub mod assistant;
pub mod group;
pub mod page;
#[cfg(test)]
pub(crate) mod probe;
pub use agent_row::{
    account_badge, age, agent_caption, is_agent_report, provider_for, title_without_provider,
};
mod session;
mod yolo;
pub use yolo::{
    CLI_PERMISSIONS, PHONE_PERMISSIONS, STOPPED_PERMISSIONS, YoloControl, YoloMode, no_yolo_here,
};
mod session_names;
pub use session_names::SessionNames;
mod usage;
pub use session::{BarTone, SessionFilter, SessionStatus, bar_button, bar_button_width};
mod reply_notice;
pub use reply_notice::{
    Asks, Background, ChatHost, Reopen, ReplyNotice, TerminalQuestion, continue_session,
    host_symbol, terminal_need,
};
#[cfg(feature = "window")]
pub mod request;
pub use usage::{UsageReading, usage_line};
/// Numbers, limits and times of a usage report in words.
pub mod usage_words {
    pub use super::usage::{countdown, current, exact, money, window_label};
}
mod project_task;
mod task_feed;
mod task_page;
mod task_status;
use egui::{Context, TextEdit};
pub use project_task::ProjectTaskEditor;
pub use task_feed::{TaskActivity, TaskHistory, task_age, task_project, updated_age};
#[cfg(feature = "window")]
pub use task_page::entry_text;
pub use task_page::{TaskPage, task_column};
pub use task_status::TaskStatus;

/// The space at both sides of a phone page.
pub fn phone_gutter(ctx: &Context) -> f32 {
    let width = ctx.content_rect().width();
    if width <= 390. {
        12.
    } else {
        (width / 25.).clamp(16., 38.).round()
    }
}

/// Density and placement for pointer or touch layouts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density {
    Desktop,
    Touch,
}

/// Only a text editor blocks a Dev reload. Keyboard navigation also focuses
/// buttons and list rows, which can safely be recreated.
pub fn editing_text(ctx: &Context) -> bool {
    ctx.memory(|memory| memory.focused())
        .is_some_and(|id| TextEdit::load_state(ctx, id).is_some())
}
