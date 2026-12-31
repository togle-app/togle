//! How the window shares its width between the sidebar, the page and Geni.
use super::Tab;
use crate::view::clamp;
use egui::Key;

/// The sidebar with nothing but icons.
pub const ICONS: f32 = 62.;
/// The least width that has room for names.
pub const NAMES: f32 = 200.;
/// The width until someone changes it.
pub const USUAL: f32 = 246.;
pub const MOST: f32 = 440.;

/// What a page keeps beside the sidebar and Geni, with one column or two.
const ONE_COLUMN: f32 = 540.;
const TWO_COLUMNS: f32 = 650.;
/// The window that shows the names without being asked, with one column or
/// two.
const ONE_COLUMN_NAMES: f32 = 920.;
const TWO_COLUMNS_NAMES: f32 = 1170.;
/// What is left of the window at least when Geni is as wide as it can be.
const BESIDE_PANEL: f32 = 752.;
const PANEL_LEAST: f32 = 322.;
const PANEL_MOST: f32 = 565.;
/// In a smaller window the panel of Geni lies over the page. The page of the
/// tasks can share a window that is a little smaller than this.
const BESIDE: f32 = 1080.;

/// What the layout of the window follows from.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    /// The width of the whole window.
    pub width: f32,
    /// What Geni takes beside the page. It is 0 when Geni is closed or lies
    /// over the page.
    pub geni: f32,
    pub page: Tab,
    /// The list of all sessions is open beside the terminal.
    pub list: bool,
    /// The width that someone gave the sidebar.
    pub chosen: Option<f32>,
}

/// The widths that follow from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sides {
    pub sidebar: f32,
    /// How wide someone can make the sidebar here. Below [`NAMES`] it can't
    /// be changed.
    pub limit: f32,
    /// The list of all sessions beside the terminal.
    pub list: f32,
}

/// What the window allows the panel of Geni beside a page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Panel {
    /// It lies over the page instead of beside it.
    pub over: bool,
    /// The widest that it can be beside the page.
    pub widest: f32,
}

impl Room {
    /// Whether the page has one column. Today, Devices and a terminal on its
    /// own do, and so take less than a page with a list.
    fn one_column(&self) -> bool {
        match self.page {
            Tab::Today | Tab::Devices => true,
            Tab::Sessions => !self.list,
            Tab::Tasks | Tab::Inbox | Tab::Calendar | Tab::Teams => false,
        }
    }

    /// What the page keeps.
    fn least(&self) -> f32 {
        if self.one_column() {
            ONE_COLUMN
        } else {
            TWO_COLUMNS
        }
    }

    /// Whether the window is too small to show names without being asked. It
    /// does not follow from Geni, so the sidebar keeps its form while the
    /// panel opens or someone drags its edge.
    fn slim(&self) -> bool {
        let names = if self.one_column() {
            ONE_COLUMN_NAMES
        } else {
            TWO_COLUMNS_NAMES
        };
        self.width < names
    }

    pub fn panel(&self) -> Panel {
        let beside = match self.page {
            Tab::Tasks => self.least() + ICONS + PANEL_LEAST,
            _ => BESIDE,
        };
        let sidebar = if self.slim() || self.chosen == Some(ICONS) {
            ICONS
        } else {
            NAMES
        };
        let keeps = BESIDE_PANEL.max(self.least() + sidebar);
        Panel {
            over: self.width < beside,
            widest: PANEL_MOST.min(PANEL_LEAST.max(self.width - keeps)),
        }
    }

    pub fn sides(&self) -> Sides {
        let remain = self.width - self.geni;
        let usual = if self.slim() { ICONS } else { USUAL };
        let limit = MOST.min(remain - self.least());
        let sidebar = if self.list {
            ICONS
        } else {
            sidebar_width(self.chosen.unwrap_or(usual), limit)
        };
        Sides {
            sidebar,
            limit,
            list: self.list_width(remain - sidebar),
        }
    }

    fn list_width(&self, page: f32) -> f32 {
        let part = self.width / 100.;
        let width = if page < 863. {
            clamp(254., 29. * part, 298.)
        } else if self.width >= 1780. {
            370.
        } else {
            clamp(276., 23. * part, 336.)
        };
        if self.geni > 0. {
            width.min(314.)
        } else {
            width
        }
    }
}

/// The width of the sidebar that is nearest to this one.
pub fn sidebar_width(width: f32, limit: f32) -> f32 {
    if limit < NAMES || width < 131. {
        return ICONS;
    }
    width.round().min(limit).clamp(NAMES, MOST)
}

/// The width that someone chose in an earlier window. Anything else than a
/// width that the sidebar can have counts as none.
pub fn saved(text: &str) -> Option<f32> {
    let width = text.trim().parse::<f32>().ok()?;
    (width == sidebar_width(width, MOST)).then_some(width)
}

/// What a key makes of the sidebar while its edge has the focus.
pub fn by_key(key: Key, now: f32, limit: f32) -> Option<f32> {
    let width = match key {
        Key::Home => ICONS,
        Key::End => limit,
        Key::ArrowLeft if now <= NAMES => ICONS,
        Key::ArrowLeft => (now - 16.).max(NAMES),
        Key::ArrowRight if now <= ICONS => NAMES,
        Key::ArrowRight => now + 16.,
        _ => return None,
    };
    Some(sidebar_width(width, limit))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(width: f32, page: Tab) -> Room {
        Room {
            width,
            geni: 0.,
            page,
            list: false,
            chosen: None,
        }
    }

    #[test]
    fn a_small_window_shows_only_icons_until_someone_chooses_a_width() {
        let width = |room: Room| room.sides().sidebar;
        assert_eq!(width(room(1440., Tab::Tasks)), USUAL);
        assert_eq!(width(room(1170., Tab::Tasks)), USUAL);
        assert_eq!(width(room(1169., Tab::Tasks)), ICONS);
        assert_eq!(width(room(1169., Tab::Today)), USUAL);
        assert_eq!(width(room(920., Tab::Devices)), USUAL);
        assert_eq!(width(room(919., Tab::Sessions)), ICONS);
        let chosen = |chosen, wide| Room {
            chosen: Some(chosen),
            ..room(wide, Tab::Tasks)
        };
        assert_eq!(width(chosen(230., 1000.)), 230.);
        assert_eq!(width(chosen(400., 1000.)), 350., "the page keeps its room");
        assert_eq!(
            width(chosen(230., 840.)),
            ICONS,
            "there is no room for names"
        );
        assert_eq!(width(chosen(ICONS, 1440.)), ICONS);
        // A page with one column leaves the sidebar more.
        let today = Room {
            page: Tab::Today,
            ..chosen(400., 900.)
        };
        assert_eq!(width(today), 360.);
    }

    #[test]
    fn geni_beside_the_page_takes_room_from_the_sidebar() {
        let beside = |width, geni, page| Room {
            geni,
            ..room(width, page)
        };
        // The page keeps one column or two beside both of them.
        assert_eq!(beside(1440., 377., Tab::Today).sides().sidebar, USUAL);
        assert_eq!(beside(1440., 565., Tab::Today).sides().limit, 335.);
        assert_eq!(beside(1440., 565., Tab::Inbox).sides().sidebar, 225.);
        assert_eq!(beside(1170., 322., Tab::Inbox).sides().sidebar, ICONS);
        // The panel does not change the sidebar's form while it is dragged.
        for geni in [322., 377., 428.] {
            assert_eq!(
                beside(1170., geni, Tab::Today).sides().sidebar,
                USUAL.min(630. - geni)
            );
        }
    }

    #[test]
    fn the_window_sets_how_wide_geni_can_be() {
        let panel = |width, page, list, chosen| {
            Room {
                width,
                geni: 0.,
                page,
                list,
                chosen,
            }
            .panel()
        };
        let widest = |width, page| panel(width, page, false, None).widest;
        assert_eq!(widest(1900., Tab::Today), 565.);
        assert_eq!(widest(1280., Tab::Today), 528.);
        // Two columns beside names leave the panel less.
        assert_eq!(widest(1280., Tab::Tasks), 430.);
        assert_eq!(panel(1280., Tab::Tasks, false, Some(ICONS)).widest, 528.);
        assert_eq!(panel(1280., Tab::Sessions, true, None).widest, 430.);
        assert_eq!(panel(1280., Tab::Sessions, false, None).widest, 528.);
        assert_eq!(widest(1100., Tab::Tasks), 348.);
        assert_eq!(widest(1034., Tab::Tasks), 322.);
        let over = |width, page| panel(width, page, false, None).over;
        assert!(!over(1080., Tab::Today) && over(1079., Tab::Today));
        assert!(!over(1034., Tab::Tasks) && over(1033., Tab::Tasks));
        assert!(over(1034., Tab::Inbox));
    }

    #[test]
    fn the_list_beside_the_terminal_takes_the_place_of_the_names() {
        let list = |width, geni| Room {
            list: true,
            geni,
            ..room(width, Tab::Sessions)
        };
        let wide = list(1440., 0.).sides();
        assert_eq!((wide.sidebar, wide.list.round()), (ICONS, 331.));
        assert_eq!(list(1440., 377.).sides().list, 314.);
        assert_eq!(list(900., 0.).sides().list, 261.);
        assert_eq!(list(1780., 0.).sides().list, 370.);
    }

    #[test]
    fn dragging_below_the_names_leaves_the_icons() {
        assert_eq!(sidebar_width(130.9, MOST), ICONS);
        assert_eq!(sidebar_width(131., MOST), NAMES);
        assert_eq!(sidebar_width(300.4, MOST), 300.);
        assert_eq!(sidebar_width(900., MOST), MOST);
        assert_eq!(sidebar_width(900., 330.), 330.);
        assert_eq!(sidebar_width(400., 199.), ICONS);
    }

    #[test]
    fn keys_move_the_edge_in_steps() {
        let press = |key, now| by_key(key, now, 330.).unwrap();
        assert_eq!(press(Key::ArrowLeft, 246.), 230.);
        assert_eq!(press(Key::ArrowLeft, 206.), NAMES);
        assert_eq!(press(Key::ArrowLeft, NAMES), ICONS);
        assert_eq!(press(Key::ArrowRight, ICONS), NAMES);
        assert_eq!(press(Key::ArrowRight, 320.), 330.);
        assert_eq!(press(Key::Home, 246.), ICONS);
        assert_eq!(press(Key::End, 246.), 330.);
        assert_eq!(by_key(Key::A, 246., 330.), None);
    }

    #[test]
    fn only_a_width_that_the_sidebar_can_have_is_remembered() {
        assert_eq!(saved("246"), Some(246.));
        assert_eq!(saved(" 62 "), Some(ICONS));
        for text in ["", "140", "199", "441", "246.5", "NaN", "inf", "wide"] {
            assert_eq!(saved(text), None, "{text}");
        }
    }
}
