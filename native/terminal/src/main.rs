use anyhow::{Context, Result, bail};
use eframe::egui::{self, Key};
use std::path::{Path, PathBuf};
use terminal_layout::{Command as PaneCommand, Controls as PaneControls, PaneId, Tree};
use terminal_pane::{Live, Pane, PaneView};
use togle_native_host::Client;
use togle_native_terminal::{Recording, Terminal};
use togle_session::{Action, Reply, Session};

struct Workspace {
    ghostty: PathBuf,
    endpoint: PathBuf,
    layout_path: Option<PathBuf>,
    browser: Client,
    master: Session,
    message: Option<String>,
    heading: session_header::Heading,
    open_task: Option<u64>,
    archive_session: Option<bool>,
    codex: Option<chat::ChatPanel>,
    show_chat: bool,
    sign_in: bool,
    terminal_history: bool,
    controls: session_controls::Controls,
}

impl Workspace {
    fn split(&mut self) -> Result<(u64, Pane)> {
        match self.browser.call(Action::OpenShell {
            parent: self.master.id,
        })? {
            Reply::Started(shell) if shell.shell_of(&self.master) => Ok((
                shell.id,
                Pane::shell(&self.ghostty, &self.endpoint, &shell)?,
            )),
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Could not open a project shell"),
        }
    }

    fn master_terminal(&mut self) -> Result<Pane> {
        match self.browser.call(Action::OpenCodexTerminal {
            session: self.master.id,
        })? {
            Reply::Started(session) => self.attach_cli(&session),
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Could not open the agent terminal"),
        }
    }
}

struct Window {
    primary: Pane,
    shells: Vec<Pane>,
    layout: Tree,
    active_pane: PaneId,
    focus_pane: Option<PaneId>,
    maximized: Option<PaneId>,
    workspace: Option<Workspace>,
}

impl Window {
    /// The conversation of the agent in this window.
    fn chat(&mut self) -> Option<&mut chat::ChatPanel> {
        self.workspace.as_mut()?.codex.as_mut()
    }

    fn suspend_input(&mut self) {
        for pane in std::iter::once(&mut self.primary).chain(&mut self.shells) {
            if let Some(live) = &mut pane.live
                && live.input.is_some()
            {
                pane.message = live.release().err().map(|error| error.to_string());
            }
        }
    }

    fn open(
        ghostty: &Path,
        endpoint: &Path,
        sessions: &[Session],
        session: &Session,
        active_pane: PaneId,
    ) -> Result<Self> {
        let codex = session
            .has_chat()
            .then(|| chat::ChatPanel::new(session.terminal_history()));
        let open_shells = sessions
            .iter()
            .filter(|row| row.shell_of(session) && !row.ended);
        let show_chat = !session.opens_terminal() && open_shells.clone().next().is_none();
        let first = if show_chat {
            Pane::new(unsafe { Terminal::load(ghostty, 80, 24)? }, None)?
        } else {
            let mut pane = Pane::attach(ghostty, endpoint, session)?;
            pane.shell_title = session.program.as_ref().map(|agent| agent.name.clone());
            pane
        };
        let shells = open_shells
            .map(|session| Pane::shell(ghostty, endpoint, session))
            .collect::<Result<Vec<_>>>()?;
        let layout_path = terminal_layout::preference_path(endpoint, session.id);
        let shell_ids: Vec<_> = shells
            .iter()
            .filter_map(|pane| pane.live.as_ref().map(|live| live.session))
            .collect();
        let layout = Tree::load(layout_path.as_deref(), &shell_ids);
        Ok(Self {
            primary: first,
            shells,
            layout,
            active_pane,
            focus_pane: None,
            maximized: None,
            workspace: Some(Workspace {
                ghostty: ghostty.to_path_buf(),
                endpoint: endpoint.to_path_buf(),
                layout_path,
                browser: Client::connect(endpoint)?,
                master: session.clone(),
                message: None,
                heading: session_header::Heading::local(
                    session,
                    &Default::default(),
                    &Default::default(),
                ),
                open_task: None,
                archive_session: None,
                codex,
                show_chat,
                sign_in: session.sign_in,
                terminal_history: session.terminal_history(),
                controls: Default::default(),
            }),
        })
    }

    /// Enter the existing CLI when it is available. A second window or a
    /// paired device may already have the keyboard, so acquire only once.
    fn focus_cli(&mut self) {
        let Some(workspace) = self.workspace.as_mut().filter(|workspace| {
            (workspace.terminal_history || workspace.master.program.is_some())
                && !workspace.master.ended
        }) else {
            return;
        };
        let Some(live) = self.primary.live.as_mut().filter(|live| !live.ended) else {
            return;
        };
        workspace.show_chat = false;
        self.maximized = None;
        self.active_pane = PaneId::Primary;
        if live.input.is_none() {
            self.primary.message = live.take_input().err().map(|error| error.to_string());
        }
        if live.input.is_some() {
            self.focus_pane = Some(PaneId::Primary);
        }
    }

    fn show_panes(&mut self, ui: &mut egui::Ui) {
        let viewport = ui.available_rect_before_wrap();
        if viewport.width() <= 0.0 || viewport.height() <= 0.0 {
            return;
        }
        ui.allocate_rect(viewport, egui::Sense::hover());
        let Some(workspace) = &self.workspace else {
            self.primary.show(ui, viewport, None);
            return;
        };
        if self.maximized.is_some()
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            self.focus_pane = self.maximized;
            self.maximized = None;
        }
        let can_split = self.maximized.is_none()
            && !workspace.sign_in
            && !self.primary.ended()
            && self.shells.len() + 1 < terminal_layout::MAX_PANES;
        let can_zoom = !self.shells.is_empty();
        let geometry = if let Some(id) = self.maximized {
            terminal_layout::Geometry {
                panes: vec![(id, viewport)],
                saved_change: false,
            }
        } else {
            self.layout.geometry(ui, viewport, workspace.master.id)
        };
        let press = ui.input(|input| {
            input
                .pointer
                .press_origin()
                .filter(|_| input.pointer.any_pressed())
        });
        if let Some((id, _)) = press.and_then(|point| {
            geometry
                .panes
                .iter()
                .find(|(_, bounds)| bounds.contains(point))
        }) {
            self.active_pane = *id;
        }
        let mut command = None;
        for (id, bounds) in geometry.panes {
            let (index, pane) = match id {
                PaneId::Primary => (0, &mut self.primary),
                PaneId::Shell(session) => {
                    let Some((index, pane)) =
                        self.shells.iter_mut().enumerate().find(|(_, pane)| {
                            pane.live
                                .as_ref()
                                .is_some_and(|live| live.session == session)
                        })
                    else {
                        continue;
                    };
                    (index + 1, pane)
                }
            };
            let active = self.active_pane == id;
            let focus = self.focus_pane == Some(id);
            if focus {
                self.focus_pane = None;
            }
            let zoom = if self.maximized == Some(id) {
                Some(PaneCommand::Restore)
            } else if can_zoom {
                Some(PaneCommand::Maximize)
            } else {
                None
            };
            let controls = active.then_some(PaneControls {
                split: can_split,
                zoom,
                close: matches!(id, PaneId::Shell(_)),
            });
            let (focused, action) = pane.show(
                ui,
                bounds,
                Some(PaneView {
                    master_title: (index == 0 && workspace.codex.is_some()).then(|| {
                        workspace
                            .heading
                            .terminal_title()
                            .unwrap_or("Agent terminal")
                    }),
                    index,
                    active,
                    focus,
                    zoom,
                    controls,
                }),
            );
            if focused && press.is_none() && !active {
                self.active_pane = id;
                ui.ctx().request_repaint();
            }
            if let Some(action) = action {
                command = Some((id, action));
            }
        }
        let mut save = geometry.saved_change;
        if let Some((id, command)) = command {
            save |= self.terminal_command(id, command);
            ui.ctx().request_repaint();
        }
        if save {
            self.save_layout();
        }
    }

    fn terminal_command(&mut self, id: PaneId, command: PaneCommand) -> bool {
        let Some(workspace) = &mut self.workspace else {
            return false;
        };
        match command {
            PaneCommand::Split(axis) => match workspace.split() {
                Ok((shell, mut pane)) => {
                    // This local split was explicitly requested. Existing
                    // shells discovered from other views keep their writer.
                    if let Some(live) = &mut pane.live {
                        pane.message = live.take_input().err().map(|error| error.to_string());
                    }
                    self.layout.split(id, shell, axis);
                    self.shells.push(pane);
                    self.active_pane = PaneId::Shell(shell);
                    self.focus_pane = Some(self.active_pane);
                    workspace.message = None;
                    true
                }
                Err(error) => {
                    workspace.message = Some(error.to_string());
                    false
                }
            },
            PaneCommand::Maximize | PaneCommand::Restore => {
                self.maximized = matches!(command, PaneCommand::Maximize).then_some(id);
                self.active_pane = id;
                self.focus_pane = Some(id);
                false
            }
            PaneCommand::Close => {
                let PaneId::Shell(shell) = id else {
                    return false;
                };
                let Some(live) = self
                    .shells
                    .iter_mut()
                    .filter_map(|pane| pane.live.as_mut())
                    .find(|live| live.session == shell)
                else {
                    return false;
                };
                match live.stop() {
                    Ok(()) => {
                        workspace.message = None;
                        self.forget_shell(shell);
                        self.focus_pane = Some(self.active_pane);
                        true
                    }
                    Err(error) => {
                        workspace.message = Some(error.to_string());
                        false
                    }
                }
            }
        }
    }

    fn forget_shell(&mut self, shell: u64) {
        let id = PaneId::Shell(shell);
        self.shells
            .retain(|pane| pane.live.as_ref().is_none_or(|live| live.session != shell));
        self.layout.remove_shell(shell);
        if self.active_pane == id {
            self.active_pane = PaneId::Primary;
        }
        if self.maximized == Some(id) {
            self.maximized = None;
        }
        if self.focus_pane == Some(id) {
            self.focus_pane = None;
        }
        if self.shells.is_empty()
            && let Some(workspace) = &mut self.workspace
            && workspace.terminal_history
            && (workspace.master.ended || self.primary.ended())
        {
            workspace.show_chat = true;
            workspace.message = None;
        }
    }

    fn save_layout(&mut self) {
        if let Some(workspace) = &mut self.workspace
            && let Some(path) = &workspace.layout_path
            && let Err(error) = self.layout.save(path)
        {
            workspace.message = Some(format!("Could not save the terminal layout: {error}"));
        }
    }
}

impl eframe::App for Window {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(workspace) = &mut self.workspace
            && let Some(chat) = &mut workspace.codex
        {
            chat.refresh(ctx, &workspace.browser, &workspace.master);
        }
        self.primary.refresh(ctx);
        for pane in &mut self.shells {
            pane.refresh(ctx);
        }
        let ended: Vec<_> = self
            .shells
            .iter()
            .filter_map(|pane| {
                pane.live
                    .as_ref()
                    .filter(|live| live.ended)
                    .map(|live| live.session)
            })
            .collect();
        if !ended.is_empty() {
            for shell in ended {
                self.forget_shell(shell);
            }
            self.save_layout();
        }
        let mut resumed = None;
        let mut type_in = false;
        togle_native_terminal::ui::agent_pane(ctx).show(ctx, |ui| {
            if let Some(workspace) = &mut self.workspace {
                #[cfg(windows)]
                if let Some(chat) = workspace.codex.as_mut() {
                    chat.console
                        .update(ctx, &workspace.browser, &workspace.master, true);
                }
                if self.primary.ended() {
                    workspace.heading.stopped();
                }
                workspace.session_header(ui, self.primary.live.as_mut());
                if workspace.codex.is_some() && workspace.master.background_job.is_none() {
                    if workspace.terminal_history
                        && matches!(
                            workspace.controls,
                            session_controls::Controls::ConfirmFinish
                        )
                        && let Some(live) = self.primary.live.as_mut().filter(|live| !live.ended)
                    {
                        ui.horizontal_wrapped(|ui| workspace.finish_confirmation(ui, live));
                    }
                    // Only a stopped agent can leave both a retained screen
                    // and a saved conversation to review.
                    let attached = self.primary.live.is_some() || !self.shells.is_empty();
                    if attached && workspace.show_chat {
                        if ui.button("Back to terminal").clicked() {
                            workspace.show_chat = false;
                            self.focus_pane = Some(self.active_pane);
                        }
                    } else if attached
                        && (workspace.master.ended || self.primary.ended())
                        && ui.button("Review conversation").clicked()
                    {
                        workspace.show_chat = true;
                    }
                }
                workspace.control_notice(ui, self.primary.ended());
                type_in = workspace.agent_terminal(ui, self.primary.live.as_mut());
                #[cfg(windows)]
                if self.primary.live.is_none()
                    && self.shells.is_empty()
                    && let Some(chat) = &mut workspace.codex
                    && chat.console.follows()
                {
                    chat.show_usage(ui);
                    chat.console.show(ui, &workspace.heading.detail);
                    return;
                }
                if workspace.show_chat
                    && let Some(chat) = &mut workspace.codex
                {
                    if let Some(message) = &workspace.message {
                        ui.label(message);
                    }
                    chat.show(ui, &mut workspace.browser, &workspace.master, None);
                    resumed = chat.take_resumed_cli();
                    let attached = self.primary.live.is_some() || !self.shells.is_empty();
                    if chat.take_open_terminal() && attached {
                        workspace.show_chat = false;
                        self.focus_pane = Some(self.active_pane);
                        ctx.request_repaint();
                    }
                    return;
                }
                if let Some(chat) = &mut workspace.codex {
                    chat.show_usage(ui);
                    chat.show_approvals(ui, &mut workspace.browser, &workspace.master);
                }
                if let Some(message) = &workspace.message {
                    ui.label(message);
                }
                if workspace.master.outside.is_some()
                    && self.primary.live.is_none()
                    && self.shells.is_empty()
                    && let Some(chat) = &mut workspace.codex
                {
                    chat.show_without_terminal(ui, &mut workspace.browser, &workspace.master);
                    resumed = chat.take_resumed_cli();
                    return;
                }
            }
            self.show_panes(ui);
        });
        if type_in {
            self.focus_cli();
        }
        // Attach the returned master before the next launcher poll. A second
        // lookup on the following frame could select a different process.
        if let Some(started) = resumed
            && let Some(workspace) = &mut self.workspace
        {
            match workspace.attach_cli(&started) {
                Ok(pane) => {
                    self.primary = pane;
                    workspace.message = None;
                    self.focus_cli();
                }
                Err(error) => workspace.message = Some(error.to_string()),
            }
        }
    }
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1).peekable();
    #[cfg(windows)]
    if args.peek().is_some_and(|arg| arg == "--show-window") {
        args.next();
        let endpoint = args.next().context("Missing local endpoint")?;
        anyhow::ensure!(args.next().is_none());
        anyhow::ensure!(
            launcher::raise_open_window(Path::new(&endpoint)),
            "The open window did not respond."
        );
        return Ok(());
    }
    #[cfg(windows)]
    if args.peek().is_some_and(|arg| arg == "--follow-console") {
        args.next();
        let endpoint = args.next().context("Missing local endpoint")?;
        let id = args.next().context("Missing conversation")?;
        anyhow::ensure!(args.next().is_none());
        return local_console::follow(Path::new(&endpoint), id.to_string_lossy().parse()?);
    }
    if args.peek().is_some_and(|arg| arg == "--licenses") {
        print!("{}", togle_native_terminal::theme::FONT_LICENSES);
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    let mut release_identity = None;
    #[cfg(unix)]
    let bundled = match args.peek() {
        #[cfg(target_os = "macos")]
        None => {
            let (args, update, identity) = macos_bundle::launch_arguments()?;
            release_identity = identity;
            Some((args, update))
        }
        Some(mode) if mode == "dev-workspace" => {
            args.next();
            Some(unix_dev::launch_arguments(&mut args)?)
        }
        _ => None,
    };
    #[cfg(unix)]
    let mut args = args.chain(bundled.iter().flat_map(|(args, _)| args.iter().cloned()));
    #[cfg(unix)]
    let update_record = bundled.as_ref().map(|(_, update)| update.record.clone());
    #[cfg(not(unix))]
    let update_record = None;
    let ghostty = args.next().map(PathBuf::from).context(
        "Usage: togle-native-terminal <Ghostty library> <workspace endpoint | replay recording.json [allow|refuse] | attach endpoint session>",
    )?;
    let mode = args.next().context("Choose workspace, replay or attach")?;
    #[cfg(windows)]
    if mode == "check-reload" {
        // Warm the new image and verify the staged ABI without creating a
        // window, connecting to the host or touching the user's workspace.
        anyhow::ensure!(args.next().is_none(), "Unexpected reload check arguments");
        let _terminal = unsafe { Terminal::load(&ghostty, 80, 24)? };
        return Ok(());
    }
    #[cfg(windows)]
    if mode == "check-desktop" {
        return check_desktop(&ghostty, args);
    }
    let app: Box<dyn eframe::App> = match mode.to_str() {
        Some("workspace") => {
            let endpoint = args.next().map(PathBuf::from).context("Missing endpoint")?;
            // Dev reload opens the new window before it closes this one.
            if std::env::var_os("TOGLE_NATIVE_DEV_RELOAD").is_none()
                && launcher::raise_open_window(&endpoint)
            {
                return Ok(());
            }
            Box::new(launcher::Launcher::connect(
                ghostty,
                endpoint,
                update_record,
            )?)
        }
        Some("replay") => {
            let path = args
                .next()
                .map(PathBuf::from)
                .context("Missing recording")?;
            let recording = Recording::open(&path)?;
            let mut terminal = unsafe { Terminal::load(&ghostty, recording.cols, recording.rows)? };
            let answer = args.next().and_then(|arg| arg.into_string().ok());
            recording.replay(&mut terminal, answer.as_deref())?;
            Box::new(Window {
                primary: Pane::new(terminal, None)?,
                shells: Vec::new(),
                layout: Tree::default(),
                active_pane: PaneId::Primary,
                focus_pane: None,
                maximized: None,
                workspace: None,
            })
        }
        Some("attach") => {
            let endpoint = args.next().map(PathBuf::from).context("Missing endpoint")?;
            let requested: u64 = args
                .next()
                .and_then(|arg| arg.into_string().ok())
                .context("Missing session")?
                .parse()?;
            let mut browser = Client::connect(&endpoint)?;
            let Reply::Sessions(sessions) = browser.call(Action::List)? else {
                bail!("Could not list terminals")
            };
            let (session, pane) = pane_sync::requested_pane(&sessions, requested)?;
            Box::new(Window::open(&ghostty, &endpoint, &sessions, session, pane)?)
        }
        _ => bail!("Choose workspace, replay or attach"),
    };
    let (app_id, app_title) = ("app.togle.native.dev", "Togle Native Dev");
    #[cfg(target_os = "macos")]
    let (app_id, app_title) = release_identity
        .map(|identity| (identity.app_id, identity.app_title))
        .unwrap_or((app_id, app_title));
    let viewport = egui::ViewportBuilder::default().with_app_id(app_id);
    let viewport = if mode == "workspace" {
        #[cfg(windows)]
        let viewport = viewport.with_decorations(false).with_has_shadow(true);
        viewport
            .with_inner_size([960.0, 820.0])
            .with_min_inner_size([400.0, 420.0])
    } else {
        viewport.with_inner_size([830.0, 580.0])
    };
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        app_title,
        options,
        Box::new(move |context| {
            togle_native_terminal::theme::apply_desktop(&context.egui_ctx);
            Ok(app)
        }),
    )
    .map_err(|error| anyhow::anyhow!("{error}"))
}

#[cfg(windows)]
fn check_desktop(ghostty: &Path, mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<()> {
    let endpoint = args.next().map(PathBuf::from).context("Missing endpoint")?;
    let expected = args
        .next()
        .and_then(|revision| revision.into_string().ok())
        .context("Missing host revision")?;
    let state = args.next().context("Choose staged, active or workspace")?;
    anyhow::ensure!(
        (state == "staged" || state == "active" || state == "workspace") && args.next().is_none(),
        "Choose staged, active or workspace"
    );
    let mut host = Client::connect(&endpoint)?;
    let Reply::HostInfo {
        revision,
        protocol,
        staged,
        ..
    } = host.call(Action::HostInfo)?
    else {
        bail!("Could not check the Native Dev host");
    };
    anyhow::ensure!(
        revision == expected && protocol == togle_session::VERSION && staged == (state == "staged"),
        "The Native Dev client and host are incompatible"
    );
    // The signed package supplies this library. Loading it checks the terminal ABI.
    let _terminal = unsafe { Terminal::load(ghostty, 80, 24)? };

    if state == "workspace" {
        launcher::Launcher::connect(ghostty.to_owned(), endpoint, None)?;
    }

    #[derive(Debug)]
    struct RendererReady;
    impl std::fmt::Display for RendererReady {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("Native Dev renderer initialized")
        }
    }
    impl std::error::Error for RendererReady {}

    match eframe::run_native(
        "Togle Native Dev desktop check",
        eframe::NativeOptions {
            renderer: eframe::Renderer::Wgpu,
            viewport: egui::ViewportBuilder::default()
                .with_visible(false)
                .with_inner_size([64.0, 64.0]),
            ..Default::default()
        },
        Box::new(|context| {
            if context.wgpu_render_state.is_none() {
                return Err(std::io::Error::other(
                    "Could not start the Native Dev desktop renderer",
                )
                .into());
            }
            // Eframe shows its window after the first frame. The check ends before painting.
            Err(Box::new(RendererReady))
        }),
    ) {
        Err(eframe::Error::AppCreation(error)) if error.is::<RendererReady>() => Ok(()),
        Err(error) => bail!("{error}"),
        Ok(()) => bail!("The Native Dev desktop renderer did not initialize"),
    }
}

mod agent_group;
mod agent_terminal;
mod chat;
mod clipboard;
#[cfg(target_os = "linux")]
mod desktop_linux;
#[cfg(target_os = "macos")]
mod desktop_macos;
#[cfg(any(windows, target_os = "macos"))]
mod desktop_motion;
mod devices;
mod geni;
mod host_update;
mod jobs;
mod launcher;
#[cfg(windows)]
mod local_console;
#[cfg(test)]
mod look;
#[cfg(target_os = "macos")]
mod macos_bundle;
mod meetings;
mod pane_input;
mod pane_sync;
mod quick_task;
mod screenshot;
mod services;
mod session_controls;
mod session_header;
mod tasks;
mod terminal_layout;
mod terminal_pane;
#[cfg(windows)]
mod tray;
#[cfg(unix)]
mod unix_dev;
mod voice;
