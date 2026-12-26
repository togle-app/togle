//! A phone shortcut is a user navigation request. It uses the selected
//! desktop's fresh session report and cannot grant access to a project.
use super::super::{DeviceTasks, Phone, ProjectPage, navigation::Tab, task_list};
use super::{DeviceGeniScope, Page, Panel};
use eframe::egui;

/// A page that opens once its computer reported the current access. A change
/// to the words in the composer cancels it.
pub(super) struct PendingPage {
    scope: DeviceGeniScope,
    page: Page,
    draft: String,
}

fn allowed(page: Page, report: &DeviceTasks) -> bool {
    match page {
        Page::Agents => true,
        Page::Tasks | Page::Scheduled | Page::ScheduleTask(_) => report.project_tasks,
        Page::Inbox => report.project_inbox,
        Page::Meetings => report.project_calendar,
    }
}

impl Panel {
    pub(super) fn await_page(&mut self, scope: DeviceGeniScope, page: Page) {
        self.pending_page = Some(PendingPage {
            scope,
            page,
            draft: self.draft.text.clone(),
        });
    }

    /// The page that may open now.
    pub(super) fn wanted_page(&self) -> Option<&Page> {
        let wanted = self.pending_page.as_ref()?;
        let current = self.open
            && self.verified
            && !self.draft.needs_review()
            && self.draft.text == wanted.draft
            && self.live_scope.as_ref() == Some(&wanted.scope);
        current.then_some(&wanted.page)
    }

    fn requested(&self, host: &str, page: &Page) -> bool {
        self.chosen.as_deref() == Some(host) && self.wanted_page() == Some(page)
    }
}

impl Phone {
    /// What lies below Ask Geni and over it.
    pub(in super::super) fn around_geni(&self, ctx: &egui::Context) -> super::Around {
        let task = task_list::current_review(ctx, self.personal_tasks.as_ref());
        super::Around {
            private: self.project == Some(ProjectPage::Tasks)
                && matches!(task, Some(task_list::Review::Personal(_))),
            decisions: self.shows_decisions(),
        }
    }

    pub(in super::super) fn open_geni_page(
        &mut self,
        ctx: &egui::Context,
        host: String,
        page: Page,
        report: DeviceTasks,
    ) {
        if !self.geni.requested(&host, &page) {
            return;
        }
        self.geni.pending_page = None;
        let Some((_, name)) = self.devices.iter().find(|(id, _)| id == &host) else {
            self.geni.failed();
            return;
        };
        let name = &name.clone();
        self.sessions_received(&host, report.clone());
        // Opening a group view reads each current grant directly on this
        // phone. The computer running Geni never receives a sibling's data.
        let grouped = matches!(page, Page::Inbox | Page::Meetings | Page::ScheduleTask(_));
        // These views fetch fresh permissions from each member themselves.
        // A draft carries only the phone user's input until confirmed.
        if !grouped && !allowed(page.clone(), &report) {
            self.geni.error=Some("The selected computer isn’t sharing that page. Check this phone’s access there under Settings → Devices & access.".into());
            return;
        }
        let tab = match page {
            Page::Agents => Tab::Agents,
            Page::Meetings => Tab::Project(ProjectPage::Meetings),
            Page::Inbox => Tab::Project(ProjectPage::Inbox),
            Page::Tasks | Page::Scheduled | Page::ScheduleTask(_) => {
                let tab = if page != Page::Tasks {
                    task_list::Tab::Scheduled
                } else {
                    task_list::Tab::All
                };
                if !task_list::open_shared_tab(ctx, self.personal_tasks.as_ref(), tab, &host, name)
                {
                    self.geni.error = Some(
                        "You have an edit in Tasks. Finish or cancel it before switching lists."
                            .into(),
                    );
                    return;
                }
                if let Page::ScheduleTask(prompt) = &page {
                    task_list::schedule_task(
                        ctx,
                        self.personal_tasks.as_ref(),
                        &host,
                        name,
                        prompt,
                    );
                }
                Tab::Project(ProjectPage::Tasks)
            }
        };
        if !grouped {
            self.select_device(host, report);
        }
        self.geni.error = None;
        self.select_tab(ctx, tab);
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_is_bound_to_the_chosen_desktop_and_current_text() {
        let mut panel = Panel {
            open: true,
            verified: true,
            chosen: Some("one".into()),
            live_scope: Some(togle_session::DeviceGeniScope {
                grant: "a".into(),
                connection: "b".into(),
            }),
            ..Default::default()
        };
        use togle_session::geni_workspace::Target;
        panel.open_requested(
            panel.live_scope.clone().unwrap(),
            Target::Page(Page::Agents),
            "/agents",
        );
        assert!(!panel.requested("two", &Page::Agents));
        assert!(!panel.requested("one", &Page::Meetings));
        assert!(panel.requested("one", &Page::Agents));
        panel.open_requested(
            panel.live_scope.clone().unwrap(),
            Target::Page(Page::ScheduleTask("QA report".into())),
            "/schedule-agent QA report",
        );
        assert!(panel.requested("one", &Page::ScheduleTask("QA report".into())));
        assert!(!panel.requested("one", &Page::ScheduleTask("another".into())));
        assert!(!panel.requested("two", &Page::ScheduleTask("QA report".into())));
        panel.draft.text = "new draft".into();
        assert!(panel.wanted_page().is_none());
        panel.draft.text.clear();
        assert!(panel.wanted_page().is_some());
        panel.suspend();
        assert!(panel.wanted_page().is_none());
    }

    #[test]
    fn a_shortcut_opens_its_page_and_keeps_the_words_already_typed() {
        use togle_session::geni_workspace::Target;
        let scope = DeviceGeniScope {
            grant: "a".into(),
            connection: "b".into(),
        };
        let mut panel = Panel {
            open: true,
            verified: true,
            chosen: Some("one".into()),
            live_scope: Some(scope.clone()),
            ..Default::default()
        };
        panel.draft.text = "Half a thought".into();
        // An answer never moves the page away from words typed since then.
        let target = Target::Page(Page::Tasks);
        panel.open_requested(scope.clone(), target.clone(), "/tasks");
        assert!(panel.wanted_page().is_none());
        panel.open_target(scope.clone(), target.clone(), "/tasks");
        assert!(panel.requested("one", &Page::Tasks));
        assert_eq!(panel.draft.text, "Half a thought");
        panel.draft.text.push('!');
        assert!(panel.wanted_page().is_none());
        panel.draft.text.pop();
        panel.live_scope.as_mut().unwrap().grant.push('1');
        assert!(panel.wanted_page().is_none());
        panel.live_scope = Some(scope.clone());
        panel.draft.connection_changed();
        assert!(panel.wanted_page().is_none());
        panel.open_target(scope, target, "/tasks");
        panel.close();
        assert!(panel.pending_page.is_none());
    }

    #[test]
    fn shortcuts_do_not_expand_page_permissions() {
        let mut report: DeviceTasks =
            serde_json::from_value(serde_json::json!({"tasks":[]})).unwrap();
        assert!(allowed(Page::Agents, &report));
        assert!(!allowed(Page::Tasks, &report));
        report.project_tasks = true;
        assert!(allowed(Page::Scheduled, &report));
        assert!(!allowed(Page::Meetings, &report));
        assert!(!allowed(Page::Inbox, &report));
    }
}
