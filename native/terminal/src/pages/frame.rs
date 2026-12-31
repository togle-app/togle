//! The window around every page: its title bar, the navigation beside the page
//! or below it, and Jump to.
use crate::ui::Symbol;

mod bar;
mod jump;
mod mark;
mod room;
mod side;
pub use bar::{Bar, Call, Controls, Microphone, bar, bar_height, bar_with_voice, controls_above};
pub use jump::{Found, Jump, JumpAction, find, jump};
pub use room::{ICONS, Panel, Room, Sides, saved};
pub use side::{Edge, Person, Side, divider, sidebar, strip, strip_height};

/// The places of the window, in the order of their keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    Today,
    Tasks,
    Sessions,
    Inbox,
    Calendar,
    Devices,
    Teams,
}

impl Tab {
    pub const ALL: [Self; 7] = [
        Self::Today,
        Self::Tasks,
        Self::Sessions,
        Self::Inbox,
        Self::Calendar,
        Self::Devices,
        Self::Teams,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::Tasks => "Tasks",
            Self::Sessions => "Sessions",
            Self::Inbox => "Inbox",
            Self::Calendar => "Calendar",
            Self::Devices => "Devices",
            Self::Teams => "Teams",
        }
    }

    pub const fn symbol(self) -> Symbol {
        match self {
            Self::Today => Symbol::Sun,
            Self::Tasks => Symbol::Tasks,
            Self::Sessions => Symbol::Terminal,
            Self::Inbox => Symbol::Inbox,
            Self::Calendar => Symbol::Calendar2,
            Self::Devices => Symbol::Both,
            Self::Teams => Symbol::Hash,
        }
    }

    /// The number that opens it together with Alt.
    pub const fn number(self) -> usize {
        self as usize + 1
    }

    /// What the navigation lists. The sessions have a tree of their own, and
    /// a narrow window opens the computers from Today.
    pub fn listed(narrow: bool) -> impl Iterator<Item = Self> {
        Self::ALL
            .into_iter()
            .filter(move |tab| *tab != Self::Sessions && !(narrow && *tab == Self::Devices))
    }
}

/// What someone did in the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameAction {
    Jump,
    Geni,
    StopMicrophone,
    Minimize,
    /// Fills the screen, or goes back to the size before.
    Size,
    Close,
    Go(Tab),
    Settings,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neither_navigation_lists_the_sessions_a_second_time() {
        use Tab::{Calendar, Devices, Inbox, Tasks, Teams, Today};
        let wide: Vec<_> = Tab::listed(false).collect();
        assert_eq!(wide, [Today, Tasks, Inbox, Calendar, Devices, Teams]);
        let narrow: Vec<_> = Tab::listed(true).collect();
        assert_eq!(narrow, [Today, Tasks, Inbox, Calendar, Teams]);
        assert_eq!(Teams.number(), 7);
        assert_eq!(Devices.number(), 6);
    }
}
