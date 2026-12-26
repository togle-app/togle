//! Render a verified target from the desktop host after an AI reply.
//! The model's words cannot choose a destination or grant access.
use super::{
    Client, Destination, Geni, Pending, assistant,
    dialogs::{Kind, Skill},
};
use assistant::{Known, OpenPage};
use togle_session::geni_workspace::{
    Answer, Target,
    commands::{Page, PreferenceRequest, preference},
};

impl Geni {
    pub(super) fn workspace_result(
        &mut self,
        client: &mut Client,
        pending: Pending,
        answer: Answer,
    ) -> Option<Destination> {
        let prompt = pending.message;
        let target = self.messages.workspace_answer(
            assistant::display_input(prompt.trim()).to_owned(),
            answer,
            pending.model,
        )?;
        if !pending.navigate || !self.open || !self.draft.is_empty() {
            return None;
        }
        self.open_target(client, target, &prompt)
    }

    /// `request` is what the person typed or the shortcut they chose. An
    /// answer opens a page only when both name the same thing.
    pub(super) fn open_target(
        &mut self,
        client: &mut Client,
        target: Target,
        request: &str,
    ) -> Option<Destination> {
        if OpenPage::of(&target).is_some_and(|page| !self.renew(page)) {
            return None;
        }
        match target {
            Target::Updates(filter) => {
                self.open = true;
                self.answer_here("Show agent updates".into(), Known::Updates(filter));
            }
            Target::Goal(title) => return Some(Destination::PlanGoal(title)),
            Target::Checks(interval) => {
                if client.supports_geni_checks() {
                    self.checks.open(interval)
                } else {
                    self.prompt_error =
                        Some("Update Togle on this computer to use automatic tasks.".into())
                }
            }
            Target::Settings => return Some(Destination::Assistant),
            Target::Preferences if self.remembers() => {
                let Some(PreferenceRequest::Teach(text)) = preference(request) else {
                    return Some(Destination::Remembered);
                };
                self.review_preference(client, text.to_owned());
            }
            Target::Preferences => {
                self.prompt_error = Some(
                    "Geni keeps no preferences on this computer. Choose another one to review them."
                        .into(),
                );
                self.keep_words(request);
            }
            Target::Models if self.chooses_model() => {
                self.show_models();
                return Some(Destination::AiConnection);
            }
            Target::Models => {
                self.prompt_error = Some("Chat models are unavailable on this connection.".into());
            }
            Target::Skills | Target::CreateSkill if !self.skills.available() => {
                self.prompt_error = Some("Skills are unavailable on this connection.".into());
            }
            Target::Skills => return Some(Destination::Skills),
            Target::CreateSkill => {
                self.skills.refresh();
                self.open_dialog(Kind::Skill(Skill::new(String::new())));
            }
            Target::Profiles => return Some(Destination::Profiles),
            Target::Service(service) => {
                if togle_session::geni_workspace::commands::service_setup(request) == Some(service)
                {
                    if !client.supports_service_agents() {
                        return Some(Destination::Service(service));
                    }
                    self.service_setup.open(service, request);
                }
            }
            Target::ServerSetup => {
                if togle_session::geni_workspace::commands::vps_setup(request) {
                    self.service_setup.guide();
                }
            }
            Target::Page(page) => {
                if !page.matches_schedule(request) {
                    self.prompt_error =
                        Some("The schedule draft did not match your request.".into());
                    return None;
                }
                return Some(match page {
                    Page::Agents => Destination::Agents,
                    Page::Tasks => Destination::Tasks,
                    Page::Scheduled => Destination::Scheduled,
                    Page::ScheduleTask(text) => Destination::ScheduleTask(text),
                    Page::Inbox => Destination::Inbox,
                    Page::Meetings => Destination::Meetings,
                });
            }
        }
        None
    }
}
