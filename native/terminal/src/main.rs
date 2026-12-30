use anyhow::{Context, Result, anyhow, bail};
use eframe::egui::{self, Key};
use launcher::refresh::Errand;
use notes::Tone;
use std::path::{Path, PathBuf};
use terminal_layout::{Command as PaneCommand, Controls as PaneControls, PaneId, Tree};
use terminal_pane::{Live, Order, Pane, PaneView};
use togle_native_host::Client;
use togle_native_terminal::{Recording, Terminal, ui::AgentMark, view};
use togle_session::{Action, Reply, Session};

struct Workspace {
    ghostty: PathBuf,
    endpoint: PathBuf,
    layout_path: Option<PathBuf>,
    browser: Client,
    master: Session,
    message: Option<String>,
    heading: session_header::Heading,
    codex: Option<chat::ChatPanel>,
    show_chat: bool,
    sign_in: bool,
    terminal_history: bool,
    controls: session_controls::Controls,
    /// The commands that someone ends.
    ending: Option<Errand>,
    /// The shell that opens, and the place beside which it goes.
    opening: Option<(PaneId, terminal_layout::Axis, Errand)>,
    /// The line below the terminal of the agent holds YOLO, not the header.
    foot: bool,
}

impl Workspace {
    /// Opens a shell beside a terminal. A second press waits for the first.
    fn split(&mut self, beside: PaneId, axis: terminal_layout::Axis) {
        if self.opening.is_none() {
            let parent = self.master.id;
            let open = Errand::start(&mut self.browser, Action::OpenShell { parent });
            self.opening = Some((beside, axis, open));
            self.message = Some("Opening a terminal…".to_owned());
        }
    }

    /// The program in the terminal of the agent. A shell has none.
    fn mark(&self) -> Option<AgentMark> {
        let program = self.master.program.as_ref();
        let program = || program.map(|program| AgentMark::of(&program.id, &program.name));
        self.heading.mark().or_else(program)
    }

    /// The middle of the line below a terminal: YOLO and what the
    /// conversation used below the agent, and what went wrong where it `says`
    /// so.
    fn show_foot(&mut self, ui: &mut egui::Ui, id: PaneId, rest: egui::Rect, says: bool) {
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        // "Ask" stands at the end of it below a shell.
        let end = rest.right() - if id == PaneId::Primary { 0. } else { 120. };
        let rest = rest.with_max_x(end.max(rest.left()));
        let builder = egui::UiBuilder::new().id(ui.id().with(("foot-middle", id)));
        let mut line = ui.new_child(builder.max_rect(rest).layout(layout));
        line.set_clip_rect(rest.intersect(ui.clip_rect()));
        line.spacing_mut().item_spacing.x = 9.;
        let chat = self.codex.as_mut().filter(|_| id == PaneId::Primary);
        if let Some(chat) = chat.filter(|_| self.master.agent_item())
            && rest.width() > 80.
            && let Some(problem) = chat.yolo_control(&mut line, &mut self.browser, &self.master)
        {
            self.message = Some(problem);
        }
        let room = line.available_width();
        if let Some(message) = self.message.as_ref().filter(|_| says) {
            let color = togle_native_terminal::theme::palette(line.visuals()).body;
            let words = egui::RichText::new(message).size(12.).color(color);
            line.add(egui::Label::new(words).truncate());
        } else if let Some(chat) = self.codex.as_ref()
            && id == PaneId::Primary
            && room > 110.
        {
            line.add_space(9.);
            chat.show_usage(&mut line);
        }
    }

    /// The shell that opened, once.
    fn opened(&mut self) -> Option<Result<(PaneId, terminal_layout::Axis, Session)>> {
        let (beside, axis, open) = self.opening.as_ref()?;
        let (reply, beside, axis) = (open.take(&self.browser)?, *beside, *axis);
        self.opening = None;
        self.message = None;
        Some(match reply {
            Ok(Reply::Started(shell)) if shell.shell_of(&self.master) => Ok((beside, axis, shell)),
            Ok(Reply::Error(error)) => Err(anyhow!("{error}")),
            Ok(_) => Err(anyhow!("Could not open a project shell")),
            Err(_) => Err(anyhow!(
                "Togle did not confirm the terminal. It appears here if it opened."
            )),
        })
    }
}

struct Window {
    primary: Pane,
    shells: Vec<Pane>,
    layout: Tree,
    active_pane: PaneId,
    focus_pane: Option<PaneId>,
    /// The terminal that has the keyboard in this frame.
    keyboard: Option<PaneId>,
    maximized: Option<PaneId>,
    /// Someone chose this agent. Its terminal gets the keyboard once it is
    /// there.
    wants_keys: enter::Wish,
    help: shell_help::ShellHelp,
    workspace: Option<Workspace>,
}

impl Window {
    /// The conversation of the agent in this window.
    fn chat(&mut self) -> Option<&mut chat::ChatPanel> {
        self.workspace.as_mut()?.codex.as_mut()
    }

    /// The session whose terminals show here, not its conversation.
    fn terminals_of(&self) -> Option<u64> {
        let workspace = self.workspace.as_ref()?;
        (!workspace.show_chat).then_some(workspace.master.id)
    }

    /// The page says above the terminals of this session what it waits for,
    /// so no card says it in this frame.
    fn says_above(&mut self, session: u64, above: chat::Above) {
        if self.terminals_of() == Some(session)
            && let Some(chat) = self.chat()
        {
            chat.says_above(above);
        }
    }

    fn suspend_input(&mut self, ctx: Option<&egui::Context>) {
        if let Some(chat) = self.chat() {
            chat.pause_terminal();
        }
        for pane in std::iter::once(&mut self.primary).chain(&mut self.shells) {
            pane.hide(ctx);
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
        let vacant = !session.opens_terminal() && open_shells.clone().next().is_none();
        let first = if vacant {
            Pane::vacant(ghostty)?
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
            keyboard: None,
            maximized: None,
            wants_keys: Default::default(),
            help: Default::default(),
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
                codex,
                show_chat: vacant && session.scheduled_run(),
                sign_in: session.sign_in,
                terminal_history: session.terminal_history(),
                controls: Default::default(),
                ending: None,
                opening: None,
                foot: !(vacant && session.scheduled_run()),
            }),
        })
    }

    /// The keys go to the agent. The first one takes the input from a phone
    /// or another window that nobody types on.
    fn focus_cli(&mut self) {
        if !self.primary.runs() {
            return;
        }
        if let Some(workspace) = &mut self.workspace {
            workspace.show_chat = false;
        }
        self.maximized = None;
        self.active_pane = PaneId::Primary;
        self.focus_pane = Some(PaneId::Primary);
    }

    fn show_panes(&mut self, ui: &mut egui::Ui, question_height: f32) {
        let viewport = match self.workspace {
            Some(_) => terminal_layout::place(ui),
            None => ui.available_rect_before_wrap(),
        };
        if viewport.width() <= 0.0 || viewport.height() <= 0.0 {
            return;
        }
        ui.allocate_rect(viewport, egui::Sense::hover());
        let Some(workspace) = &self.workspace else {
            self.primary.show(ui, viewport, None);
            return;
        };
        if self.maximized.is_some()
            && !self.help.writes()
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
        let mut go = None;
        let around = shell_help::Around::new(workspace, &self.primary, &self.shells);
        let mut wish = None;
        let alone = geometry.panes.len() == 1;
        let mark = workspace.mark();
        let mut feet = Vec::new();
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
            let chat = workspace.codex.as_ref().filter(|_| index == 0);
            let vacancy = chat
                .filter(|_| pane.live.is_none() || pane.ended())
                .map(|chat| chat.vacancy(&workspace.browser, &workspace.master));
            let shown = pane.show(
                ui,
                bounds,
                Some(PaneView {
                    master_title: (index == 0 && workspace.codex.is_some()).then(|| {
                        workspace
                            .heading
                            .terminal_title()
                            .unwrap_or("Agent terminal")
                    }),
                    mark: mark.filter(|_| index == 0),
                    question_height: if index == 0 { question_height } else { 0. },
                    alone,
                    index,
                    active,
                    focus,
                    zoom,
                    controls,
                    vacancy,
                }),
            );
            // A terminal without its first screen takes the keyboard later.
            if focus && shown.focused {
                self.focus_pane = None;
            }
            if shown.focused {
                self.keyboard = Some(id);
            }
            if shown.focused && press.is_none() && !active {
                self.active_pane = id;
                ui.ctx().request_repaint();
            }
            if let Some(action) = shown.command {
                command = Some((id, action));
            }
            go = go.or(shown.go);
            if let Some(bar) = shown.bar {
                let runs = pane.live.is_some().then(|| pane.runs());
                let connection =
                    if index == 0 && pane.live.is_none() && workspace.master.elsewhere() {
                        terminal_pane::external_connection(&workspace.master)
                    } else {
                        pane.connection()
                    };
                let foot = terminal_layout::foot(ui, ("foot", id), bar, &connection, runs);
                if foot.attaches {
                    pane.choose_files();
                    ui.ctx().request_repaint();
                }
                feet.push((id, foot.rest));
            }
            if let Some(around) = &around {
                let client = &workspace.browser;
                let mut here = shell_help::Here { pane, client };
                let wanted = self.help.show(ui, id, &mut here, around);
                wish = wish.or(wanted);
            }
        }
        let front = self.active_pane;
        if let Some(workspace) = &mut self.workspace {
            workspace.foot = feet.iter().any(|(id, _)| *id == PaneId::Primary);
            // What went wrong stands where someone works.
            let says = feet.iter().find(|(id, _)| *id == front).or(feet.first());
            let says = says.map(|(id, _)| *id);
            for (id, rest) in &feet {
                workspace.show_foot(ui, *id, *rest, says == Some(*id));
            }
            if feet.is_empty()
                && let Some(message) = &workspace.message
            {
                ui.put(
                    viewport.with_max_y(viewport.top() + 24.),
                    egui::Label::new(message),
                );
            }
        }
        if let Some(wish) = wish {
            self.follow_wish(ui.ctx(), wish);
        }
        if let Some(go) = go {
            self.start(&ui.ctx().clone(), go);
            ui.ctx().request_repaint();
        }
        let mut save = geometry.saved_change;
        if let Some((id, command)) = command {
            save |= self.terminal_command(ui.ctx(), id, command);
            ui.ctx().request_repaint();
        }
        if save {
            self.save_layout();
        }
    }

    fn terminal_command(&mut self, ctx: &egui::Context, id: PaneId, command: PaneCommand) -> bool {
        let Some(workspace) = &mut self.workspace else {
            return false;
        };
        match command {
            PaneCommand::Split(axis) => {
                workspace.split(id, axis);
                self.settle_shells(ctx)
            }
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
                let asked = live.order(ctx, Order::Stop);
                workspace.message = asked.err().map(|error| error.to_string());
                self.settle_shells(ctx)
            }
        }
    }

    /// Takes the shells that opened or closed since the press on them. Returns
    /// whether the layout changed.
    fn settle_shells(&mut self, ctx: &egui::Context) -> bool {
        let Some(workspace) = &mut self.workspace else {
            return false;
        };
        workspace.settle_ending();
        let mut changed = false;
        if let Some(opened) = workspace.opened() {
            let shown = opened.and_then(|(beside, axis, shell)| {
                let id = PaneId::Shell(shell.id);
                // The list of sessions can have it already.
                let mut open = self.shells.iter().filter_map(|pane| pane.live.as_ref());
                if !open.any(|live| live.session == shell.id) {
                    let pane = Pane::shell(&workspace.ghostty, &workspace.endpoint, &shell)?;
                    self.shells.push(pane);
                }
                self.layout.remove_shell(shell.id);
                if !self.layout.split(beside, shell.id, axis) {
                    self.layout.split(PaneId::Primary, shell.id, axis);
                }
                self.active_pane = id;
                self.focus_pane = Some(id);
                self.wants_keys.hold(ctx);
                Ok(())
            });
            changed = shown.is_ok();
            workspace.message = shown.err().map(|error| error.to_string());
        }
        let shells = self.shells.iter_mut();
        let told: Vec<_> = shells
            .filter_map(|pane| {
                let live = pane.live.as_mut()?;
                Some((live.session, live.told()?.1))
            })
            .collect();
        for (shell, result) in told {
            let closed = result.is_ok();
            if let Some(workspace) = &mut self.workspace {
                workspace.message = result.err().map(|error| error.to_string());
            }
            if closed {
                let front = self.active_pane == PaneId::Shell(shell);
                self.forget_shell(shell);
                if front {
                    self.focus_pane = Some(self.active_pane);
                }
                changed = true;
            }
        }
        changed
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
        self.header(ctx, Default::default());
        self.terminals(ctx);
    }
}

impl Window {
    /// The header over the terminals. What someone wants beyond this session
    /// goes to the caller.
    pub(crate) fn header(
        &mut self,
        ctx: &egui::Context,
        around: session_header::Around<'_>,
    ) -> Option<session_header::Intent> {
        let workspace = self.workspace.as_mut()?;
        if self.primary.ended() {
            workspace.heading.stopped();
        }
        let live = self.primary.live.as_mut();
        session_header::panel(ctx, |ui| workspace.session_header(ui, live, around))
    }

    /// The terminals below it.
    pub(crate) fn terminals(&mut self, ctx: &egui::Context) {
        togle_native_terminal::ui::agent_pane(ctx).show(ctx, |ui| self.page(ui));
    }

    /// Reads what is new and draws the agent in the rest of `ui`.
    pub(crate) fn page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.settle(&ctx);
        self.read(&ctx);
        if self.settle_shells(&ctx) {
            self.save_layout();
        }
        self.follow_early(&ctx, ui.max_rect());
        self.keyboard = None;
        let foot = |window: &Self| window.workspace.as_ref().is_some_and(|all| all.foot);
        let before = foot(self);
        self.draw(ui);
        if foot(self) != before {
            // The header above it stands already.
            ctx.request_repaint();
        }
        self.output(&ctx);
    }

    fn read(&mut self, ctx: &egui::Context) {
        if let Some(workspace) = &mut self.workspace
            && let Some(chat) = &mut workspace.codex
        {
            chat.refresh_for(
                ctx,
                &workspace.browser,
                &workspace.master,
                !workspace.show_chat,
            );
        }
        let chat = self
            .workspace
            .as_ref()
            .is_some_and(|w| w.show_chat && w.codex.is_some());
        let zoom = self.maximized;
        if !chat && zoom.is_none_or(|id| id == PaneId::Primary) {
            self.primary.refresh(ctx);
        } else {
            self.primary.hide(Some(ctx));
        }
        for pane in &mut self.shells {
            if !chat
                && zoom.is_none_or(|id| {
                    pane.live
                        .as_ref()
                        .is_some_and(|live| id == PaneId::Shell(live.session))
                })
            {
                pane.refresh(ctx);
            } else {
                pane.hide(Some(ctx));
            }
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
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        let mut question_height = 0.;
        if let Some(workspace) = &mut self.workspace {
            workspace.foot = false;
            #[cfg(windows)]
            if let Some(chat) = workspace.codex.as_mut() {
                let visible =
                    !workspace.show_chat && self.primary.live.is_none() && self.shells.is_empty();
                chat.console
                    .update(ui.ctx(), &workspace.browser, &workspace.master, visible);
            }
            if matches!(
                workspace.controls,
                session_controls::Controls::ConfirmFinish
            ) && let Some(live) = self.primary.live.as_mut().filter(|live| !live.ended)
            {
                workspace.finish_confirmation(ui.ctx(), live);
            }
            if let Some(live) = self.primary.live.as_mut()
                && workspace.settle_order(live)
            {
                self.wants_keys.want(ui.ctx());
            }
            let order = self.primary.live.as_ref().and_then(Live::ordered);
            workspace.control_notice(ui, self.primary.ended(), order);
            if workspace.agent_terminal(ui, self.primary.live.as_mut()) {
                self.wants_keys.want(ui.ctx());
            }
            #[cfg(windows)]
            if self.primary.live.is_none()
                && self.shells.is_empty()
                && let Some(chat) = &mut workspace.codex
                && !workspace.show_chat
                && chat.console.follows()
            {
                chat.show_usage(ui);
                chat.console
                    .show(ui, &workspace.heading.detail, &workspace.master);
                return;
            }
            // When the external program has no verified local screen, its
            // history is the usable view. An explicit takeover stays available.
            if workspace.master.elsewhere()
                && !workspace.master.can_move_here()
                && self.primary.live.is_none()
                && self.shells.is_empty()
            {
                workspace.show_chat = true;
            }
            if workspace.show_chat
                && let Some(chat) = &mut workspace.codex
            {
                // A scheduled run has only what it said.
                let can_return = chat::can_return(
                    &workspace.master,
                    self.primary.runs() || !self.shells.is_empty() || chat.original_ready(),
                );
                let words = workspace.message.as_deref();
                let back = [(view::Look::Text, "Back to terminal", ())];
                let back = back.into_iter().filter(|_| can_return);
                if (can_return || words.is_some())
                    && notes::line(ui, Tone::Quiet, words.unwrap_or_default(), back).is_some()
                {
                    workspace.show_chat = false;
                    self.wants_keys.want(ui.ctx());
                }
                chat.show(ui, &mut workspace.browser, &workspace.master);
                if chat.take_open_terminal() && can_return {
                    workspace.show_chat = false;
                    self.wants_keys.want(ui.ctx());
                    ui.ctx().request_repaint();
                }
                return;
            }
            if let Some(chat) = &mut workspace.codex {
                let before = terminal_layout::place(ui).top();
                if chat.show_approvals(ui, &mut workspace.browser, &workspace.master) {
                    question_height = (terminal_layout::place(ui).top() - before).max(0.);
                }
            }
        }
        self.show_panes(ui, question_height);
    }
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1).peekable();
    let software = graphics::software_requested(
        &mut args,
        std::env::var_os("TOGLE_SOFTWARE_RENDERING").as_deref(),
    );
    if args.next_if(|arg| arg == "--check-renderer").is_some() {
        anyhow::ensure!(args.next().is_none(), "Unexpected renderer check arguments");
        return check_renderer(software, true);
    }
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
        "Usage: togle-native-terminal [--software] <Ghostty library> <workspace endpoint | replay recording.json [allow|refuse] | attach endpoint session>",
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
        return check_desktop(&ghostty, args, software);
    }
    let mut open = None;
    let app: Box<dyn eframe::App> = match mode.to_str() {
        Some("workspace") => {
            let endpoint = args.next().map(PathBuf::from).context("Missing endpoint")?;
            // Dev reload opens the new window before it closes this one.
            if std::env::var_os("TOGLE_NATIVE_DEV_RELOAD").is_none()
                && launcher::raise_open_window(&endpoint)
            {
                return Ok(());
            }
            open = crash_note::watch();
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
                keyboard: None,
                maximized: None,
                wants_keys: Default::default(),
                help: Default::default(),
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
    let viewport = egui::ViewportBuilder::default()
        .with_app_id(app_id)
        .with_icon(app_icon::icon());
    let workspace = mode == "workspace";
    let viewport = if workspace {
        #[cfg(windows)]
        let viewport = viewport.with_decorations(false).with_has_shadow(true);
        #[cfg(target_os = "macos")]
        let viewport = desktop_macos::workspace_viewport(viewport);
        viewport
            .with_inner_size([960.0, 820.0])
            .with_min_inner_size([400.0, 420.0])
    } else {
        viewport.with_inner_size([830.0, 580.0])
    };
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: graphics::options(software),
        on_graphics_error: Some(std::sync::Arc::new(graphics::note)),
        viewport,
        ..Default::default()
    };
    let ended = eframe::run_native(
        app_title,
        options,
        Box::new(move |context| {
            togle_native_terminal::theme::apply_desktop(&context.egui_ctx);
            #[cfg(target_os = "macos")]
            if workspace {
                desktop_macos::align_window_buttons(context);
            }
            #[cfg(windows)]
            file_dialog::stands_over(&context.egui_ctx, tray::WorkspaceWindow::of(context));
            Ok(app)
        }),
    );
    if let (Some(open), Err(error)) = (&open, &ended) {
        open.failed(error);
    }
    parting::finish(std::time::Duration::from_secs(2));
    ended.map_err(|error| anyhow::anyhow!("{error}"))
}

#[cfg(windows)]
fn check_desktop(
    ghostty: &Path,
    mut args: impl Iterator<Item = std::ffi::OsString>,
    software: bool,
) -> Result<()> {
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

    check_renderer(software, false)
}

fn check_renderer(software: bool, report: bool) -> Result<()> {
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
            wgpu_options: graphics::options(software),
            persist_window: false,
            viewport: egui::ViewportBuilder::default()
                .with_icon(app_icon::icon())
                .with_visible(false)
                .with_inner_size([64.0, 64.0]),
            ..Default::default()
        },
        Box::new(move |context| {
            let renderer = context.wgpu_render_state.as_ref().ok_or_else(|| {
                std::io::Error::other("Could not start the Native Dev desktop renderer")
            })?;
            if report {
                let info = renderer.adapter.get_info();
                println!(
                    "Togle renderer {:?} via {:?}",
                    info.device_type, info.backend
                );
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
mod app_icon;
mod chat;
mod clipboard;
mod crash_note;
#[cfg(target_os = "linux")]
mod desktop_linux;
#[cfg(target_os = "macos")]
mod desktop_macos;
#[cfg(any(windows, target_os = "macos"))]
mod desktop_motion;
mod devices;
mod enter;
mod file_dialog;
mod geni;
mod graphics;
mod host_update;
mod jobs;
mod launcher;
#[cfg(windows)]
mod local_console;
#[cfg(test)]
mod look;
#[cfg(target_os = "macos")]
mod macos_bundle;
#[cfg(test)]
mod made_up_cli;
#[cfg(test)]
mod made_up_host;
mod meetings;
mod notes;
mod pane_input;
mod pane_sync;
mod parting;
mod plans;
mod quick_task;
mod screenshot;
mod services;
mod session_controls;
mod session_header;
mod shell_help;
mod tasks;
mod terminal_layout;
mod terminal_pane;
#[cfg(windows)]
mod tray;
#[cfg(unix)]
mod unix_dev;
mod voice;
