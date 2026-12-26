//! The settings: a dialog over the page that was open. Each page has a file
//! of its own, which lists what the page shows and does what someone asks for.
use super::{Launcher, Page, SettingsSection, refresh::Errand};
use crate::plans::Feature;
use eframe::egui::Context;
use togle_native_terminal::{
    pages::settings::{self as kit, Act, Frame, Place, Section},
    view,
};

mod account;
mod assistant;
#[cfg(test)]
mod bench;
mod control;
mod devices;
mod general;
mod keys;
mod terminal;
mod together;
mod tools;
mod updates;
mod usage;
mod voice;

#[cfg(test)]
pub(super) use bench::{Bench, Frame as BenchFrame};

impl From<SettingsSection> for Section {
    fn from(section: SettingsSection) -> Self {
        match section {
            SettingsSection::General => Self::General,
            SettingsSection::Connection => Self::Account,
            SettingsSection::Tools => Self::Tools,
            SettingsSection::Devices => Self::Devices,
            SettingsSection::Geni => Self::Geni,
            SettingsSection::Agents => Self::Profiles,
            SettingsSection::Terminals => Self::Terminal,
            SettingsSection::Usage => Self::Usage,
            SettingsSection::Voice => Self::Voice,
            SettingsSection::Keys => Self::Keys,
            SettingsSection::Updates => Self::Updates,
        }
    }
}

/// What the settings know while the window is open.
#[derive(Default)]
pub(super) struct Settings {
    pub(super) place: Place,
    /// They show, also while a page of Geni lies over them.
    pub(super) open: bool,
    /// The details that open with the next page.
    reveal: Option<&'static str>,
    pub(super) general: general::General,
    terminal: terminal::Terminal,
    together: together::Together,
    pub(super) control: control::GeniControl,
    pub(super) assistant: assistant::Assistant,
    usage: usage::UsagePage,
    tools: tools::ToolsPage,
    /// A new account that the host still saves, and whether Geni uses it.
    adds: Option<(Errand, bool)>,
}

/// Shows a page. Says what someone pressed on it, and whether the settings
/// should close.
pub(super) fn show<K: Clone>(
    ctx: &Context,
    place: &mut Place,
    page: kit::Page<'_, K>,
) -> (Vec<K>, bool) {
    let frame = Frame {
        narrow: view::narrow(ctx),
        ..Frame::default()
    };
    let (mut pressed, mut close) = (Vec::new(), false);
    for act in kit::show(ctx, place, frame, page) {
        match act {
            Act::Press(press) => pressed.push(press),
            Act::Close => close = true,
            Act::Open(_) | Act::List | Act::Turn(_) => {}
        }
    }
    (pressed, close)
}

impl Launcher {
    /// Opens a page of the settings over the page in view.
    pub(super) fn open_settings(&mut self, ctx: &Context, section: SettingsSection) {
        self.geni.reveal_destination(ctx);
        self.settings_jump = Some(section);
        self.page = Page::AiConnection;
        ctx.request_repaint();
    }

    /// Opens the page of the devices with this one in front, a paired
    /// computer or a phone. Nothing is this computer.
    pub(super) fn open_device_settings(&mut self, ctx: &Context, device: Option<String>) {
        self.devices.choose(device);
        self.open_settings(ctx, SettingsSection::Devices);
    }

    /// Opens the form that adds a phone or another computer. An account that
    /// the relay connects no devices for reads what that needs instead.
    pub(super) fn add_device(&mut self, ctx: &Context) {
        self.follow_access();
        if self.devices.needs_access() {
            return self.offer(Some(Feature::RemoteAccess));
        }
        self.devices.start_adding();
        self.open_settings(ctx, SettingsSection::Devices);
    }

    /// The dialog. The page behind it is drawn already.
    pub(super) fn show_settings(&mut self, ctx: &Context) {
        if !std::mem::replace(&mut self.settings.open, true) {
            self.settings.place = Place::new(Section::General, true);
            self.settings.tools = tools::ToolsPage::default();
            self.settings.adds = None;
        }
        if let Some(section) = self.settings_jump.take() {
            self.settings.place.open(section.into());
        }
        if let Some(details) = self.settings.reveal.take() {
            self.settings.place.unfold(details);
        }
        self.settle_accounts(ctx);
        let close = match self.settings.place.section(view::narrow(ctx)) {
            None => show::<()>(ctx, &mut self.settings.place, Vec::new()).1,
            Some(Section::General) => self.show_general(ctx),
            Some(Section::Account) => self.show_account(ctx),
            Some(Section::Tools) => self.show_tools(ctx),
            Some(Section::Devices) => self.show_device_settings(ctx),
            Some(Section::Geni) => self.show_assistant(ctx),
            Some(Section::Terminal) => self.show_terminal_settings(ctx),
            Some(Section::Profiles) => self.show_profiles(ctx),
            Some(Section::Usage) => self.show_usage_settings(ctx),
            Some(Section::Voice) => self.show_voice_settings(ctx),
            Some(Section::Keys) => self.show_keys(ctx),
            Some(Section::Updates) => self.show_updates(ctx),
        };
        if close {
            self.leave_settings();
        }
    }
}
