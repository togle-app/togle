//! The line with an agent's figures, over its terminal and its Chat.
use super::{Chat, Provider, Session, provider};
use eframe::egui::Ui;
use std::time::{SystemTime, UNIX_EPOCH};
use togle_native_terminal::ui::usage_line;
use togle_session::Usage;

/// What a conversation said last. It stays while the window connects again.
#[derive(Default)]
pub(super) struct Figures {
    /// This agent reports figures. Its line is there before the first ones, so
    /// the terminal below never changes its size for them.
    expected: bool,
    usage: Usage,
}

impl Figures {
    pub fn follow(&mut self, session: &Session, view: Option<&Chat>) {
        let reports = !matches!(provider(session), Provider::Hermes | Provider::Antigravity);
        self.expected = reports && session.background_job.is_none();
        if let Some(view) = view {
            self.usage.clone_from(&view.usage);
        }
    }

    pub fn model(&self) -> Option<String> {
        let label = self.usage.model.as_ref()?.line();
        (!label.is_empty()).then_some(label)
    }

    pub fn show(&self, ui: &mut Ui) {
        // An old Hermes conversation can still have some.
        let some = self.usage.context.is_some() || self.usage.session_tokens.is_some();
        if self.expected || some {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            usage_line(ui, &self.usage, now.map_or(0, |now| now.as_secs()));
            ui.add_space(5.);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{CentralPanel, Context, RawInput};
    use togle_session::{AgentProfile, ContextUsage, agent_work::AgentModel};

    fn height(figures: &Figures) -> f32 {
        let mut height = 0.;
        let ctx = Context::default();
        togle_native_terminal::theme::apply(&ctx);
        let _ = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let top = ui.cursor().top();
                figures.show(ui);
                height = ui.cursor().top() - top;
            });
        });
        height
    }

    #[test]
    fn the_line_is_there_before_the_figures_and_stays_while_it_connects_again() {
        let mut session = super::super::tests::session();
        let mut view = super::super::tests::working(Vec::new());
        view.usage.session_tokens = Some(405_123_456);
        view.usage.model = Some(AgentModel {
            model: "claude-opus-5-6".into(),
            effort: Some("max".into()),
            fast: false,
        });
        for agent in [Provider::Codex, Provider::Claude] {
            session.cli = Some(AgentProfile {
                provider: agent,
                id: "test".into(),
                name: "Test".into(),
            });
            let mut figures = Figures::default();
            figures.follow(&session, None);
            let before = height(&figures);
            assert!(before > 18.);
            figures.follow(&session, Some(&view));
            figures.follow(&session, None);
            assert_eq!(figures.usage.session_tokens, Some(405_123_456));
            assert_eq!(figures.model().unwrap(), "Opus 5.6 · max");
            assert_eq!(height(&figures), before);
        }
    }

    #[test]
    fn hermes_and_a_scheduled_run_have_a_line_only_with_figures() {
        let mut scheduled = super::super::tests::session();
        scheduled.background_job = Some(7);
        let mut hermes = super::super::tests::session();
        hermes.cli.as_mut().unwrap().provider = Provider::Hermes;
        let mut view = super::super::tests::working(Vec::new());
        for session in [&scheduled, &hermes] {
            view.usage.context = None;
            let mut figures = Figures::default();
            figures.follow(session, Some(&view));
            assert_eq!(height(&figures), 0.);
            view.usage.context = Some(ContextUsage {
                used: 5,
                capacity: 9,
                cost: None,
            });
            figures.follow(session, Some(&view));
            assert!(height(&figures) > 18.);
        }
    }
}
