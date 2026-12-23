//! Local Android Dev checkpoints contain navigation only. The watcher receives
//! a readiness bit, never the selected device, session or editor contents.
use super::{
    Phone, Project, ProjectPage, Record, ResumeView, Vault, device_channel, now, task_list,
};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Mutex};

#[derive(Serialize, Deserialize)]
enum Page {
    Tasks(task_list::Tab),
    Agents,
    Inbox,
    Meetings,
    Chat(String),
    Terminal {
        task: String,
        pane: Option<String>,
        return_to_chat: bool,
    },
    Geni,
}

#[derive(Serialize, Deserialize)]
struct View {
    host: String,
    page: Page,
    #[serde(default)]
    agent_view: (togle_native_terminal::ui::SessionFilter, bool),
    #[serde(default)]
    usage: togle_native_terminal::ui::UsagePanel,
    #[serde(default)]
    task_review: Option<task_list::Review>,
    #[serde(default)]
    panes: std::collections::BTreeMap<String, String>,
    scope: [String; 3],
    at: u64,
}

struct Ready {
    root: PathBuf,
    view: Option<View>,
}

// Fixed Dev-only tokens. No editor content, task title, account or device
// identity crosses the diagnostic boundary.
static READY: Mutex<Result<Ready, &'static str>> = Mutex::new(Err("starting"));

fn reload_status(prepare: bool) -> &'static str {
    let Ok(mut state) = READY.lock() else {
        return "starting";
    };
    let ready = match state.as_mut() {
        Err(problem) => return problem,
        Ok(ready) => ready,
    };
    // IME events may arrive between frames or after the first Dev probe.
    if crate::android_ime::busy() {
        return "keyboard";
    }
    if prepare && let Some(view) = &mut ready.view {
        let Ok(at) = now() else {
            return "checkpoint";
        };
        view.at = at;
        let Ok(json) = serde_json::to_string(view) else {
            return "checkpoint";
        };
        if Vault::new(ready.root.clone())
            .save(Record::ReloadView, &json)
            .is_err()
        {
            return "checkpoint";
        }
    }
    "ready"
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_togle_devhost_TogleActivity_reloadStatus(
    env: jni::JNIEnv<'_>,
    _: jni::objects::JClass<'_>,
    prepare: jni::sys::jboolean,
) -> jni::sys::jstring {
    env.new_string(reload_status(prepare != 0))
        .map_or(std::ptr::null_mut(), |token| token.into_raw())
}

impl Phone {
    fn dev_view(&self, ctx: &egui::Context) -> Option<View> {
        let host = self.active.clone()?;
        let scope = self.drafts_scope.clone()?;
        let page = if self.geni.open {
            Page::Geni
        } else if let Some(ResumeView::Terminal {
            task,
            pane,
            return_to_chat,
        }) = self.terminal_view()
        {
            Page::Terminal {
                task,
                pane,
                return_to_chat,
            }
        } else if let Some((_, task)) = self.contact.of()
            && !matches!(self.project, Some(Project::Tasks))
        {
            Page::Chat(task.to_owned())
        } else {
            match self.project.as_ref().map(Project::page) {
                None => Page::Agents,
                Some(ProjectPage::Tasks) => {
                    Page::Tasks(task_list::current_tab(ctx, self.personal_tasks.as_ref()))
                }
                Some(ProjectPage::Inbox) => Page::Inbox,
                Some(ProjectPage::Meetings) => Page::Meetings,
            }
        };
        Some(View {
            panes: self.agents.pane_choices(&host),
            task_review: if matches!(page, Page::Tasks(_)) {
                task_list::current_review(ctx, self.personal_tasks.as_ref())
            } else {
                None
            },
            host,
            scope,
            page,
            agent_view: self.agents.dev_view(),
            usage: self.agents.roster.usage,
            at: 0,
        })
    }

    fn dev_blocker(&self, ctx: &egui::Context) -> Option<&'static str> {
        if self.geni.goal_input() {
            Some("goal")
        } else if self.geni.has_input() {
            Some("geni")
        } else if self.inbox.has_input() {
            Some("inbox")
        } else if self.meetings.has_input() {
            Some("meetings")
        } else if self.onboarding.has_input() || self.signing_out || self.replacing_group {
            Some("account")
        } else if self.task_feeds.saving()
            || task_list::has_input(ctx, self.personal_tasks.as_ref())
        {
            Some("tasks")
        } else if self.new_session || self.agents.busy() {
            Some("agents")
        } else if self.picker.is_some() || self.scanner.is_some() || self.picture_upload.is_some() {
            Some("attachment")
        } else if self.invite.is_some() {
            // The watcher knows no word of its own for an open invitation.
            Some("account")
        } else if self
            .terminal
            .as_ref()
            .is_some_and(|terminal| !terminal.can_reload())
            || (self.terminal_visible && self.terminal_view().is_none())
        {
            Some("terminal")
        } else if self.drafts_changed.is_some()
            || self.open_after_chat.is_some()
            || self.outbox.is_busy()
        {
            Some("chat")
        } else if self.pending.is_some() && !self.refresh_in_background {
            Some("request")
        } else if crate::android_ime::busy()
            || (!self.terminal_visible && togle_native_terminal::ui::editing_text(ctx))
        {
            Some("keyboard")
        } else if ctx.input(|input| input.pointer.any_down()) {
            Some("touch")
        } else {
            None
        }
    }

    pub(super) fn report_reload_state(&self, ctx: &egui::Context) {
        if device_channel() != "dev" {
            return;
        }
        let next = match self.dev_blocker(ctx) {
            Some(reason) => Err(reason),
            None => Ok(Ready {
                root: self.store.clone(),
                view: self.dev_view(ctx),
            }),
        };
        if let Ok(mut state) = READY.lock() {
            *state = next;
        }
    }

    pub(super) fn restore_dev_view(&mut self, ctx: &egui::Context) {
        if device_channel() != "dev" {
            return;
        }
        let Some(raw) = Vault::new(self.store.clone()).take_reload_view() else {
            return;
        };
        let Ok(view) = serde_json::from_str::<View>(&raw) else {
            return;
        };
        if !now().is_ok_and(|at| at.abs_diff(view.at) < 90_000)
            || self.drafts_scope.as_ref() != Some(&view.scope)
            || !self.devices.iter().any(|(device, _)| device == &view.host)
        {
            return;
        }
        self.agents.restore_panes(&view.host, view.panes);
        self.active = Some(view.host);
        self.agents.restore_view(view.agent_view);
        self.agents.roster.usage = view.usage;
        self.resume_view = Some(match view.page {
            Page::Tasks(tab) => {
                task_list::restore_tab(
                    ctx,
                    self.personal_tasks.as_ref(),
                    tab,
                    view.task_review,
                    &self.devices,
                );
                ResumeView::Home
            }
            Page::Agents => ResumeView::Agents,
            Page::Inbox => ResumeView::Project(ProjectPage::Inbox),
            Page::Meetings => ResumeView::Project(ProjectPage::Meetings),
            Page::Chat(task) => ResumeView::Chat(task),
            Page::Terminal {
                task,
                pane,
                return_to_chat,
            } => ResumeView::Terminal {
                task,
                pane,
                return_to_chat,
            },
            Page::Geni if self.geni.available() => {
                self.geni.open();
                ResumeView::Home
            }
            Page::Geni => ResumeView::Home,
        });
    }
}
