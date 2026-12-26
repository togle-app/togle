//! New session on the phone. The dialog is the one that the computers show for
//! each other. This sends what it asks over the connection of the phone.
use super::{Operation, Phone};
use eframe::egui::Context;
use std::time::{Duration, Instant};
pub(super) use togle_native_terminal::new_session::NewSession;
use togle_native_terminal::new_session::{Around, Asker, Done};
use togle_session::DeviceAgentResult as Answer;

impl Phone {
    /// Opens the sheet for a new session on this computer.
    pub(super) fn start_session(&mut self, host: String) {
        self.project = None;
        self.new_session = Some(NewSession::on(host));
    }

    /// Asks the computer of the sheet what it needs next. Call it before the
    /// pages ask for anything, so that they don't take the connection first.
    pub(super) fn follow_new_session(&mut self) {
        let Some(sheet) = &mut self.new_session else {
            return;
        };
        if self.pending.is_some() {
            let host = sheet.host().to_owned();
            if sheet.asks() {
                self.needs_connection(&host);
            }
            return;
        }
        // Its answer would be here. The app was away meanwhile.
        sheet.failed(None);
        if let Some(ask) = sheet.next(Instant::now()) {
            let host = sheet.host().to_owned();
            self.run_quietly(Operation::Agent(host, ask));
        }
    }

    /// Takes what the computer answered to the sheet.
    pub(super) fn answer_new_session(&mut self, host: &str, answer: Answer) {
        let started = match &mut self.new_session {
            Some(sheet) if sheet.host() == host => sheet.answered(answer),
            // Someone closed it. A session that started is in the list.
            _ => return,
        };
        let Some(key) = started else { return };
        self.new_session = None;
        if self.resume_view.is_none() {
            self.agents.started(host, key);
            self.run(Operation::Sessions(host.to_owned()));
        }
    }

    pub(super) fn fail_new_session(&mut self, host: Option<&str>, problem: String) {
        if let Some(sheet) = &mut self.new_session
            && Some(sheet.host()) == host
        {
            sheet.failed(Some(problem));
        }
    }

    pub(super) fn show_new_session(&mut self, ctx: &Context) {
        let Some(sheet) = &mut self.new_session else {
            return;
        };
        ctx.request_repaint_after(Duration::from_millis(250));
        let now = Instant::now();
        let host = sheet.host().to_owned();
        let mut others = self.agents.starting(now);
        others.retain(|(id, _)| *id != host);
        let names: Vec<_> = others.iter().map(|(_, name)| name.clone()).collect();
        let around = Around {
            computer: self.agents.host(&host).name,
            server: self.agents.is_server(&host),
            asker: Asker::Phone,
            others: &names,
            geni: self.team.starts_on(Some(&host)),
            closed: self.agents.closed(&host, now),
            taken: &self.agents.titles(&host),
        };
        match sheet.show(ctx, &around) {
            // The phone shows the profiles in the sheet itself.
            None | Some(Done::Profiles) => {}
            Some(Done::Closed) => self.new_session = None,
            Some(Done::Geni) => {
                self.new_session = None;
                self.team.start();
            }
            Some(Done::Computer(index)) => {
                let other = others.get(index);
                self.new_session = other.map(|(id, _)| sheet.moved(id.clone()));
            }
        }
    }
}
