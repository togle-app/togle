use crate::theme::palette;
mod activity;
mod banner;
mod controls;
#[cfg(feature = "window")]
mod day;
mod dialog;
mod menu;
pub mod motion;
pub mod phone_page;
pub mod roster;
pub mod schedule;
mod shadow;
mod sheet;
#[cfg(feature = "window")]
pub mod show;
pub use banner::{BannerButton, banner};
pub use dialog::{Answer, Answers, Dialog, dialog, touch_sheet};
pub use menu::{MenuItem, menu, menu_divider, menu_heading, show_menu};
pub use sheet::{SheetAction, filter_chip, sheet_choice};
pub use system_back::{arrow_back, press_back, take_back};
#[cfg(all(test, feature = "terminal-accessibility"))]
mod stage;
#[cfg(feature = "window")]
mod start;
mod steps;
mod system_back;
#[cfg(feature = "window")]
pub use start::{Listed, StartPane};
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
#[cfg(feature = "window")]
pub mod voice_settings;
pub use icon::Icon;
pub use lines::paragraph;
mod geni_mark;
pub use geni_mark::GeniMark;
mod conversation;
mod dock;
mod edges;
mod glyph;
mod markdown;
mod message;
mod queue;
mod replies;
pub use conversation::{ComposerResponse, MessageAction, MessageComposer, ReplyBox, TalkKey, Turn};
pub use dock::ReplyDock;
pub use edges::{Edges, set_edges};
pub use queue::{MessageQueue, QueueAction, Waiting};
mod queued;
pub use queued::{QueuedReply, QueuedState, queued_replies};
mod attached;
mod file_tag;
pub use attached::{AttachedPicture, PictureAction};
pub use file_tag::{FileAction, FileTag};
#[cfg(feature = "window")]
mod talk;
#[cfg(feature = "window")]
pub mod task_box;
pub(crate) use replies::to_end;
pub use replies::{Earlier, draw_chat_header, quote_bar, reply_quote};
#[cfg(feature = "window")]
pub use replies::{ReplyAction, Uncertain, YouCard, unconfirmed_note};
#[cfg(feature = "window")]
pub use talk::{PANE_MARGIN, Said, Talk, agent_pane, chat_band, chat_foot, foot_line};
pub mod agenda;
#[cfg(feature = "window")]
mod agent_line;
mod agent_mark;
mod agent_row;
pub mod answer;
#[cfg(feature = "window")]
pub use agent_line::{AgentChoice, AgentLine, LineAction};
pub use agent_mark::AgentMark;
pub mod assistant;
pub mod group;
pub mod page;
#[cfg(test)]
pub(crate) mod probe;
pub use agent_row::{
    SessionRow, account_badge, age, agent_button, agent_caption, choice_button, is_agent_report,
    provider_button, provider_for, single_line, title_without_provider,
};
mod session;
mod yolo;
pub use yolo::{CLI_PERMISSIONS, PHONE_PERMISSIONS, STOPPED_PERMISSIONS, YoloControl, YoloMode};
#[cfg(feature = "window")]
pub mod meetings;
mod session_names;
pub use session_names::SessionNames;
mod terminal_tab;
pub use terminal_tab::terminal_tab;
mod usage;
pub use session::{BarTone, SessionFilter, SessionStatus, bar_button, bar_button_width};
mod review;
pub use review::{ReviewAction, completion_icon, profile_mark, review_actions};
mod reply_notice;
pub use reply_notice::{
    Asks, Background, ChatHost, Reopen, ReplyNotice, TerminalQuestion, continue_session,
    terminal_need,
};
#[cfg(feature = "window")]
pub mod request;
pub use usage::{UsagePanel, UsageReading, UsageSource, usage_line};
mod inbox;
pub use inbox::rows as inbox_rows;
pub use inbox::{
    InboxAction, InboxEditor, InboxHeader, InboxHeaderAction, InboxOptions, InboxOverview,
    InboxTopic, inbox_page, inbox_summary,
};
mod project_task;
mod task_devices;
mod task_feed;
#[cfg(feature = "window")]
pub mod task_list;
mod task_page;
mod task_row;
mod task_status;
pub use controls::{ToolbarIcon, settings_icon, task_composer, task_group_heading};
use egui::{
    Align, Context, Key, Margin, Modifiers, Response, Sense, Stroke, StrokeKind, TextEdit, Ui,
    WidgetInfo, WidgetType, vec2,
};
pub use project_task::ProjectTaskEditor;
pub use task_devices::{OwnedTask, TaskDevices, TaskOwner, sort_tasks};
pub use task_feed::{TaskActivity, TaskFolds, TaskHistory, task_age, task_project};
pub use task_page::{
    BarLead, PageBar, TaskIntro, TaskPage, TaskPager, TaskToolbar, ToolbarEvent, task_column,
    task_details,
};
#[cfg(feature = "window")]
pub use task_page::{EntryIntro, entry_text};
pub use task_row::{TaskControls, TaskRow, TaskRowAction};
pub use task_status::TaskStatus;

/// Compact navigation badges keep a constant footprint at two digits.
pub fn compact_count(value: usize) -> String {
    if value > 9 {
        "9+".into()
    } else {
        value.to_string()
    }
}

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

pub fn tabs<T: Copy + Eq>(
    ui: &mut Ui,
    density: Density,
    tabs: &[(T, &str)],
    selected: T,
) -> Option<T> {
    tab_row(ui, tabs, selected, |ui, index, active| {
        let label = tabs[index].1;
        match density {
            Density::Desktop => ui.selectable_label(active, label),
            Density::Touch => touch_tab(ui, label, active),
        }
    })
}

/// The tabs that `draw` puts beside each other. The arrows, Home and End go
/// through them.
fn tab_row<T: Copy + Eq>(
    ui: &mut Ui,
    tabs: &[(T, &str)],
    selected: T,
    mut draw: impl FnMut(&mut Ui, usize, bool) -> Response,
) -> Option<T> {
    let mut selection = None;
    let buttons: Vec<_> = tabs
        .iter()
        .enumerate()
        .map(|(index, &(tab, _))| {
            let active = selected == tab;
            let button = draw(ui, index, active);
            if button.clicked() && !active {
                selection = Some(tab);
            }
            button
        })
        .collect();
    if let Some(focused) = buttons.iter().position(Response::has_focus) {
        let count = buttons.len();
        let next = ui.input_mut(|input| {
            [
                (Key::ArrowLeft, (focused + count - 1) % count),
                (Key::ArrowRight, (focused + 1) % count),
                (Key::Home, 0),
                (Key::End, count - 1),
            ]
            .into_iter()
            .find_map(|(key, target)| input.consume_key(Modifiers::NONE, key).then_some(target))
        });
        if let Some(next) = next {
            buttons[next].request_focus();
            selection = Some(tabs[next].0);
        }
    }
    if selection.is_some() {
        ui.ctx().request_repaint();
    }
    selection
}

fn touch_tab(ui: &mut Ui, label: &str, selected: bool) -> Response {
    let colors = palette(ui.visuals());
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        egui::FontId::proportional(14.0),
        colors.ink,
    );
    let (rect, response) =
        ui.allocate_exact_size(vec2(galley.size().x + 22.0, 42.0), Sense::click());
    let background = rect.shrink2(vec2(0.0, 4.0));
    if selected || response.hovered() {
        ui.painter().rect_filled(background, 8, colors.raised);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            background,
            8,
            Stroke::new(1.0_f32, colors.accent),
            StrokeKind::Inside,
        );
    }
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, colors.ink);
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            label,
        )
    });
    response
}

pub fn search_field(ui: &mut Ui, density: Density, editor: TextEdit<'_>, label: &str) -> Response {
    let size = if density == Density::Touch { 18. } else { 15. };
    let mut margin = ui.spacing().button_padding;
    margin.x = margin.x.max(6.);
    let mut inset = Margin::from(margin);
    inset.left = size as i8 + 16;
    let response = text_field(ui, density, editor.margin(inset), label);
    let icon = egui::Rect::from_center_size(
        response.rect.left_center() + vec2(8. + size * 0.5, 0.),
        vec2(size, size),
    );
    Icon::Search.paint(ui, icon, palette(ui.visuals()).muted);
    response
}

fn text_field(ui: &mut Ui, density: Density, editor: TextEdit<'_>, label: &str) -> Response {
    let height = match density {
        Density::Desktop => 30.0,
        Density::Touch => 42.0,
    };
    let response = ui.add_sized(
        [ui.available_width(), height],
        editor.vertical_align(Align::Center).hint_text(label),
    );
    #[cfg(feature = "terminal-accessibility")]
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label(label));
    response
}
