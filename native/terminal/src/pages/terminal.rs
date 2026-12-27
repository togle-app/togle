//! What stands around the terminal of a session on a phone: the strip with all
//! its terminals above the screen, and one line below it. The keys take the
//! place of that line while someone types.
pub mod desk;

use super::team::Slot;
use crate::{
    theme::Palette,
    ui::{AgentMark, SessionStatus, Symbol},
    view::*,
};
use egui::{Align, Color32, WidgetType};
use taffy::prelude::AlignItems;

/// The height of the strip, with the lines above and below it.
pub const STRIP: f32 = 37.;
/// The height of the line below the screen, and of the keys in its place.
pub const FOOT: f32 = 42.;
/// The room for what stands beside the keys.
pub const BESIDE_KEYS: f32 = 2. * TOOL + END;
/// The width of an icon that a finger presses, and where the row ends.
const TOOL: f32 = 38.;
const END: f32 = 3.;

/// One terminal in the strip.
pub struct Tab {
    /// Stays the same while the others come and go.
    pub key: String,
    pub name: String,
    /// The agent in it. A shell has none.
    pub mark: Option<AgentMark>,
    pub selected: bool,
    /// Scrolls into view now.
    pub reveals: bool,
    pub closes: bool,
}

pub struct Strip {
    pub tabs: Vec<Tab>,
    /// Another shell can open.
    pub adds: bool,
    /// Shells can open and close at the moment.
    pub works: bool,
    /// There is a screen to look for words in.
    pub finds: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StripPress {
    Choose(usize),
    Close(usize),
    Add,
    /// The search opens, or closes again.
    Find,
}

/// `.terminaltool`
pub fn strip<'a>(p: &'static Palette, strip: Strip) -> El<'a, StripPress> {
    let works = strip.works;
    let tabs = strip.tabs.into_iter().enumerate();
    let tabs = tabs.map(|(index, one)| tab(p, index, one, works));
    let tabs = row()
        .gap(0.)
        .align(AlignItems::STRETCH)
        .h(STRIP - 2.)
        .grow()
        .id("terminal-tabs")
        .scrolls(Scroll {
            sideways: true,
            overlay: true,
            ..Scroll::default()
        })
        .kids(tabs);
    let add = strip.adds.then(|| {
        let add = tool(p, Symbol::Plus, "New shell tab", StripPress::Add);
        add.min_h(STRIP - 2.).disabled(!works)
    });
    let find = tool(p, Symbol::Search, "Find in terminal", StripPress::Find);
    let find = find.min_h(STRIP - 2.).disabled(!strip.finds);
    row()
        .id("terminal-strip")
        .h(STRIP)
        .fixed()
        .gap(2.)
        .fill(p.list)
        .border_t(1., p.line)
        .border_b(1., p.line)
        .kid(tabs)
        .maybe(add)
        .kid(find)
}

/// `.termtab`
fn tab<'a>(p: &'static Palette, index: usize, tab: Tab, works: bool) -> El<'a, StripPress> {
    let ink = if tab.selected { p.ink } else { p.muted };
    let part = || {
        press(p).radius(0.).ink(ink).hover(move |skin| {
            skin.fill(Color32::TRANSPARENT).ink(p.ink);
        })
    };
    let mark = match tab.mark {
        Some(mark) => tool_mark(p, mark, 14.),
        None => icon(Symbol::Terminal, 14.),
    };
    let choose = part()
        .pad((0., 5.))
        .px(11.5)
        .nowrap()
        .kid(mark)
        .kid(text(tab.name.clone()).max_w(140.).ellipsis())
        .role(WidgetType::SelectableLabel)
        .selected(tab.selected)
        .label(tab.name.clone())
        .on(StripPress::Choose(index));
    let close = tab.closes.then(|| {
        // It gets more room than the design has, so that a finger finds it.
        part()
            .pad((0., 7.))
            .kid(icon(Symbol::SmallX, 13.))
            .label(format!("Close {}", tab.name))
            .disabled(!works)
            .on(StripPress::Close(index))
    });
    row()
        .fixed()
        .gap(0.)
        .align(AlignItems::STRETCH)
        .pad((0., 3.))
        .border_r(1., p.line)
        .when(tab.selected, |el| {
            el.fill(p.raised).inset(0., 2., 0., p.violet)
        })
        .when(tab.reveals, |el| el.reveal(Some(Align::Center)))
        .id(tab.key)
        .kid(choose)
        .maybe(close)
}

/// How the terminal and its agent are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Connection {
    Opens,
    Offline,
    Live {
        state: SessionStatus,
        /// More exact words than the name of the state.
        says: Option<String>,
        /// Nobody can type in it from here.
        reads: bool,
    },
}

impl Connection {
    /// An agent that rests says only that its terminal is there.
    fn words(&self) -> &str {
        match self {
            Self::Opens => "Connecting…",
            Self::Offline => "Offline",
            Self::Live {
                says: Some(words), ..
            } => words,
            Self::Live { state, reads, .. } => match state {
                SessionStatus::Ready | SessionStatus::Idle if *reads => "Read only",
                SessionStatus::Ready | SessionStatus::Idle => "Connected",
                SessionStatus::Failed => "Failed",
                other => other.heading(),
            },
        }
    }

    fn color(&self, p: &Palette) -> Color32 {
        let Self::Live { state, reads, .. } = self else {
            return p.faint;
        };
        match state {
            SessionStatus::Waiting => p.warn,
            SessionStatus::Failed => p.bad,
            SessionStatus::Working => p.accent,
            SessionStatus::Watching => p.muted,
            SessionStatus::Ready | SessionStatus::Idle if !reads => p.ok,
            _ => p.faint,
        }
    }
}

/// What the line offers on its right side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tools {
    /// Someone marks words, and whether there are some yet.
    Marks(bool),
    All {
        /// It leads to the conversation of the agent.
        chat: bool,
        /// There is something on the screen to mark.
        marks: bool,
        /// The marked words are in the clipboard since a moment ago.
        copied: bool,
        /// Keys can go to the program, and whether they reach it now.
        types: Option<bool>,
    },
}

pub struct Foot<'a> {
    pub connection: Connection,
    /// YOLO, which the phone draws itself, and its width.
    pub control: Option<(f32, Slot<'a>)>,
    pub tools: Tools,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FootPress {
    Chat,
    Mark,
    Copy,
    Cancel,
    Paste,
    /// Opens the keyboard.
    Type,
    /// Closes it.
    Rest,
}

/// `.termfoot` in a page of this width. The design has the connection, YOLO
/// and the keyboard in it. The rest is what a phone needs besides.
pub fn foot<'a>(p: &'static Palette, foot: Foot<'a>, width: f32) -> El<'a, FootPress> {
    let line = row()
        .id("terminal-foot")
        .h(FOOT)
        .fixed()
        .gap(6.)
        .pad((0., END, 0., 9.))
        .px(11.5)
        .nowrap()
        .ink(p.muted)
        .fill(p.list)
        .border_t(1., p.line);
    let link = |words: &str, ink| {
        press(p)
            .px(12.)
            .weight(580)
            .ink(ink)
            .no_shrink()
            .nowrap()
            .min_h(FOOT - 6.)
            .pad((0., 8.))
            .kid(text(words))
    };
    let (chat, marks, copied, types) = match foot.tools {
        Tools::All {
            chat,
            marks,
            copied,
            types,
        } => (chat, marks, copied, types),
        Tools::Marks(some) => {
            let copy = link("Copy", p.accent).disabled(!some);
            return line
                .kid(text("Drag over the words").ellipsis().min_w(0.))
                .kid(space())
                .kid(copy.on(FootPress::Copy))
                .kid(link("Cancel", p.muted).on(FootPress::Cancel));
        }
    };
    let small = |el: El<'a, FootPress>| el.when(width < 350., |el| el.w(32.));
    let mark = if copied {
        tool(p, Symbol::Check, "Copied", FootPress::Mark).ink(p.accent)
    } else {
        tool(p, Symbol::Select, "Select", FootPress::Mark)
    };
    let keys = types.map(|works| {
        [
            tool(p, Symbol::Paste, "Paste", FootPress::Paste),
            tool(p, Symbol::Keyboard, "Open keyboard", FootPress::Type),
        ]
        .map(|el| small(el).disabled(!works))
    });
    let tools = row()
        .fixed()
        .gap(0.)
        .kid(small(mark).disabled(!marks))
        .kids(keys.into_iter().flatten());
    let dot = block().square(6.).fixed().radius(3.);
    line.kid(dot.fill(foot.connection.color(p)))
        .kid(text(foot.connection.words()).ellipsis().min_w(0.))
        .maybe(
            foot.control
                .map(|(width, add)| widget(add).w(width).h(32.).fixed()),
        )
        .kid(space())
        .maybe(chat.then(|| link("Chat", p.accent).on(FootPress::Chat)))
        .kid(tools)
}

/// What stands beside the keys: Paste, and the way back to the line.
pub fn beside_keys<'a>(p: &'static Palette) -> El<'a, FootPress> {
    let line = row().id("beside-keys").gap(0.).pad((0., END, 0., 0.));
    line.kids([
        tool(p, Symbol::Paste, "Paste", FootPress::Paste),
        tool(p, Symbol::Chevron, "Stop typing", FootPress::Rest),
    ])
}

fn tool<'a, A>(p: &'static Palette, symbol: Symbol, label: &str, press: A) -> El<'a, A> {
    btn_icon(p, Look::Plain, symbol, 17., label)
        .w(TOOL)
        .min_h(FOOT - 4.)
        .pad(0.)
        .on(press)
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::ui::{BarTone, bar_button, bar_button_width};
    use egui::{CentralPanel, Context, Frame, Pos2, RawInput, Rect, Ui, accesskit::Node, vec2};
    use togle_session::Provider;

    /// Everything that a phone of this width shows of a page.
    fn drawn<A>(width: f32, page: impl Fn(&Ui, &'static Palette) -> El<'static, A>) -> Vec<Node> {
        let ctx = Context::default();
        ctx.enable_accesskit();
        crate::theme::register_fonts(&ctx);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 800.))),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                let page = page(ui, crate::theme::palette(ui.visuals()));
                show_flow(ui, page);
            });
        });
        let update = output.platform_output.accesskit_update.expect("a tree");
        update.nodes.into_iter().map(|(_, node)| node).collect()
    }

    fn find<'a>(nodes: &'a [Node], name: &str) -> Option<&'a Node> {
        let mut nodes = nodes.iter();
        nodes.find(|node| node.label() == Some(name) || node.value() == Some(name))
    }

    /// These stand beside each other on a page of this width, in this order.
    #[track_caller]
    fn in_a_row(nodes: &[Node], width: f32, names: &[&str]) {
        let place = |name: &&str| {
            let node = find(nodes, name).and_then(Node::bounds);
            node.unwrap_or_else(|| panic!("{name} at {width}"))
        };
        let row: Vec<_> = names.iter().map(place).collect();
        for (before, after) in row.iter().zip(&row[1..]) {
            assert!(before.x1 <= after.x0 + 0.5, "{width}: {names:?} {row:?}");
        }
        let last = row.last().unwrap();
        assert!(last.x1 <= f64::from(width) + 0.5, "{width}: {row:?}");
    }

    fn shells(count: usize, works: bool) -> Strip {
        let agent = Tab {
            key: "agent".to_owned(),
            name: "Claude Code".to_owned(),
            mark: Some(Provider::Claude.into()),
            selected: true,
            reveals: false,
            closes: false,
        };
        let shell = |index: usize| Tab {
            key: format!("shell {index}"),
            name: format!("Terminal {}", index + 2),
            mark: None,
            selected: false,
            reveals: false,
            closes: true,
        };
        Strip {
            tabs: std::iter::once(agent)
                .chain((0..count).map(shell))
                .collect(),
            adds: true,
            works,
            finds: true,
        }
    }

    #[test]
    fn a_strip_keeps_the_button_for_a_new_shell_beside_any_number_of_tabs() {
        for (width, count) in [(320., 0), (360., 1), (390., 2), (390., 7)] {
            let nodes = drawn(width, |_, p| strip(p, shells(count, true)));
            let row = ["Claude Code", "New shell tab", "Find in terminal"];
            in_a_row(&nodes, width, &row);
            if count == 1 {
                let row = ["Claude Code", "Terminal 2", "Close Terminal 2"];
                in_a_row(&nodes, width, &row);
            }
            let add = find(&nodes, "New shell tab").unwrap().bounds().unwrap();
            assert!(add.y1 <= f64::from(STRIP), "{add:?}");
        }
    }

    #[test]
    fn no_shell_opens_or_closes_while_the_computer_is_away() {
        let nodes = drawn(390., |_, p| strip(p, shells(1, false)));
        assert!(!find(&nodes, "Terminal 2").unwrap().is_disabled());
        for name in ["Close Terminal 2", "New shell tab"] {
            assert!(find(&nodes, name).unwrap().is_disabled(), "{name}");
        }
    }

    fn line(ui: &Ui, state: SessionStatus, tools: Tools) -> Foot<'static> {
        let yolo = |ui: &mut Ui| {
            bar_button(ui, "YOLO off", BarTone::Plain, true);
        };
        Foot {
            connection: Connection::Live {
                state,
                says: None,
                reads: false,
            },
            control: Some((bar_button_width(ui, "YOLO off"), Box::new(yolo))),
            tools,
        }
    }

    #[test]
    fn the_line_below_the_terminal_fits_on_a_phone() {
        let all = Tools::All {
            chat: true,
            marks: true,
            copied: false,
            types: Some(true),
        };
        for width in [320., 360., 390., 412., 820.] {
            for state in [
                SessionStatus::Waiting,
                SessionStatus::Failed,
                SessionStatus::Working,
                SessionStatus::Watching,
                SessionStatus::Ready,
                SessionStatus::Idle,
                SessionStatus::Stopped,
                SessionStatus::Offline,
            ] {
                let nodes = drawn(width, |ui, p| foot(p, line(ui, state, all), width));
                let live = Connection::Live {
                    state,
                    says: None,
                    reads: false,
                };
                let row = [
                    live.words(),
                    "YOLO off",
                    "Chat",
                    "Select",
                    "Paste",
                    "Open keyboard",
                ];
                in_a_row(&nodes, width, &row);
                let words = find(&nodes, row[0]).unwrap().bounds().unwrap();
                assert!(words.width() >= 24., "{width}: {state:?} {words:?}");
            }
            let marks = |some| {
                drawn(width, |ui, p| {
                    let line = line(ui, SessionStatus::Idle, Tools::Marks(some));
                    foot(p, line, width)
                })
            };
            let nodes = marks(false);
            in_a_row(&nodes, width, &["Drag over the words", "Copy", "Cancel"]);
            assert!(find(&nodes, "Copy").unwrap().is_disabled());
            assert!(find(&nodes, "YOLO off").is_none());
            assert!(!find(&marks(true), "Copy").unwrap().is_disabled());
        }
    }

    #[test]
    fn someone_who_only_reads_a_terminal_gets_nothing_that_types() {
        let tools = Tools::All {
            chat: false,
            marks: true,
            copied: true,
            types: None,
        };
        let page = |ui: &Ui, p| foot(p, line(ui, SessionStatus::Idle, tools), 390.);
        let nodes = drawn(390., page);
        assert!(find(&nodes, "Copied").is_some());
        for name in ["Chat", "Paste", "Open keyboard"] {
            assert!(find(&nodes, name).is_none(), "{name}");
        }
    }

    #[test]
    fn the_line_names_what_needs_someone_and_else_the_connection() {
        let live = |state, says: Option<&str>, reads| {
            let says = says.map(str::to_owned);
            let connection = Connection::Live { state, says, reads };
            connection.words().to_owned()
        };
        assert_eq!(live(SessionStatus::Idle, None, false), "Connected");
        assert_eq!(live(SessionStatus::Ready, None, false), "Connected");
        assert_eq!(live(SessionStatus::Idle, None, true), "Read only");
        assert_eq!(live(SessionStatus::Working, None, true), "Working");
        assert_eq!(live(SessionStatus::Waiting, None, false), "Waiting for you");
        assert_eq!(live(SessionStatus::Watching, None, false), "Waiting");
        let says = Some("Signed out");
        assert_eq!(live(SessionStatus::Failed, says, false), "Signed out");
        assert_eq!(Connection::Offline.words(), "Offline");
    }
}
