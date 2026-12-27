//! What the phone does after a frame that failed. It counts like the window on
//! a computer, goes back to Today, and keeps what someone wrote. The answer of
//! a computer that nobody could work in counts as lost.
use super::{
    Answer, Phone, ProjectPage, ResumeView, Update, attachment, checks, goals, navigation::Tab,
    onboarding, team,
};
use anyhow::anyhow;
use eframe::egui::Context;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    time::Instant,
};
use togle_native_terminal::mishap::Next;
use togle_session::group_reports::Page;

/// Who waits for the running request. Its answer takes these from the phone
/// one by one, so after a failure they have to come back first.
pub(super) struct Notes {
    geni: Option<u32>,
    asked: Option<String>,
    service: Option<(String, Page)>,
    view: Option<ResumeView>,
    chat: Option<(String, String)>,
    agent_setup: bool,
    meeting: bool,
    background: bool,
    picture: Option<attachment::Attempt>,
    team: Option<team::Flight>,
    checks: Option<checks::Asked>,
    goals: Option<goals::Sent>,
    profiles: Option<String>,
    tasks: Option<(String, bool)>,
    first_use: Option<onboarding::Request>,
    /// The request changed what this phone has on its disk, such as a pairing,
    /// and the answer says what is there now.
    saved: bool,
}

impl Phone {
    pub(super) fn notes(&self, result: &Answer) -> Notes {
        let first_use = self.onboarding.pending;
        Notes {
            geni: self.geni_generation,
            asked: self.asked.clone(),
            service: self.services.request.clone(),
            view: self.view_request.clone(),
            chat: self.chat_request.clone(),
            agent_setup: self.checking_agent_setup,
            meeting: self.changing_meeting,
            background: self.refresh_in_background,
            picture: self.picture_upload.clone(),
            team: self.team.flight.clone(),
            checks: self.checks.flight.clone(),
            goals: self.goals.sent.clone(),
            profiles: self.prefs.profiles.asked.clone(),
            tasks: self.task_feeds.pending.clone(),
            first_use,
            saved: matches!(result, Ok((Update::Status { .. }, _)))
                && first_use != Some(onboarding::Request::Restore),
        }
    }

    /// The phone failed while it worked in an answer. Everyone who waits for it
    /// hears the same as after a lost connection. So nobody waits forever, and
    /// nothing goes out a second time by itself.
    pub(super) fn answer_failed(&mut self, ctx: &Context, notes: Notes) {
        // The next request is on its way already, and has notes of its own.
        if self.pending.is_some() {
            return;
        }
        if notes.saved {
            // The request went well, so nothing says that it failed. The phone
            // reads its disk once more. When it fails at that answer too, it
            // asks no third time by itself.
            self.onboarding.finished(false);
            self.refresh_group();
            return;
        }
        self.geni_generation = notes.geni;
        self.asked = notes.asked;
        self.services.request = notes.service;
        self.view_request = notes.view;
        self.chat_request = notes.chat;
        self.checking_agent_setup = notes.agent_setup;
        self.changing_meeting = notes.meeting;
        self.refresh_in_background = notes.background;
        self.picture_upload = notes.picture;
        self.team.flight = notes.team;
        self.checks.flight = notes.checks;
        self.goals.sent = notes.goals;
        self.prefs.profiles.asked = notes.profiles;
        self.task_feeds.pending = notes.tasks;
        self.onboarding.pending = notes.first_use;
        self.answered(ctx, Err(anyhow!("The device request stopped")));
    }

    /// Whether the app goes on after a frame that failed.
    pub(super) fn goes_on(&mut self, ctx: &Context, in_a_row: u32) -> bool {
        // The frame can have changed a draft without saying so.
        if self.drafts_scope.is_some() {
            self.drafts_changed.get_or_insert_with(Instant::now);
        }
        #[cfg(target_os = "android")]
        self.keyboard.frame_failed();
        match self.mishap.next(in_a_row, Instant::now()) {
            Next::GoOn => {}
            Next::LeavePage => self.leave_failing_page(ctx),
            Next::End => {
                let saved = catch_unwind(AssertUnwindSafe(|| self.checkpoint_drafts()));
                if saved.is_err() {
                    // The phone saves them again when it closes, and a second
                    // failure there would cut everything else short.
                    self.drafts_changed = None;
                }
                return false;
            }
        }
        true
    }

    /// Goes back to Today like someone who taps on it, so every page puts away
    /// what someone wrote there.
    fn leave_failing_page(&mut self, ctx: &Context) {
        let left = catch_unwind(AssertUnwindSafe(|| {
            self.close_settings();
            self.select_tab(ctx, Tab::Project(ProjectPage::Today));
        }));
        if left.is_err() {
            // The way out fails too, so the page goes without it.
            self.account_open = false;
            self.geni.open = false;
            self.terminal_visible = false;
            self.contact = Default::default();
            self.project = Some(ProjectPage::Today);
        }
        self.picture = None;
        self.open_after_chat = None;
        // Nothing leads back to that page by itself.
        self.resume_view = None;
        self.navigation.clear_pending();
        #[cfg(target_os = "android")]
        crate::android_back::forget();
        // It can also have failed at what it does after it was away.
        self.foreground_generation = crate::foreground::generation();
    }
}

/// Writes the place of a failure into the log of the phone, because the app
/// goes on after it. The text of a panic can hold what someone wrote, so that
/// stays out.
#[cfg(target_os = "android")]
pub(super) fn log_places() {
    std::panic::set_hook(Box::new(|panic| {
        if let Some(place) = panic.location() {
            log::error!("Togle failed at {place}");
        }
    }));
}
