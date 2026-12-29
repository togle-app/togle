//! The sessions in the window: the tree in the sidebar, the wide list, and
//! what a press in them opens.
mod dialogs;
mod library;
mod partners;

pub(in crate::launcher) use dialogs::Dialogs;
pub(super) use partners::Partners;

use super::{
    Launcher, Page, SettingsSection,
    agents::{
        Destination, Spot, View,
        menu::About,
        plan::{Plan, Target, Which, queued_start},
    },
    computers::Place,
};
use crate::devices::PairedSelection;
use eframe::egui::{Context, Rect, Ui, pos2};
use std::{collections::HashMap, rc::Rc};
use togle_native_terminal::{
    pages::tree::{
        self, Beside, Filter, List, Room, TreeAction,
        foot::{Foot, News, foot},
        search_id, slim,
        start::Kind,
    },
    theme::palette,
    view::{self, Seen},
};

/// A window with less height keeps the icons of the sidebar closer together.
const LOW: f32 = 660.;

impl Launcher {
    /// The sessions in the room that the navigation leaves in the sidebar.
    pub(super) fn show_sessions(&mut self, ui: &mut Ui) {
        let p = palette(ui.visuals());
        let room = ui.max_rect();
        if room.width() < 100. {
            let beside = match self.in_view() {
                Page::Sessions => Beside::List,
                Page::Agents => Beside::Terminal,
                _ => Beside::Nothing,
            };
            let low = ui.ctx().content_rect().height() <= LOW;
            let seen = view::show(ui, room, slim(p, beside, low));
            for action in seen.actions {
                self.follow_tree(ui.ctx(), action, &Plan::default());
            }
            return;
        }
        let room = self.show_foot(ui, room);
        let plan = self.arrange(ui, false);
        let seen = self.agents.kept.show(ui, room, p, &plan.tree);
        self.follow_rows(ui, seen, &plan);
    }

    /// What stands below the tree. Returns the room above it.
    fn show_foot(&mut self, ui: &mut Ui, room: Rect) -> Rect {
        let p = palette(ui.visuals());
        let page = Foot {
            news: self.agents.news().map(|(words, waits)| News {
                words: words.to_owned(),
                waits,
            }),
            update: self.host_update.news(ui.ctx()).map(str::to_owned),
            ..Foot::default()
        };
        let Some(foot) = foot(p, &page) else {
            return room;
        };
        let laid = view::lay(ui, foot.id("foot"), Some(room.width()), None);
        let top = room.bottom() - laid.size().y;
        let seen = laid.show(ui, pos2(room.left(), top));
        for action in seen.actions {
            self.follow_tree(ui.ctx(), action, &Plan::default());
        }
        room.with_max_y(top)
    }

    /// The wide list, which has the room of a page or a part of it.
    pub(super) fn show_session_list(&mut self, ui: &mut Ui) {
        let p = palette(ui.visuals());
        let ctx = &ui.ctx().clone();
        let plan = self.arrange(ui, true);
        let window = ctx.content_rect().width();
        let narrow = view::narrow(ctx);
        let sidebar = if narrow { 0. } else { self.sides(ctx).sidebar };
        let room = Room {
            window,
            page: window - sidebar - self.geni.dock_width(ctx),
            narrow,
            typing: ctx.memory(|memory| memory.has_focus(search_id())),
        };
        let options = Which::options(&self.here(), &self.paired);
        let which = |(_, which): &(String, Which)| *which == self.agents.which;
        let at = options.iter().position(which).unwrap_or_default();
        // A frame that fails leaves the search as it was.
        let mut search = self.session_search.clone();
        let list = List {
            profiles: true,
            empty: plan.tree.computers.is_empty(),
            tree: &plan.tree,
            // With one computer there is nothing to choose.
            devices: if options.len() > 2 {
                options[at].0.clone()
            } else {
                String::new()
            },
            search: &mut search,
            show: self.filter,
        };
        let place = ui.max_rect();
        let seen = view::show(ui, place, tree::list(p, list, room));
        self.session_search = search;
        let names: Vec<_> = options.iter().map(|(name, _)| name.clone()).collect();
        if let Some(at) = view::pick(seen.answer("devices"), &names, Some(at)) {
            self.agents.which = options[at].1.clone();
            ctx.request_repaint();
        }
        self.follow_rows(ui, seen, &plan);
    }

    fn arrange(&mut self, ui: &Ui, wide: bool) -> Rc<Plan> {
        let leads = self.leads().into_iter();
        let leads: HashMap<_, _> = leads.map(|lead| (lead.place, lead.name)).collect();
        let view = View {
            computer: &self.here(),
            front: self.front(),
            rows: &self.sessions,
            tasks: &self.tasks,
            paired: &mut self.paired,
            leads: &leads,
        };
        let wide = wide.then_some((self.session_search.as_str(), self.filter));
        self.agents.arrange(ui, view, wide)
    }

    /// The session whose terminal is on the screen. A Geni session over it
    /// takes its place, unless it only shows a linked one meanwhile.
    fn front(&self) -> Option<Place> {
        if !self.in_view().has_terminal() || self.covered() {
            return None;
        }
        if self.over().is_some() {
            return self.leads_member();
        }
        if self.paired.in_use() {
            let (device, key) = self.paired.front()?;
            return Some(Place::Paired { device, key });
        }
        self.desk.shown().map(Place::Local)
    }

    /// What someone did with the rows and around them.
    fn follow_rows(&mut self, ui: &mut Ui, mut seen: Seen<TreeAction>, plan: &Plan) {
        let ctx = &ui.ctx().clone();
        let leads: Vec<_> = self.leads().into_iter().map(|lead| lead.place).collect();
        let about = About {
            leads: &leads,
            session_tools: self.client.supports_session_tools(),
            rows: &self.sessions,
            tasks: &self.tasks,
            paired: &mut self.paired,
        };
        let next = self.agents.follow(ui, &mut self.client, &seen, plan, about);
        seen.actions.extend(tree::keys(ui, &seen, &plan.tree));
        if next.is_some() || !seen.actions.is_empty() {
            ctx.request_repaint();
        }
        if let Some(next) = next {
            self.go_there(ctx, next);
        }
        for action in seen.actions {
            self.follow_tree(ctx, action, plan);
        }
    }

    fn follow_tree(&mut self, ctx: &Context, action: TreeAction, plan: &Plan) {
        let target = |key: &str| plan.targets.get(key).cloned();
        match action {
            TreeAction::Browse => self.browse_sessions(ctx),
            TreeAction::Usage => self.show_usage(ctx),
            TreeAction::NewSession => {
                let device = self.agents.which.device().filter(|_| self.lists_sessions());
                let spot = Spot {
                    device,
                    ..Spot::default()
                };
                self.go_there(ctx, Destination::New(spot, Kind::Agent));
            }
            TreeAction::Fold(key) => self.agents.fold(&mut self.client, plan, &key),
            TreeAction::Session(key) => {
                if let Some(Target::Session(place)) = target(&key) {
                    self.go_there(ctx, Destination::Session(place));
                }
            }
            TreeAction::Continue(key) => {
                if let Some(Target::Session(Place::Local(id))) = target(&key)
                    && self
                        .sessions
                        .iter()
                        .any(|row| row.id == id && queued_start(row, &self.agents.groups))
                {
                    self.show_place(ctx, Place::Local(id));
                    if self.error.is_none()
                        && self.desk.shown() == Some(id)
                        && let Some(window) = self.desk.window()
                    {
                        window.start(ctx, crate::chat::Go::Here);
                    }
                }
            }
            TreeAction::Device(key) => {
                if let Some(Target::Computer(_)) = target(&key) {
                    self.go_there(ctx, Destination::Computer);
                }
            }
            TreeAction::Folder(key) => {
                if let Some(Target::Group(group)) = target(&key) {
                    let spot = self.agents.spot(&group);
                    // A group that someone made has no folder of its own.
                    if spot.path.is_some() {
                        self.go_there(ctx, Destination::Folders(spot));
                    }
                }
            }
            TreeAction::Terminal(ref key) | TreeAction::Agent(ref key) => {
                let terminal = matches!(action, TreeAction::Terminal(_));
                let kind = if terminal {
                    Kind::Terminal
                } else {
                    Kind::Agent
                };
                if let Some(Target::Group(group)) = target(key) {
                    let spot = self.agents.spot(&group);
                    self.go_there(ctx, Destination::New(spot, kind));
                }
            }
            TreeAction::Line(key) => match target(&key) {
                Some(Target::Ask(device)) => self.paired.ask_again(&device),
                Some(Target::History(device, page)) => self.paired.show_history(&device, page),
                _ => {}
            },
            TreeAction::Profiles => {
                self.settings_jump = Some(SettingsSection::Agents);
                self.show_preferences(ctx);
            }
            TreeAction::Devices => {
                self.device_in_front = None;
                self.turn_to(ctx, Page::Devices);
            }
            TreeAction::Geni => self.toggle_geni(ctx),
            TreeAction::Show(filter) => self.filter = filter,
            TreeAction::ClearSearch => {
                self.session_search.clear();
                ctx.memory_mut(|memory| memory.request_focus(search_id()));
            }
            TreeAction::ShowAll => {
                self.session_search.clear();
                self.filter = Filter::All;
                self.agents.which = Which::All;
            }
            TreeAction::Dismiss => self.agents.dismiss_news(),
            TreeAction::Update => {
                self.settings_jump = Some(SettingsSection::Updates);
                self.show_preferences(ctx);
            }
        }
        ctx.request_repaint();
    }

    fn show_usage(&mut self, ctx: &Context) {
        self.open_settings(ctx, SettingsSection::Usage);
    }

    pub(super) fn go_there(&mut self, ctx: &Context, next: Destination) {
        match next {
            Destination::Session(place) => self.show_place(ctx, place),
            Destination::TakeOver(id) => {
                self.reveal_session(ctx);
                let opened = self.open(id).map(|window| {
                    if let Some(chat) = window.chat() {
                        chat.ask_take_over();
                    }
                });
                self.error = opened.err().map(|error| error.to_string());
            }
            Destination::New(spot, kind) => self.new_session(ctx, spot, kind),
            Destination::Task(picker) => self.quick_task.open_group(picker, &self.setup),
            Destination::PairedTask(target) => self.quick_task.open_paired_group(target),
            Destination::OpenTask(task) => self.go_to_task(ctx, task),
            Destination::Geni(place) => self.make_lead(ctx, place),
            Destination::Partners(session) => self.open_partners(ctx, session),
            Destination::Folders(spot) => self.open_folders(ctx, spot),
            Destination::Link(place) => self.link_task(ctx, place),
            Destination::Unlink(place) => self.manage_task_link(ctx, place),
            Destination::Computer => {
                self.settings_jump = Some(SettingsSection::Devices);
                self.show_preferences(ctx);
            }
        }
        ctx.request_repaint();
    }

    /// The dialogs of the sessions, over everything else.
    pub(super) fn show_session_dialogs(&mut self, ctx: &Context) {
        self.agents
            .show_editor(ctx, &mut self.client, &self.sessions);
        self.show_dialogs(ctx);
        self.show_leading(ctx);
        self.show_partners(ctx);
    }

    /// Shows the terminal of a session. The wide list stays beside it.
    pub(super) fn show_place(&mut self, ctx: &Context, place: Place) {
        self.reveal_session(ctx);
        match place {
            Place::Local(id) => {
                self.error = self.enter(ctx, id).err().map(|error| error.to_string());
            }
            Place::Paired { device, key } => {
                let selection = PairedSelection::of(device, key);
                self.paired.enter(ctx, &mut self.client, selection);
                if self.paired.in_use() {
                    self.suspend_local();
                }
            }
        }
    }
}
