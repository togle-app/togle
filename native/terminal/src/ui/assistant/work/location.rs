//! Resolve the live master on the owning host when the user presses Open.
//! A label or stale session number can never choose a terminal.
use super::{GoalTarget, Work, valid_ticket};
use crate::ui::assistant::SessionLocation;
use std::time::{Duration, Instant};
use togle_session::goals::{CHANGED, GoalCommand, GoalResult};

pub(super) struct Opening {
    page: u64,
    target: GoalTarget,
    request: GoalCommand,
    issued: bool,
    after: Instant,
}

impl Work {
    pub(super) fn cancel_opening(&mut self) {
        self.opening = None;
        self.location = None;
    }

    pub fn locate(&mut self, target: GoalTarget) {
        let Some(open) = self.pages.last() else {
            return;
        };
        if self.opening.is_none() && !self.writing() {
            self.opening = Some(Opening {
                page: open.id,
                request: GoalCommand::Open {
                    target: target.clone(),
                    at: None,
                },
                target,
                issued: false,
                after: Instant::now(),
            });
        }
    }

    pub fn location_request(&mut self) -> Option<GoalCommand> {
        let opening = self.opening.as_mut()?;
        if opening.issued || opening.after > Instant::now() {
            return None;
        }
        opening.issued = true;
        Some(opening.request.clone())
    }

    /// Identify a reply to this explicit tap independently of goal edits.
    pub fn locating(&self, request: &GoalCommand) -> bool {
        self.opening
            .as_ref()
            .is_some_and(|o| o.issued && o.request == *request)
    }

    pub fn located(&mut self, request: &GoalCommand, result: Result<GoalResult, String>) {
        let Some(opening) = self
            .opening
            .as_mut()
            .filter(|o| o.issued && o.request == *request)
        else {
            return;
        };
        let warning = match result {
            Ok(GoalResult::Checking { ticket }) if valid_ticket(&ticket) => {
                opening.request = GoalCommand::Resolve { ticket };
                opening.issued = false;
                opening.after = Instant::now() + Duration::from_millis(300);
                return;
            }
            Ok(GoalResult::Located {
                target,
                process,
                terminal,
            }) if opening.target == target => {
                self.location = Some(SessionLocation {
                    host: target.host,
                    session: target.session,
                    terminal,
                    process,
                });
                self.opening = None;
                return;
            }
            Err(problem) => problem,
            _ => CHANGED.into(),
        };
        let page = opening.page;
        self.opening = None;
        if let Some(open) = self.page(page) {
            open.problem = Some(warning);
        }
    }

    pub fn take_location(&mut self) -> Option<SessionLocation> {
        self.location.take()
    }
}
