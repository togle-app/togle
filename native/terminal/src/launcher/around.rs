//! The window around the page: the title bar, the sidebar with the sessions,
//! and the strip at the bottom of a narrow window.
use super::{Launcher, Page, chrome, computers::Place, focus::Focus, over::Over, person::Someone};
use crate::{meetings::UpcomingKey, tasks::SessionSources};
use eframe::egui::{
    Area, Context, Frame, Id, Order, Rect, Sense, SidePanel, TopBottomPanel, Ui, UiBuilder, vec2,
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use togle_native_terminal::{
    pages::frame::{
        Bar, Edge, FrameAction, ICONS, Room, Side, Sides, Tab, divider, saved, sidebar, strip,
        strip_height,
    },
    pages::today::notices::wants_brief,
    theme, ui,
    view::{self, Seen},
};
use togle_session::planner::agenda::Clock;

/// How often the numbers in the navigation are counted.
const COUNT: Duration = Duration::from_millis(500);

impl Page {
    /// Its place in the navigation. The settings have none.
    pub(super) fn place(self) -> Tab {
        match self {
            Self::Today | Self::AiConnection => Tab::Today,
            Self::Tasks => Tab::Tasks,
            Self::Agents | Self::Sessions => Tab::Sessions,
            Self::Inbox => Tab::Inbox,
            Self::Meetings => Tab::Calendar,
            Self::Devices => Tab::Devices,
            Self::Teams => Tab::Teams,
        }
    }
}

pub(super) struct Around {
    pub person: Someone,
    /// The width that someone gave the sidebar.
    width: Option<f32>,
    /// The same as in the file.
    kept: Option<f32>,
    file: Option<PathBuf>,
    waits: Waits,
    /// The Geni session over the page.
    pub over: Option<Over>,
    pub focus: Focus,
}

/// What the navigation says about the pages.
#[derive(Default)]
struct Waits {
    counted: Option<Instant>,
    today: usize,
    inbox: usize,
    meeting: Option<String>,
    /// The next ones, each with its title and its start.
    meetings: Vec<(UpcomingKey, String, i64)>,
    /// Those of the next day that nobody has prepared, for Activity.
    briefs: Vec<(UpcomingKey, String, i64)>,
}

impl Around {
    pub fn load() -> Self {
        let home = togle_native_host::dev_home().ok();
        Self::read(home.map(|home| home.join("desktop-sidebar")))
    }

    fn read(file: Option<PathBuf>) -> Self {
        let text = file.as_ref().map(std::fs::read_to_string);
        let width = text.and_then(|text| saved(&text.ok()?));
        Self {
            person: Someone::signed_in(),
            width,
            kept: width,
            file,
            waits: Waits::default(),
            over: None,
            focus: Focus::default(),
        }
    }

    /// Writes the width down once nobody holds the edge any more.
    fn keep(&mut self, held: bool) {
        if held || self.width == self.kept {
            return;
        }
        self.kept = self.width;
        let text = self
            .width
            .map(|width| width.to_string())
            .unwrap_or_default();
        if let Some(file) = &self.file {
            let _ = theme::save_desktop_setting(file, &text);
        }
    }

    pub fn meetings(&self) -> &[(UpcomingKey, String, i64)] {
        &self.waits.meetings
    }

    /// The meetings of the next day that nobody has prepared.
    pub fn briefs(&self) -> &[(UpcomingKey, String, i64)] {
        &self.waits.briefs
    }

    /// Today says how much it lists, so its title and the navigation agree.
    pub fn today_lists(&mut self, ctx: &Context, many: usize) {
        if std::mem::replace(&mut self.waits.today, many) != many {
            ctx.request_repaint();
        }
    }
}

/// When a meeting starts, in the few words that the navigation has room for.
fn soon(start: i64, clock: &Clock) -> String {
    match start.saturating_sub(clock.now).saturating_add(59) / 60 {
        ..=0 => "Now".into(),
        minutes @ ..=59 => format!("In {minutes} min"),
        _ => clock.time(start),
    }
}

impl Launcher {
    /// Everything that someone sees: the window around the page, the page and
    /// what lies over it.
    pub(super) fn show_window(&mut self, ctx: &Context, to_tray: bool) {
        self.press_keys(ctx);
        self.follow_focus();
        self.show_bar(ctx, to_tray);
        self.follow_work(ctx);
        self.show_copying(ctx);
        self.show_damage(ctx);
        // The page in view says how wide the panel of Geni can be.
        self.geni.fit(self.window_room(ctx).panel());
        self.show_navigation(ctx);
        let today = self.page == Page::Today;
        let dialogs = !self.mishap.hides_dialogs(today);
        if dialogs {
            self.show_geni(ctx);
            self.show_meeting_dialogs(ctx);
        }
        self.follow_computers(ctx);
        if self.covered() {
            self.show_geni_page(ctx);
        } else {
            self.show_layers(ctx);
            // The dialog about Pro stands in the place of the settings below it.
            if self.page == Page::AiConnection && !self.plans.is_open() {
                self.show_settings(ctx);
            }
        }
        if dialogs {
            self.show_source_dialogs(ctx);
            self.show_new_task(ctx);
            self.show_jump(ctx);
            self.show_goals(ctx);
            self.show_overview(ctx);
            self.show_session_dialogs(ctx);
            self.show_offer(ctx);
        }
        self.press_escape(ctx);
    }

    /// The host of an update copies the data before it answers this window.
    fn show_copying(&self, ctx: &Context) {
        const HEIGHT: f32 = 38.;
        if !self.session_read.silent() || !togle_native_host::copies_data() {
            return;
        }
        let p = theme::palette(&ctx.style().visuals);
        let words = "Togle copies your data before this update. This can take a minute.";
        TopBottomPanel::bottom("copying-data")
            .exact_height(HEIGHT)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE)
            .show(ctx, |ui| {
                let line = view::row::<()>()
                    .wide()
                    .h(HEIGHT)
                    .pad((0., 16.))
                    .fill(p.accent_soft)
                    .kid(view::text(words).font(13., 500));
                view::show(ui, ui.max_rect(), line)
            });
    }

    /// Saved files that the host could not read when it started. This stays
    /// until someone has read it.
    fn show_damage(&mut self, ctx: &Context) {
        const LINE: f32 = 21.;
        /// So many files have a line of their own.
        const NAMED: usize = 3;
        const WAITS: Duration = Duration::from_secs(3);
        let due = self.asked_host.is_none_or(|last| last.elapsed() >= WAITS);
        let due = due && self.client.waits();
        if due {
            self.asked_host = Some(Instant::now());
        }
        self.ask_host(due);
        let files = self.client.damaged();
        if files.is_empty() {
            return;
        }
        let mut lines = vec![
            "Togle could not read these files and started without them. It keeps them here."
                .to_owned(),
        ];
        let named = files.iter().take(NAMED);
        lines.extend(named.map(|file| format!("{}: {}", file.what, file.kept.display())));
        if files.len() > NAMED {
            lines.push(format!("And {} more", files.len() - NAMED));
        }
        let p = theme::palette(&ctx.style().visuals);
        let height = 20. + LINE * lines.len() as f32;
        let looks_only = self.client.looks_only();
        let shown = TopBottomPanel::bottom("damaged-files")
            .exact_height(height)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE)
            .show(ctx, |ui| {
                let lines = lines.into_iter().map(|line| {
                    let line = view::text(line).font(13., 500).ellipsis();
                    line.h(LINE)
                });
                let ok = view::btn(p, view::Look::Soft, "OK").on(());
                let bar = view::row()
                    .wide()
                    .h(height)
                    .pad((0., 16.))
                    .fill(p.warn_bg)
                    .kid(view::col().grow().kids(lines))
                    // The host takes no answer from a window of an agent.
                    .kids((!looks_only).then_some(ok));
                view::show(ui, ui.max_rect(), bar)
            });
        if !shown.inner.actions.is_empty()
            && let Err(error) = self.client.seen_damage()
        {
            self.error = Some(error.to_string());
        }
    }

    /// The navigation lists what waits on every page, so all of it stays
    /// current behind the one that shows.
    fn follow_work(&mut self, ctx: &Context) {
        self.refresh_sessions(ctx);
        self.geni.put_away(self.agents.archived());
        let sources = SessionSources {
            local: &self.sessions,
            archived: self.agents.archived(),
            names: &self.agents.names,
            paired: &mut self.paired,
        };
        let attention = self.geni.attention();
        self.tasks
            .follow(ctx, &mut self.client, &sources, attention);
        self.settle_chat_schedule();
        self.inbox.refresh_letters(ctx, &mut self.client);
        self.paired.refresh_directory(ctx, &mut self.client);
        self.follow_goals(ctx);
        self.follow_plan(ctx);
    }

    fn follow_computers(&mut self, ctx: &Context) {
        use togle_session::group_reports::Page as Reports;
        let page = self.in_view();
        self.tasks
            .sync_schedules(ctx, &mut self.client, &self.paired, page == Page::Tasks);
        self.inbox
            .sync_group(ctx, &mut self.client, &self.paired, Reports::Inbox, true);
        self.meetings
            .sync_group(ctx, &mut self.client, &self.paired, Reports::Meetings, true);
    }

    /// The page in view. The terminal is not on the screen while a Geni
    /// session lies over it.
    pub(super) fn show_page(&mut self, ctx: &Context) {
        self.show_check_notes(ctx);
        let covered = self.over().is_some();
        let lead = (!covered).then(|| self.leads_here()).flatten();
        match self.in_view() {
            Page::Today | Page::AiConnection => self.show_today(ctx),
            Page::Tasks => self.show_tasks(ctx),
            Page::Inbox => self.show_inbox(ctx),
            Page::Meetings => self.show_meetings(ctx),
            Page::Devices => self.show_devices(ctx),
            Page::Teams => self.show_teams(ctx),
            Page::Agents => self.show_session(ctx, covered, lead),
            Page::Sessions => {
                if !self.focused() {
                    self.show_wide_list(ctx);
                }
                self.show_session(ctx, covered || view::narrow(ctx), lead);
            }
        }
    }

    /// The session in front. A Geni session has its chat there.
    fn show_session(&mut self, ctx: &Context, hidden: bool, lead: Option<Place>) {
        match lead {
            _ if hidden => {}
            Some(place) => self.show_lead(ctx, &place, None),
            None => self.show_agent(ctx),
        }
    }

    fn show_bar(&mut self, ctx: &Context, to_tray: bool) {
        let bar = Bar {
            name: chrome::name(ctx),
            tools: true,
            geni: self.geni.open,
            mark: self.geni.mark(),
            news: self.geni.unread(),
            call: self.preparation.call(),
            microphone: self.preparation.microphone(),
            controls: chrome::controls(ctx, to_tray),
        };
        for action in chrome::titlebar(ctx, &bar, self.voice.as_ref()) {
            self.follow_frame(ctx, action);
        }
    }

    /// The title bar while the host is too old or too new to talk to.
    pub(super) fn show_bare_bar(&self, ctx: &Context, to_tray: bool) {
        let bar = Bar {
            name: chrome::name(ctx),
            tools: false,
            geni: false,
            mark: ui::GeniMark::Offline,
            news: 0,
            call: None,
            microphone: None,
            controls: chrome::controls(ctx, to_tray),
        };
        chrome::titlebar(ctx, &bar, self.voice.as_ref());
    }

    fn follow_frame(&mut self, ctx: &Context, action: FrameAction) {
        match action {
            FrameAction::Jump => self.open_jump(ctx),
            FrameAction::Geni => self.call_geni(ctx),
            FrameAction::StopMicrophone => self.preparation.stop_microphone(&mut self.client),
            FrameAction::Go(tab) => self.go(ctx, tab),
            FrameAction::Settings => self.show_preferences(ctx),
            // The title bar has done these.
            FrameAction::Minimize | FrameAction::Size | FrameAction::Close => {}
        }
        ctx.request_repaint();
    }

    /// The button of Ask Geni, or its keys.
    pub(super) fn call_geni(&mut self, ctx: &Context) {
        self.leave_focus();
        self.toggle_geni(ctx);
    }

    pub(super) fn toggle_geni(&mut self, ctx: &Context) {
        if self.geni.open {
            self.geni.close();
            if self.in_view().has_terminal() {
                self.turned_page();
            }
        } else {
            self.geni.open = true;
        }
        ctx.request_repaint();
    }

    /// The navigation, beside the page or below it.
    fn show_navigation(&mut self, ctx: &Context) {
        if self.focused() {
            return;
        }
        let side = self.side(ctx);
        let window = ctx.content_rect().size();
        let p = theme::palette(&ctx.style().visuals);
        if view::narrow(ctx) {
            // Geni and a Geni session have all the room there.
            if !self.geni.open && self.over().is_none() {
                let shown = TopBottomPanel::bottom("workspace-strip")
                    .exact_height(strip_height(window.y))
                    .resizable(false)
                    .show_separator_line(false)
                    .frame(Frame::NONE)
                    .show(ctx, |ui| {
                        let place = ui.max_rect();
                        view::show(ui, place, strip(p, &side, window))
                    });
                self.follow_navigation(ctx, shown.inner);
            }
            return;
        }
        let sides = self.sides(ctx);
        let shown = SidePanel::left("workspace-sidebar")
            .exact_width(sides.sidebar)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE)
            .show(ctx, |ui| {
                let place = ui.max_rect();
                let seen = view::show(ui, place, sidebar(p, &side, sides.sidebar, window));
                if let Some(room) = seen.place("sessions") {
                    self.show_sessions(&mut within(ui, room));
                }
                seen
            });
        let place = shown.response.rect;
        self.follow_navigation(ctx, shown.inner);
        self.show_edge(ctx, place, sides);
    }

    fn follow_navigation(&mut self, ctx: &Context, seen: Seen<FrameAction>) {
        for action in seen.actions {
            self.follow_frame(ctx, action);
        }
    }

    fn window_room(&self, ctx: &Context) -> Room {
        Room {
            width: ctx.content_rect().width(),
            geni: self.docked(ctx).unwrap_or_else(|| {
                match self.tasks.managing && self.page == Page::Tasks {
                    true => self.geni.beside_width(ctx).unwrap_or(0.),
                    false => self.geni.dock_width(ctx),
                }
            }),
            page: self.in_view().place(),
            list: self.lists_sessions(),
            chosen: self.around.width,
        }
    }

    pub(super) fn sides(&self, ctx: &Context) -> Sides {
        self.window_room(ctx).sides()
    }

    /// The edge of the sidebar lies a little over the page, so it is easy to
    /// take hold of.
    fn show_edge(&mut self, ctx: &Context, sidebar: Rect, sides: Sides) {
        let place = Rect::from_center_size(sidebar.right_center(), vec2(10., sidebar.height()));
        let area = Area::new(Id::new("workspace-sidebar-edge"))
            .order(Order::Background)
            .fixed_pos(place.min)
            .constrain(false)
            .movable(false)
            .fade_in(false);
        let shown = area.show(ctx, |ui| {
            ui.set_clip_rect(place);
            ui.allocate_rect(place, Sense::hover());
            divider(ui, sidebar, sides)
        });
        if let Some(edge) = shown.inner {
            self.around.width = match edge {
                Edge::Width(width) => Some(width),
                Edge::Usual => None,
            };
            // With names there is no room for the wide list.
            if self.around.width != Some(ICONS) && self.page == Page::Sessions {
                self.page = Page::Agents;
            }
            ctx.request_repaint();
        }
        let held = ctx.input(|input| input.pointer.any_down());
        self.around.keep(held);
    }

    /// All sessions, beside the terminal or as a page of their own.
    fn show_wide_list(&mut self, ctx: &Context) {
        let p = theme::palette(&ctx.style().visuals);
        let frame = Frame::NONE.fill(p.list);
        if view::narrow(ctx) {
            self.refresh_sessions(ctx);
            view::page(ctx, |ui| {
                let place = ui.max_rect();
                ui.painter().rect_filled(place, 0, p.list);
                self.show_session_list(ui);
            });
            return;
        }
        let width = self.sides(ctx).list;
        SidePanel::left("workspace-sessions")
            .exact_width(width)
            .resizable(false)
            .show_separator_line(false)
            .frame(frame)
            .show(ctx, |ui| {
                let place = ui.max_rect();
                let line = Rect::from_min_max(place.right_top() - vec2(1., 0.), place.max);
                ui.painter().rect_filled(line, 0, p.line);
                let room = place.with_max_x(line.left());
                self.show_session_list(&mut within(ui, room));
            });
    }

    fn side(&mut self, ctx: &Context) -> Side {
        self.count(ctx);
        let waits = &self.around.waits;
        let covers_settings = self.page == Page::AiConnection && self.covered();
        Side {
            chosen: (!covers_settings).then(|| self.in_view().place()),
            today: waits.today,
            inbox: waits.inbox,
            calendar: waits.meeting.clone(),
            recording: self.preparation.is_recording(),
            person: self.around.person.row(),
        }
    }

    fn count(&mut self, ctx: &Context) {
        ctx.request_repaint_after(COUNT);
        let counted = self.around.waits.counted;
        // The Inbox shows what an answer changes at once.
        let old = counted.is_none_or(|at| at.elapsed() >= COUNT);
        if !old && self.page != Page::Inbox {
            return;
        }
        let events = self
            .preparation
            .upcoming(ctx, &mut self.client, &mut self.meetings);
        let clock = self.meetings.calendars().clock;
        // A meeting that has begun is no longer the next one.
        let next = events.iter().find(|event| event.start + 60 > clock.now);
        self.around.waits = Waits {
            counted: Some(Instant::now()),
            today: self.count_waiting(),
            inbox: self.inbox.your_turn().len(),
            meeting: next.map(|event| soon(event.start, &clock)),
            briefs: events
                .iter()
                .filter(|event| wants_brief(event.start, clock.now, event.unprepared))
                .map(|event| (event.key.clone(), event.title.clone(), event.start))
                .collect(),
            meetings: events
                .into_iter()
                .map(|event| (event.key, event.title, event.start))
                .collect(),
        };
    }
}

/// A part of this area with nothing from outside in it.
fn within(ui: &mut Ui, room: Rect) -> Ui {
    let mut inner = ui.new_child(UiBuilder::new().id_salt("inside").max_rect(room));
    inner.set_clip_rect(room.intersect(ui.clip_rect()));
    inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_width_of_the_sidebar_comes_back_after_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("desktop-sidebar");
        let read = || Around::read(Some(file.clone()));
        let mut around = read();
        assert_eq!(around.width, None);
        around.width = Some(290.);
        around.keep(true);
        assert!(!file.exists(), "someone still holds the edge");
        around.keep(false);
        assert_eq!(read().width, Some(290.));
        around.width = None;
        around.keep(false);
        assert_eq!(read().width, None);
        std::fs::write(&file, "150").unwrap();
        assert_eq!(read().width, None, "the sidebar never has this width");
    }

    #[test]
    fn a_meeting_counts_down_in_its_last_hour() {
        let clock = Clock {
            now: 1_789_456_500,
            zone: "Europe/Berlin".parse().unwrap(),
        };
        let at = |seconds: i64| soon(clock.now + seconds, &clock);
        assert_eq!(at(900), "In 15 min");
        assert_eq!(at(841), "In 15 min");
        assert_eq!(at(1), "In 1 min");
        assert_eq!(at(0), "Now");
        assert_eq!(at(-30), "Now");
        assert_eq!(at(3540), "In 59 min");
        assert_eq!(at(3541), clock.time(clock.now + 3541));
    }
}
