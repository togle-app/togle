//! The account agent of a check on this computer. No list of sessions has it,
//! so the window keeps the rows of the ones that it opened beside them, and
//! takes it off Sessions again once the person leaves it.

use super::{Launcher, Page, refresh};
use crate::session_header::Heading;
use anyhow::Result;
use eframe::egui::Context;
use std::time::Duration;
use togle_session::{Action, Reply, Session, account_agents::Row};

const EVERY: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct AccountAgents {
    rows: Vec<Row>,
    read: refresh::Watch,
    pub(super) front: Option<Front>,
}

/// The account agent that this window has in front.
pub(super) struct Front {
    pub session: u64,
    /// The number of its check.
    pub job: u64,
    /// "Personal · Email"
    pub check: String,
    pub calendar: bool,
    /// Where the person was when they opened it.
    pub page: Page,
    /// Ask Geni was open over that page.
    pub panel: bool,
    /// What Sessions had in front.
    before: Option<u64>,
}

impl AccountAgents {
    pub(super) fn row(&self, session: u64) -> Option<&Row> {
        self.rows.iter().find(|row| row.session.id == session)
    }

    /// The header of this session, when it is an account agent.
    pub(super) fn heading(&self, session: u64) -> Option<Heading> {
        let front = self
            .front
            .as_ref()
            .filter(|front| front.session == session)?;
        let row = &self.row(session)?.session;
        let heading = Heading::local(row, &Default::default(), &Default::default());
        Some(heading.called(&front.check))
    }
}

impl Launcher {
    /// The sessions of the window with the account agents that it opened.
    pub(super) fn with_account_agents(&self, sessions: &[Session]) -> Vec<Session> {
        let own = self.account_agents.rows.iter().map(|row| &row.session);
        sessions.iter().chain(own).cloned().collect()
    }

    /// Keeps their rows current, and takes the one in front off Sessions once
    /// the person is elsewhere.
    pub(super) fn follow_account_agents(&mut self, ctx: &Context) {
        if self.account_agents.rows.is_empty() {
            return;
        }
        let elsewhere = self.page != Page::Agents || self.paired.in_use();
        let shown = self.desk.shown();
        let front = self.account_agents.front.as_ref();
        if front.is_some_and(|front| elsewhere || shown != Some(front.session)) {
            self.leave_account_agent();
        }
        let reply = self
            .account_agents
            .read
            .read(&mut self.client, EVERY, || Action::AccountAgents);
        if let Some(Ok(Reply::AccountAgents(rows))) = reply {
            self.account_agents.rows = rows;
            let all = self.with_account_agents(&self.sessions);
            self.desk.follow(&all);
        }
        ctx.request_repaint_after(EVERY);
    }

    /// Puts the terminal of an account agent on the page of the agents.
    pub(super) fn show_account_agent(
        &mut self,
        ctx: &Context,
        row: Row,
        check: String,
        calendar: bool,
        (page, panel): (Page, bool),
    ) -> Result<()> {
        let (session, job) = (row.session.id, row.job);
        self.show_agents();
        self.paired.show_local();
        let shown = self.desk.shown();
        let before = match &self.account_agents.front {
            Some(front) if shown == Some(front.session) => front.before,
            _ => shown,
        };
        let rows = &mut self.account_agents.rows;
        rows.retain(|old| old.session.id != session && old.job != job);
        rows.push(row);
        self.account_agents.read.known();
        let all = self.with_account_agents(&self.sessions);
        let window = self.desk.open(&all, session)?;
        window.follow_shells(&all);
        window.enter(ctx, false);
        self.account_agents.front = Some(Front {
            session,
            job,
            check,
            calendar,
            page,
            panel,
            before,
        });
        Ok(())
    }

    /// Sessions gets back what it had in front.
    pub(super) fn leave_account_agent(&mut self) {
        let Some(front) = self.account_agents.front.take() else {
            return;
        };
        if self.desk.shown() != Some(front.session) {
            return;
        }
        let known = |id: &u64| self.sessions.iter().any(|row| row.id == *id);
        let before = front.before.filter(known);
        if before.is_none_or(|id| self.desk.open(&self.sessions, id).is_err()) {
            self.desk.put_back();
        }
    }
}
