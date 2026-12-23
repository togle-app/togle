//! A local, preview-first copy from the earlier Togle Dev workspace.
use super::{Action, Client, Reply};
use eframe::egui::Ui;
use togle_native_terminal::ui::{
    Density,
    page::{SmallStyle, Words, small_button},
};

#[derive(Default)]
pub(super) struct PreviousTasks {
    review: Option<String>,
    status: Option<String>,
    error: Option<String>,
}

fn summary(new: usize, existing: usize, linked: usize, missing: usize, applied: bool) -> String {
    let tasks = if new == 1 { "task" } else { "tasks" };
    let mut status = match (new, existing, applied) {
        (0, 0, _) => "There are no earlier tasks to copy.".to_owned(),
        (0, _, _) => "These tasks are already here.".to_owned(),
        (_, _, true) => format!("Copied {new} {tasks} to Tasks."),
        _ => format!("{new} {tasks} ready to copy."),
    };
    if existing > 0 && new > 0 {
        status.push_str(&format!(" {existing} already here."));
    }
    if linked > 0 {
        let noun = if linked == 1 {
            "agent link"
        } else {
            "agent links"
        };
        status.push_str(&format!(" {linked} matching {noun}."));
    }
    if missing > 0 {
        let noun = if missing == 1 {
            "task needs"
        } else {
            "tasks need"
        };
        status.push_str(&format!(" {missing} {noun} an agent linked by hand."));
    }
    status
}

impl PreviousTasks {
    pub(super) fn show(&mut self, ui: &mut Ui, client: &mut Client) -> bool {
        let density = Density::Desktop;
        ui.heading("Earlier Togle Dev tasks");
        Words::Note.show(ui, density,
            "Copy tasks and matching agent links from this computer. The original list stays unchanged.");
        if let Some(status) = &self.status {
            Words::Body.show(ui, density, status);
        }
        if let Some(error) = &self.error {
            Words::Problem.show(ui, density, error);
        }
        let confirming = self.review.is_some();
        let label = if confirming {
            "Copy tasks"
        } else {
            "Review tasks"
        };
        let mut request = false;
        ui.horizontal_wrapped(|ui| {
            request = small_button(ui, density, label, SmallStyle::Plain, true).clicked();
            if confirming && small_button(ui, density, "Cancel", SmallStyle::Quiet, true).clicked()
            {
                *self = Self::default();
            }
        });
        if !request {
            return false;
        }
        let review = self.review.take();
        *self = Self::default();
        match client.call(Action::PreviousTasks { review }) {
            Ok(Reply::PreviousTasks {
                new,
                existing,
                linked,
                missing,
                review,
                applied,
            }) => {
                self.status = Some(summary(new, existing, linked, missing, applied));
                self.review = (!applied && new > 0).then_some(review);
                return applied;
            }
            Ok(Reply::Error(error)) => self.error = Some(error),
            _ => self.error = Some("Could not check the earlier tasks. Try again.".into()),
        }
        false
    }
}

#[test]
fn review_distinguishes_new_tasks_duplicates_and_missing_agents() {
    assert_eq!(summary(0, 1, 0, 0, false), "These tasks are already here.");
    let text = summary(2, 1, 1, 1, false);
    assert!(text.contains("2 tasks ready") && text.contains("1 already here"));
    assert!(text.contains("1 matching agent link.") && text.contains("1 task needs"));
    assert!(summary(1, 0, 0, 0, true).starts_with("Copied 1 task"));
}
