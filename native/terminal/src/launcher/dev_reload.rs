//! Dev-only view handoff. The host owns the work. A replacement window receives
//! navigation and geometry only, never an editor, credentials or conversation text.

use super::{Launcher, Page, SessionFilter};
mod edits;
mod panes;
use eframe::egui::{self, ViewportCommand};
use panes::LocalView;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(serde::Serialize, serde::Deserialize)]
struct View {
    page: Page,
    #[serde(default)]
    filter: SessionFilter,
    #[serde(default)]
    usage: (bool, togle_native_terminal::ui::UsagePanel),
    task: crate::tasks::TaskView,
    session: Option<(u64, u32)>,
    #[serde(default)]
    pane: Option<LocalView>,
    #[serde(default)]
    paired: Option<crate::devices::PairedView>,
    #[serde(default)]
    project: Option<PathBuf>,
    #[serde(default)]
    cli_input: bool,
    local: bool,
    geni: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    subscription_tab: Option<bool>,
    geometry: Geometry,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Geometry {
    size: Option<[f32; 2]>,
    position: Option<[f32; 2]>,
    maximized: bool,
}

impl Geometry {
    fn capture(ctx: &egui::Context) -> Self {
        ctx.input(|input| {
            let viewport = input.viewport();
            Self {
                size: viewport.inner_rect.map(|rect| rect.size().into()),
                position: viewport.outer_rect.map(|rect| rect.min.into()),
                maximized: viewport.maximized.unwrap_or_default(),
            }
        })
    }

    pub(super) fn apply(self, ctx: &egui::Context) {
        if let Some([x, y]) = self.position
            && x.is_finite()
            && y.is_finite()
        {
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(x, y)));
        }
        if self.maximized {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        } else if let Some([width, height]) = self.size
            && (400.0..=16384.0).contains(&width)
            && (420.0..=16384.0).contains(&height)
        {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(width, height)));
        }
    }
}

pub(super) fn request() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("TOGLE_NATIVE_DEV_RELOAD")?);
    if !path.is_absolute() || path.file_name()? != "reload" {
        return None;
    }
    std::fs::File::create_new(path.with_extension("owner")).ok()?;
    Some(path)
}

// A stopped agent still owns its saved conversation and any live shells.
// Restoring the item only attaches to the listed process or opens history.
fn same_item(row: &togle_session::Session, id: u64, pid: u32) -> bool {
    row.parent.is_none() && row.id == id && row.pid == pid && (!row.ended || row.agent_item())
}

fn read_view(request: &Path) -> Option<View> {
    let path = request.with_extension("view");
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > 4096 {
        return None;
    }
    let data = std::fs::read(&path).ok()?;
    let _ = std::fs::remove_file(path);
    serde_json::from_slice(&data).ok()
}

// Keep an existing directory as navigation. A partial path is still an edit.
// Do not probe a UNC path supplied by a handoff file on startup.
fn selected_project(path: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(std::path::Component::Prefix(prefix))
        if matches!(prefix.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)))
    {
        return None;
    }
    (path.is_absolute() && path.as_os_str().len() <= 1024 && path.is_dir()).then(|| path.to_owned())
}

fn editing_event(event: &egui::Event) -> bool {
    use egui::Event;
    matches!(
        event,
        Event::Key { .. }
            | Event::Text(_)
            | Event::Paste(_)
            | Event::Cut
            | Event::Copy
            | Event::Ime(_)
            | Event::PointerButton { .. }
            | Event::Touch { .. }
    )
}

impl Launcher {
    pub(super) fn restore_view(&mut self) {
        let Some(view) = self.reload_request.as_deref().and_then(read_view) else {
            return;
        };
        self.geometry = Some(view.geometry);
        self.page = view.page;
        self.filter = view.filter;
        (self.usage.active, self.usage.panel) = view.usage;
        if let Some(project) = view.project.as_deref().and_then(selected_project) {
            self.folder = project.display().to_string();
        }
        self.local = view.local;
        self.tasks.restore_view(view.task);
        self.geni.restore(view.geni);
        self.geni.restore_subscription_tab(view.subscription_tab);
        if let Some(paired) = view.paired {
            self.paired.restore_view(paired);
            return;
        }
        if let Some((id, pid)) = view.session
            && self.refresh().is_ok()
            && self.sessions.iter().any(|row| same_item(row, id, pid))
        {
            self.generation = self.client.generation();
            self.error = self.open(id).err().map(|error| error.to_string());
            if self.error.is_none()
                && let Some((_, window)) = &mut self.active
            {
                if let Some(pane) = view.pane {
                    pane.restore(window, &self.sessions, self.page == Page::Agents);
                } else if view.cli_input {
                    window.focus_cli();
                }
            }
        }
    }

    pub(super) fn reload_when_clean(&mut self, ctx: &egui::Context) -> bool {
        let Some(request) = &self.reload_request else {
            return false;
        };
        ctx.request_repaint_after(Duration::from_millis(350));
        // This check runs before the current frame processes input. Never swallow the final key, paste, click or IME commit to reload.
        let now = std::time::Instant::now();
        if ctx.input(|input| input.pointer.any_down() || input.events.iter().any(editing_event)) {
            self.reload_after = Some(now + Duration::from_millis(900));
        }
        if !request.is_file() {
            return false;
        }
        // These operations normally refresh while their own page is open.
        // A completed operation must release the window even after navigation.
        self.devices.refresh_pending(&mut self.client);
        self.preparation.poll_geni(&mut self.client);
        // Keep the notice in the layout during typing and pointer events.
        // Only closing the window needs to wait for the input grace period.
        if let Some(blocker) = self.reload_blocker(ctx) {
            blocker.show(self, ctx);
            return false;
        }
        if self.reload_after.is_some_and(|at| at > now) {
            return false;
        }
        if !ctx.input(|input| input.viewport().close_requested()) {
            let view = View {
                page: self.page,
                filter: self.filter,
                usage: (self.usage.active, self.usage.panel),
                task: self.tasks.view(),
                project: selected_project(Path::new(&self.folder)),
                paired: self.paired.dev_view(),
                pane: self
                    .active
                    .as_ref()
                    .and_then(|(_, window)| LocalView::capture(window, &self.sessions)),
                cli_input: self.page == Page::Agents
                    && !self.paired.in_use()
                    && self.active.as_ref().is_some_and(|(_, window)| {
                        window.workspace.as_ref().is_some_and(|workspace| {
                            workspace.terminal_history && !workspace.show_chat
                        }) && window
                            .primary
                            .live
                            .as_ref()
                            .is_some_and(|live| live.input.is_some() && !live.ended)
                    }),
                session: self
                    .active
                    .as_ref()
                    .filter(|_| !self.paired.in_use())
                    .and_then(|(id, _)| {
                        self.sessions
                            .iter()
                            .find(|row| row.id == *id)
                            .map(|row| (*id, row.pid))
                    }),
                local: self.local,
                geni: self.geni.open,
                subscription_tab: self.geni.subscription_tab(),
                geometry: Geometry::capture(ctx),
            };
            if let Ok(file) = std::fs::File::create_new(request.with_extension("view")) {
                let _ = serde_json::to_writer(file, &view);
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reload_can_reattach_a_live_shell_under_its_stopped_master_only() {
        let mut master: togle_session::Session = serde_json::from_value(serde_json::json!({
            "id": 32, "pid": 96, "folder": "workspace", "ended": true,
            "cli": {"provider": "claude", "id": "work", "name":"Work"}
        }))
        .unwrap();
        assert!(same_item(&master, 32, 96));
        assert!(!same_item(&master, 32, 97));
        assert!(!same_item(&master, 31, 96));
        master.cli = None;
        assert!(!same_item(&master, 32, 96));
        master.ended = false;
        master.parent = Some(10);
        assert!(!same_item(&master, 32, 96));
    }

    #[test]
    fn reload_transfers_only_navigation_once_and_tolerates_old_views() {
        let dir = tempfile::tempdir().unwrap();
        let request = dir.path().join("reload");
        let path = request.with_extension("view");
        let mut tasks = crate::tasks::TaskPanel::default();
        tasks.open_scheduled();
        let view = View {
            page: Page::Agents,
            filter: SessionFilter::Recent,
            usage: (true, Default::default()),
            task: tasks.view(),
            session: Some((4, 99)),
            paired: None,
            pane: None,
            project: selected_project(dir.path()),
            cli_input: true,
            local: true,
            geni: false,
            subscription_tab: Some(false),
            geometry: Geometry::default(),
        };
        let saved = serde_json::to_string(&view).unwrap();
        assert!(saved.contains("Scheduled"));
        std::fs::write(&path, saved).unwrap();
        let restored = read_view(&request).unwrap();
        assert_eq!(restored.page, Page::Agents);
        assert_eq!(restored.filter, SessionFilter::Recent);
        assert!(restored.usage.0);
        assert_eq!(restored.session, Some((4, 99)));
        assert_eq!(restored.project.as_deref(), Some(dir.path()));
        assert!(restored.cli_input);
        assert_eq!(restored.subscription_tab, Some(false));
        assert!(selected_project(&dir.path().join("partially typed")).is_none());
        assert!(selected_project(Path::new(".")).is_none());
        let mut old: serde_json::Value = serde_json::to_value(restored).unwrap();
        old.as_object_mut().unwrap().remove("paired");
        old.as_object_mut().unwrap().remove("pane");
        old.as_object_mut().unwrap().remove("project");
        old.as_object_mut().unwrap().remove("cli_input");
        old.as_object_mut().unwrap().remove("usage");
        old.as_object_mut().unwrap().remove("subscription_tab");
        let old: View = serde_json::from_value(old).unwrap();
        assert!(old.project.is_none() && !old.cli_input);
        assert!(!old.usage.0 && !old.usage.1.open);
        assert!(old.subscription_tab.is_none());
        assert!(read_view(&request).is_none());
        std::fs::write(&path, b"outdated").unwrap();
        assert!(read_view(&request).is_none());
    }
}
