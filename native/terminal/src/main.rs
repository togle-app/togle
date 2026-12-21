use anyhow::{Context, Result, bail};
use eframe::egui::{self, Key};
use std::path::{Path, PathBuf};
use std::time::Duration;
use togle_native_host::Client;
use togle_native_terminal::{
    Frame, Recording, Terminal,
    canvas::{Selection, draw_selectable_terminal},
};
use togle_session::{Action, Reply, Session};

struct Live {
    client: Client,
    session: u64,
    output: u64,
    revision: Option<u64>,
    host_screen: bool,
    history_rows: u32,
    grid: Option<(u16, u16)>,
    input: Option<u64>,
    ended: bool,
}

impl Live {
    fn refresh(&mut self, terminal: &mut Terminal, frame: &mut Frame) -> Result<()> {
        if self.ended && (!self.host_screen || self.revision.is_some()) {
            return Ok(());
        }
        if self.host_screen {
            match self.client.call(Action::Screen {
                session: self.session,
                revision: self.revision,
                history_rows: self.history_rows,
            })? {
                Reply::Screen(screen) => {
                    self.revision = Some(screen.revision);
                    self.history_rows = screen.history_rows;
                    if let Some(next) = screen.frame {
                        *frame = next;
                    }
                    self.ended = screen.exit_code.is_some();
                    if self.ended {
                        self.input = None;
                    }
                    return Ok(());
                }
                Reply::ScreenUnavailable => self.host_screen = false,
                Reply::Error(error) if error == "Ghostty renderer is busy" => return Ok(()),
                Reply::Error(error) => bail!("{error}"),
                _ => bail!("Could not read the host terminal screen"),
            }
        }
        let Reply::Output(output) = self.client.call(Action::Read {
            session: self.session,
            after: self.output,
        })?
        else {
            bail!("Could not read terminal output")
        };
        if output.start != self.output {
            bail!("This session exceeded its retained output. A fresh screen is required.");
        }
        self.output = output.next;
        self.ended = output.exit_code.is_some();
        if self.ended {
            self.input = None;
        }
        terminal.write(&output.bytes);
        if !output.bytes.is_empty() {
            *frame = terminal.frame()?;
        }
        Ok(())
    }

    fn take_input(&mut self) -> Result<()> {
        match self.client.call(Action::Acquire {
            session: self.session,
        })? {
            Reply::Acquired { next_input } => {
                self.input = Some(next_input);
                self.grid = None;
            }
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Could not acquire input"),
        }
        Ok(())
    }

    fn release(&mut self) -> Result<()> {
        self.input = None;
        match self.client.call(Action::Release {
            session: self.session,
        })? {
            Reply::Ok => Ok(()),
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Could not release input"),
        }
    }

    fn send(&mut self, bytes: Vec<u8>) -> Result<()> {
        let Some(sequence) = self.input.take() else {
            return Ok(());
        };
        match self.client.call(Action::Input {
            session: self.session,
            sequence,
            bytes,
        })? {
            Reply::Queued => {
                self.input = Some(sequence + 1);
                Ok(())
            }
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Could not confirm terminal input"),
        }
    }

    fn resize(&mut self, cols: u16, rows: u16) -> Result<()> {
        if self.input.is_none() || self.grid == Some((cols, rows)) {
            return Ok(());
        }
        self.grid = Some((cols, rows));
        match self.client.call(Action::Resize {
            session: self.session,
            cols,
            rows,
        })? {
            Reply::Ok => Ok(()),
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Could not resize the terminal"),
        }
    }

    fn history(&mut self, rows: u32) {
        if self.history_rows != rows {
            self.history_rows = rows;
            self.revision = None;
        }
    }
}

struct Pane {
    terminal: Terminal,
    frame: Frame,
    live: Option<Live>,
    message: Option<String>,
    follow_failed: bool,
    selection: Selection,
    composing: bool,
}

enum PaneSizeAction {
    Maximize,
    Restore,
}

impl Pane {
    fn new(mut terminal: Terminal, live: Option<Live>) -> Result<Self> {
        let frame = terminal.frame()?;
        Ok(Self {
            terminal,
            frame,
            live,
            message: None,
            follow_failed: false,
            selection: Selection::default(),
            composing: false,
        })
    }

    fn attach(ghostty: &Path, endpoint: &Path, session: u64) -> Result<Self> {
        let live = Live {
            client: Client::connect(endpoint)?,
            session,
            output: 0,
            revision: None,
            host_screen: true,
            history_rows: 0,
            grid: None,
            input: None,
            ended: false,
        };
        let terminal = unsafe { Terminal::load(ghostty, 80, 24)? };
        Self::new(terminal, Some(live))
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        if self.follow_failed {
            return;
        }
        let Some(live) = &mut self.live else { return };
        let before = (live.revision, live.output);
        let update = live.refresh(&mut self.terminal, &mut self.frame);
        if before != (live.revision, live.output) {
            self.selection.clear();
        }
        if let Err(error) = update {
            // Release the lease on a connection that can no longer show fresh output.
            if live.input.is_some() {
                let _ = live.release();
            }
            self.follow_failed = true;
            self.message = Some(error.to_string());
        } else if !live.ended {
            ctx.request_repaint_after(Duration::from_millis(40));
        }
    }

    fn ended(&self) -> bool {
        self.live.as_ref().is_some_and(|live| live.ended)
    }

    fn show(
        &mut self,
        parent: &mut egui::Ui,
        bounds: egui::Rect,
        index: usize,
        size_action: Option<PaneSizeAction>,
    ) -> bool {
        let session = self.live.as_ref().map(|live| live.session);
        let mut child = parent.new_child(
            egui::UiBuilder::new()
                .id(("terminal-pane", session))
                .max_rect(bounds),
        );
        child.set_clip_rect(bounds.intersect(parent.clip_rect()));
        let ui = &mut child;
        let title = if index == 0 {
            "Terminal"
        } else {
            "Project shell"
        };
        let split_title = (index != 0).then(|| format!("{title} {index}"));
        let accessible_title = split_title.as_deref().unwrap_or(title);
        let mut focus = false;
        let mut resize_pane = false;
        if let Some(live) = &mut self.live {
            ui.horizontal(|ui| {
                ui.strong(title);
                if self.follow_failed {
                    ui.label("Disconnected");
                } else if live.ended {
                    ui.label("Session ended");
                } else if live.input.is_some() {
                    if ui.button("Release input").clicked() {
                        self.message = live.release().err().map(|error| error.to_string());
                    }
                } else if ui.button("Take input").clicked() {
                    self.message = live.take_input().err().map(|error| error.to_string());
                    focus = self.message.is_none();
                }
                if live.history_rows > 0 && ui.button("Jump to latest").clicked() {
                    live.history(0);
                }
                if let Some(action) = size_action {
                    let button = match action {
                        PaneSizeAction::Maximize => {
                            let button = ui.small_button("Maximize");
                            ui.ctx().accesskit_node_builder(button.id, |node| {
                                node.set_label(format!("Maximize {accessible_title}"));
                            });
                            button
                        }
                        PaneSizeAction::Restore => ui.small_button("Restore panes"),
                    };
                    resize_pane = button.clicked();
                    focus |= resize_pane && live.input.is_some() && !self.follow_failed;
                }
            });
        }
        if let Some(message) = &self.message {
            ui.label(message);
        }
        let authoritative = self.live.as_ref().is_some_and(|live| live.host_screen);
        let response = if authoritative {
            if let Some(live) = &mut self.live
                && !self.follow_failed
                && live.input.is_some()
            {
                let width =
                    ui.fonts_mut(|fonts| fonts.glyph_width(&egui::FontId::monospace(15.0), 'M'));
                let cols = ((ui.available_width() / width) as u16).clamp(20, 150);
                let rows = ((ui.available_height() / 19.0) as u16).clamp(8, 32);
                if let Err(error) = live.resize(cols, rows) {
                    self.message = Some(error.to_string());
                }
            }
            draw_selectable_terminal(ui, &self.frame, true, &mut self.selection, accessible_title)
        } else {
            egui::ScrollArea::both()
                .show(ui, |ui| {
                    draw_selectable_terminal(
                        ui,
                        &self.frame,
                        false,
                        &mut self.selection,
                        accessible_title,
                    )
                })
                .inner
        };
        if let Some(live) = &mut self.live {
            if response.clicked() || focus {
                response.request_focus();
            }
            if authoritative && response.hovered() {
                let delta = ui.input(|input| input.smooth_scroll_delta.y);
                if delta.abs() >= 1.0 {
                    let rows = (delta / 16.0).round() as i32;
                    let rows = if rows == 0 {
                        delta.signum() as i32
                    } else {
                        rows
                    };
                    live.history(live.history_rows.saturating_add_signed(rows).min(50_000));
                    ui.ctx().request_repaint();
                }
            }
            // Keyboard activation of a pane control must never send the same key to the PTY.
            if !focus
                && !resize_pane
                && !self.follow_failed
                && response.has_focus()
                && live.input.is_some()
            {
                let rect = response.rect;
                if let Some((x, y)) = self.frame.cursor {
                    let cols = self.frame.rows.first().map_or(1, |row| row.len().max(1)) as f32;
                    let row_height = rect.height() / self.frame.rows.len().max(1) as f32;
                    let pos = rect.min
                        + egui::vec2(
                            f32::from(x) * rect.width() / cols,
                            f32::from(y) * row_height,
                        );
                    ui.ctx().output_mut(|output| {
                        output.ime = Some(egui::output::IMEOutput {
                            rect,
                            cursor_rect: egui::Rect::from_min_size(
                                pos,
                                egui::vec2(1.0, row_height),
                            ),
                        });
                    });
                }
                match input_bytes(ui.ctx(), &mut self.composing) {
                    Ok(bytes) if !bytes.is_empty() => {
                        live.history(0);
                        self.selection.clear();
                        self.message = live.send(bytes).err().map(|error| error.to_string());
                    }
                    Err(error) => self.message = Some(error.to_string()),
                    _ => {}
                }
            } else {
                self.composing = false;
            }
        }
        resize_pane
    }
}

struct Workspace {
    ghostty: PathBuf,
    endpoint: PathBuf,
    browser: Client,
    primary: u64,
    message: Option<String>,
    label: String,
    codex: Option<chat::ChatPanel>,
    show_chat: bool,
    sign_in: bool,
    acp: bool,
    imported: bool,
}

impl Workspace {
    fn split(&mut self) -> Result<Pane> {
        match self.browser.call(Action::OpenShell {
            parent: self.primary,
        })? {
            Reply::Started(shell) => Pane::attach(&self.ghostty, &self.endpoint, shell.id),
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Could not open a project shell"),
        }
    }

    fn codex_terminal(&mut self) -> Result<Pane> {
        match self.browser.call(Action::OpenCodexTerminal {
            session: self.primary,
        })? {
            Reply::Started(session) => Pane::attach(&self.ghostty, &self.endpoint, session.id),
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Could not open the Codex terminal"),
        }
    }
}

struct Window {
    primary: Pane,
    shells: Vec<Pane>,
    maximized: Option<u64>,
    workspace: Option<Workspace>,
}

impl Window {
    fn open(ghostty: &Path, endpoint: &Path, sessions: &[Session], requested: u64) -> Result<Self> {
        let session = sessions
            .iter()
            .find(|session| session.id == requested)
            .context("Unknown session")?;
        let primary = session.parent.unwrap_or(requested);
        let session = sessions
            .iter()
            .find(|session| session.id == primary)
            .context("Unknown primary session")?;
        let codex = session
            .has_chat()
            .then(|| chat::ChatPanel::new(session.acp));
        let label = session.label.clone().unwrap_or_else(|| {
            session.codex_profile.as_ref().map_or_else(
                || session.folder.display().to_string(),
                |profile| format!("Codex · {profile}"),
            )
        });
        let show_chat = codex.is_some();
        let first = if show_chat {
            Pane::new(unsafe { Terminal::load(ghostty, 80, 24)? }, None)?
        } else {
            Pane::attach(ghostty, endpoint, primary)?
        };
        let shells = sessions
            .iter()
            .filter(|session| session.parent == Some(primary) && !session.ended)
            .map(|session| Pane::attach(ghostty, endpoint, session.id))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            primary: first,
            shells,
            maximized: None,
            workspace: Some(Workspace {
                ghostty: ghostty.to_path_buf(),
                endpoint: endpoint.to_path_buf(),
                browser: Client::connect(endpoint)?,
                primary,
                message: None,
                label,
                codex,
                show_chat,
                sign_in: session.sign_in,
                acp: session.acp,
                imported: session.imported.is_some() && session.codex_profile.is_none(),
            }),
        })
    }

    fn show_panes(&mut self, ui: &mut egui::Ui) {
        let viewport = ui.available_rect_before_wrap();
        ui.allocate_rect(viewport, egui::Sense::hover());
        if self.shells.is_empty() {
            self.maximized = None;
            self.primary.show(ui, viewport, 0, None);
            return;
        }
        if let Some(maximized) = self.maximized {
            if let Some((index, pane)) = std::iter::once(&mut self.primary)
                .chain(&mut self.shells)
                .enumerate()
                .find(|(_, pane)| {
                    pane.live
                        .as_ref()
                        .is_some_and(|live| live.session == maximized)
                })
            {
                if pane.show(ui, viewport, index, Some(PaneSizeAction::Restore)) {
                    self.maximized = None;
                    ui.ctx().request_repaint();
                }
                return;
            }
            self.maximized = None;
        }
        let total = self.shells.len() + 1;
        let columns = if viewport.width() >= 1_150.0 && total > 4 {
            3
        } else {
            2
        };
        let rows = total.div_ceil(columns);
        let gap = ui.spacing().item_spacing;
        let height = (viewport.height() - gap.y * rows.saturating_sub(1) as f32) / rows as f32;
        for (index, pane) in std::iter::once(&mut self.primary)
            .chain(&mut self.shells)
            .enumerate()
        {
            let row = index / columns;
            let column = index % columns;
            let row_columns = (total - row * columns).min(columns);
            let width = (viewport.width() - gap.x * (row_columns - 1) as f32) / row_columns as f32;
            let corner = viewport.min
                + egui::vec2(
                    column as f32 * (width + gap.x),
                    row as f32 * (height + gap.y),
                );
            let rect =
                egui::Rect::from_min_size(corner, egui::vec2(width.max(1.0), height.max(1.0)));
            if pane.show(ui, rect, index, Some(PaneSizeAction::Maximize)) {
                self.maximized = pane.live.as_ref().map(|live| live.session);
                ui.ctx().request_repaint();
            }
        }
    }
}

impl eframe::App for Window {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(workspace) = &mut self.workspace
            && let Some(chat) = &mut workspace.codex
        {
            chat.refresh(ctx, &mut workspace.browser, workspace.primary);
        }
        self.primary.refresh(ctx);
        for pane in &mut self.shells {
            pane.refresh(ctx);
        }
        self.shells.retain(|pane| !pane.ended());
        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(workspace) = &mut self.workspace {
                if workspace.codex.is_some() {
                    let waiting = workspace.codex.as_ref().map_or(0, chat::ChatPanel::pending);
                    let label = if waiting > 0 {
                        format!("Chat · {waiting}")
                    } else {
                        "Chat".into()
                    };
                    ui.horizontal(|ui| {
                        if ui.selectable_label(workspace.show_chat, label).clicked() {
                            workspace.show_chat = true;
                        }
                        if ui
                            .selectable_label(
                                !workspace.show_chat,
                                if workspace.imported {
                                    "Project terminal"
                                } else {
                                    "Terminal"
                                },
                            )
                            .clicked()
                        {
                            if self.primary.live.as_ref().is_none_or(|live| live.ended) {
                                match workspace.codex_terminal() {
                                    Ok(pane) => {
                                        self.primary = pane;
                                        workspace.show_chat = false;
                                        workspace.message = None;
                                    }
                                    Err(error) => workspace.message = Some(error.to_string()),
                                }
                            } else {
                                workspace.show_chat = false;
                            }
                        }
                        if workspace.acp && ui.button("Stop agent").clicked() {
                            workspace.message = match workspace.browser.call(Action::StopAcp {
                                session: workspace.primary,
                            }) {
                                Ok(Reply::Ok) => None,
                                Ok(Reply::Error(error)) => Some(error),
                                _ => Some("Could not stop this agent".into()),
                            };
                        }
                        if !workspace.acp
                            && !workspace.imported
                            && let Some(chat) = &mut workspace.codex
                            && let Some(error) =
                                chat.yolo_control(ui, &mut workspace.browser, workspace.primary)
                        {
                            workspace.message = Some(error);
                        }
                    });
                }
                if workspace.show_chat
                    && let Some(chat) = &mut workspace.codex
                {
                    if let Some(message) = &workspace.message {
                        ui.label(message);
                    }
                    chat.show(
                        ui,
                        &mut workspace.browser,
                        workspace.primary,
                        &workspace.label,
                    );
                    return;
                }
                if let Some(chat) = &mut workspace.codex {
                    chat.cancel_dictation(&mut workspace.browser, workspace.primary);
                }
                if ui
                    .add_enabled(
                        !workspace.sign_in && !self.primary.ended() && self.shells.len() < 5,
                        egui::Button::new("Split terminal"),
                    )
                    .clicked()
                {
                    match workspace.split() {
                        Ok(pane) => {
                            self.shells.push(pane);
                            workspace.message = None;
                        }
                        Err(error) => workspace.message = Some(error.to_string()),
                    }
                }
                if let Some(message) = &workspace.message {
                    ui.label(message);
                }
            }
            self.show_panes(ui);
        });
    }
}

fn input_bytes(ctx: &egui::Context, composing: &mut bool) -> Result<Vec<u8>> {
    ctx.input(|input| {
        let mut bytes = Vec::new();
        let ime = *composing
            || input.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Ime(egui::ImeEvent::Commit(_) | egui::ImeEvent::Preedit(_))
                )
            });
        for event in &input.events {
            match event {
                egui::Event::Ime(egui::ImeEvent::Preedit(text)) => *composing = !text.is_empty(),
                egui::Event::Ime(egui::ImeEvent::Disabled) => *composing = false,
                egui::Event::Ime(egui::ImeEvent::Commit(text)) => {
                    *composing = false;
                    if !text.chars().any(char::is_control) {
                        bytes.extend(text.bytes());
                    }
                }
                egui::Event::Text(text) if !ime && !text.chars().any(char::is_control) => {
                    bytes.extend(text.bytes())
                }
                egui::Event::Paste(text) => {
                    anyhow::ensure!(
                        !text.chars().any(char::is_control),
                        "Paste one line of plain text into this terminal."
                    );
                    bytes.extend(text.bytes());
                }
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if !ime => {
                    let keys: &[u8] = match key {
                        Key::Enter => b"\r",
                        Key::Backspace => b"\x7f",
                        Key::Tab => b"\t",
                        Key::Escape => b"\x1b",
                        Key::ArrowUp => b"\x1b[A",
                        Key::ArrowDown => b"\x1b[B",
                        Key::ArrowRight => b"\x1b[C",
                        Key::ArrowLeft => b"\x1b[D",
                        Key::C if modifiers.ctrl && !modifiers.shift => b"\x03",
                        _ => b"",
                    };
                    bytes.extend(keys);
                }
                _ => {}
            }
        }
        anyhow::ensure!(
            bytes.len() <= togle_session::INPUT_BYTES,
            "Paste up to 4 KB at a time."
        );
        Ok(bytes)
    })
}

fn main() -> Result<()> {
    let args = std::env::args_os().skip(1);
    #[cfg(unix)]
    let mut args = args.peekable();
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
    let args = args.chain(bundled.iter().flat_map(|(args, _)| args.iter().cloned()));
    #[cfg(unix)]
    let update_record = bundled.as_ref().map(|(_, update)| update.record.clone());
    #[cfg(not(unix))]
    let update_record = None;
    let mut args = args;
    let ghostty = args.next().map(PathBuf::from).context(
        "Usage: togle-native-terminal <Ghostty library> <workspace endpoint | replay recording.json [allow|refuse] | attach endpoint session>",
    )?;
    let mode = args.next().context("Choose workspace, replay or attach")?;
    #[cfg(windows)]
    if mode == "check-desktop" {
        return check_desktop(&ghostty, args);
    }
    let app: Box<dyn eframe::App> = match mode.to_str() {
        Some("workspace") => {
            let endpoint = args.next().map(PathBuf::from).context("Missing endpoint")?;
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
            Box::new(Window::open(&ghostty, &endpoint, &sessions, requested)?)
        }
        _ => bail!("Choose workspace, replay or attach"),
    };
    let (app_id, app_title) = ("app.togle.native.dev", "Togle Native Dev");
    #[cfg(target_os = "macos")]
    let (app_id, app_title) = release_identity
        .map(|identity| (identity.app_id, identity.app_title))
        .unwrap_or((app_id, app_title));
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([830.0, 580.0])
            .with_app_id(app_id),
        ..Default::default()
    };
    eframe::run_native(
        app_title,
        options,
        Box::new(move |context| {
            togle_native_terminal::theme::apply(&context.egui_ctx);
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

mod chat;
#[cfg(target_os = "linux")]
mod desktop_linux;
#[cfg(target_os = "macos")]
mod desktop_macos;
mod devices;
mod geni;
mod host_update;
mod jobs;
mod launcher;
#[cfg(target_os = "macos")]
mod macos_bundle;
mod meetings;
mod quick_task;
mod screenshot;
mod services;
mod tasks;
#[cfg(windows)]
mod tray;
#[cfg(unix)]
mod unix_dev;
