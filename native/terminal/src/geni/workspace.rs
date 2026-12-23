//! Render a verified target from the desktop host after an AI reply.
//! The model's words cannot choose a destination or grant access.
use super::{Client, Destination, Geni, Pending, assistant};
use assistant::OpenPage;
use togle_session::geni_workspace::{Answer, Target, commands::Page};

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
                if self.goals.available() {
                    self.goals.updates(&filter);
                    self.goal_request(client);
                } else {
                    self.prompt_error =
                        Some("Update the desktop host to browse agent updates.".into())
                }
            }
            Target::Goal(title) => {
                if self.goals.available() {
                    self.goals.open(&title);
                    self.goal_request(client);
                } else {
                    self.prompt_error = Some("Update the desktop host to use goals.".into())
                }
            }
            Target::Checks(interval) => {
                if client.supports_geni_checks() {
                    self.checks.open(interval)
                } else {
                    self.prompt_error = Some("Update the desktop host to use To-do checks.".into())
                }
            }
            Target::Settings | Target::Preferences => {
                if let Err(reason) = self.assistant.open_requested(&target, request) {
                    self.prompt_error = Some(reason.into());
                    if self.draft.is_empty() {
                        self.draft.text = request.to_owned();
                    }
                } else {
                    self.memory_request(client)
                }
            }
            Target::Models => {
                if self.models.open() {
                    self.model_request(client)
                } else {
                    self.prompt_error =
                        Some("Chat models are unavailable on this connection.".into())
                }
            }
            Target::Skills | Target::CreateSkill => {
                if self.skills.open_requested(target == Target::CreateSkill) {
                    self.skill_request(client)
                } else {
                    self.prompt_error = Some("Skills are unavailable on this connection.".into())
                }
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
