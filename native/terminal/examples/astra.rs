//! Renders the pages of the design with its own sample data, to compare them
//! with pictures of the design. Usage: astra <folder> [name filter..]
use eframe::egui::{Rect, pos2, vec2};

#[path = "astra/studio.rs"]
mod studio;
use studio::{Shot, Studio};

#[path = "astra/sample.rs"]
mod sample;

#[path = "astra/accounts.rs"]
mod accounts;
#[path = "astra/calendar.rs"]
mod calendar;
#[path = "astra/devices.rs"]
mod devices;
#[path = "astra/frame.rs"]
mod frame;
#[path = "astra/geni.rs"]
mod geni;
#[path = "astra/goals.rs"]
mod goals;
#[path = "astra/inbox.rs"]
mod inbox;
#[path = "astra/live.rs"]
mod live;
#[path = "astra/partners.rs"]
mod partners;
#[path = "astra/plans.rs"]
mod plans;
#[path = "astra/settings.rs"]
mod settings;
#[path = "astra/setup.rs"]
mod setup;
#[path = "astra/shell.rs"]
mod shell;
#[path = "astra/tasks.rs"]
mod tasks;
#[path = "astra/team.rs"]
mod team;
#[path = "astra/today.rs"]
mod today;
#[path = "astra/tree.rs"]
mod tree;
#[path = "astra/welcome.rs"]
mod welcome;

/// A picture of the desktop app at the size of the reference pictures.
pub fn desk(name: &'static str) -> Shot {
    sized(name, [1440., 900.])
}

/// The desktop app in a window of another size.
pub fn sized(name: &'static str, size: [f32; 2]) -> Shot {
    Shot {
        name,
        size,
        scale: 1.,
        phone: false,
    }
}

/// The page beside the sidebar and below the title bar, in such a picture.
pub fn beside([width, height]: [f32; 2]) -> Rect {
    Rect::from_min_max(pos2(246., 46.), pos2(width, height))
}

/// The page of a narrow window, between the title bar and the navigation.
pub fn below([width, height]: [f32; 2]) -> Rect {
    Rect::from_min_max(pos2(0., 46.), pos2(width, height - 63.))
}

pub fn phone(name: &'static str) -> Shot {
    Shot {
        name,
        size: [390., 844.],
        scale: 1.,
        phone: true,
    }
}

/// The page above the navigation of the phone. The design leaves one line
/// free above it.
pub fn above() -> Rect {
    Rect::from_min_size(pos2(0., 1.), vec2(390., 780.))
}

/// A phone that is long enough for a whole page.
pub fn tall_phone(name: &'static str) -> Shot {
    Shot {
        size: [390., 1700.],
        ..phone(name)
    }
}

pub fn above_tall() -> Rect {
    Rect::from_min_size(pos2(0., 1.), vec2(390., 1636.))
}

fn main() {
    let studio = Studio::from_args();
    accounts::draw(&studio);
    calendar::draw(&studio);
    devices::draw(&studio);
    frame::draw(&studio);
    geni::draw(&studio);
    goals::draw(&studio);
    inbox::draw(&studio);
    live::draw(&studio);
    partners::draw(&studio);
    plans::draw(&studio);
    settings::draw(&studio);
    setup::draw(&studio);
    shell::draw(&studio);
    tasks::draw(&studio);
    team::draw(&studio);
    today::draw(&studio);
    tree::draw(&studio);
    welcome::draw(&studio);
}
