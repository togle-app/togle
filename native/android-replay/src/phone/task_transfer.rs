//! Explicit, additive import when the old and new apps have separate sandboxes.
use super::super::{ACCOUNT, PUBLIC, Phone, RELAY, Record, Vault, clipboard, device_scope, now};
use super::{
    ButtonStyle, Density, ExpoTask, PersonalTask, PersonalTasks, SessionLink, Words, button, egui,
    expo_tasks,
};
use std::{collections::BTreeSet, time::Instant};
use togle_native_reach::Account;
use zeroize::Zeroizing;

#[path = "task_transfer_envelope.rs"]
mod envelope;

#[derive(Default)]
pub(super) struct Transfer {
    request: Option<Box<envelope::Request>>,
    review: Option<Review>,
    error: Option<&'static str>,
}

struct Review {
    owner: [String; 2],
    tasks: Vec<PersonalTask>,
    choices: Vec<Choice>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Add,
    WithoutLink,
    Skip,
}

impl Review {
    fn read(
        plain: &[u8],
        personal: &PersonalTasks,
        allowed: &impl Fn(&SessionLink) -> bool,
    ) -> Option<Self> {
        let source: Vec<ExpoTask> = serde_json::from_slice(plain).ok()?;
        if !(1..=1500).contains(&source.len())
            || source.iter().any(|task| {
                task.id.is_empty()
                    || task.id.len() > 128
                    || !task
                        .id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                    || task
                        .session
                        .as_ref()
                        .is_some_and(|s| s.len() > 1024 || s.chars().any(char::is_control))
            })
        {
            return None;
        }
        let tasks = expo_tasks(source)?;
        let choices = Self::classify(&tasks, personal.items(), allowed);
        Some(Self {
            owner: personal.scope.clone(),
            tasks,
            choices,
        })
    }

    fn classify(
        tasks: &[PersonalTask],
        existing: &[PersonalTask],
        allowed: &impl Fn(&SessionLink) -> bool,
    ) -> Vec<Choice> {
        let ids: BTreeSet<_> = existing
            .iter()
            .filter_map(|t| t.expo_id.as_deref())
            .collect();
        let mut links: BTreeSet<_> = existing
            .iter()
            .filter_map(|t| t.link.as_ref())
            .map(|l| (&l.host, &l.session))
            .collect();
        tasks
            .iter()
            .map(|task| {
                if task.expo_id.as_deref().is_some_and(|id| ids.contains(id)) {
                    return Choice::Skip;
                }
                if let Some(link) = &task.link {
                    if !links.insert((&link.host, &link.session)) {
                        return Choice::Skip;
                    }
                    if !allowed(link) {
                        return Choice::WithoutLink;
                    }
                }
                Choice::Add
            })
            .collect()
    }

    fn count(&self) -> usize {
        self.choices.iter().filter(|&&c| c != Choice::Skip).count()
    }

    fn apply(
        &mut self,
        personal: &mut PersonalTasks,
        allowed: &impl Fn(&SessionLink) -> bool,
        save: impl FnOnce(&str) -> bool,
    ) -> Result<(), &'static str> {
        if self.owner != personal.scope {
            return Err("Your account changed. Copy a new transfer request.");
        }
        let checked = Self::classify(&self.tasks, personal.items(), allowed);
        if checked != self.choices {
            self.choices = checked;
            return Err(
                "Your list or session access changed. Review the updated links before importing.",
            );
        }
        let count = self.count();
        if count == 0 {
            return Err("These tasks are already here.");
        }
        if !personal.edit(
            |list| {
                for (task, choice) in self.tasks.iter().zip(&self.choices) {
                    if *choice == Choice::Skip {
                        continue;
                    }
                    let Some(id) = list.next_id.checked_add(1) else {
                        return false;
                    };
                    list.next_id = id;
                    let mut item = task.clone();
                    item.id = id;
                    if *choice == Choice::WithoutLink {
                        item.link = None;
                    }
                    list.items.push(item);
                }
                list.items.rotate_right(count);
                true
            },
            save,
        ) {
            return Err("Could not save the new tasks. Your list is unchanged.");
        }
        Ok(())
    }
}

enum Action {
    Copy,
    Paste,
    Import,
    Cancel,
}

impl Transfer {
    fn show(&self, ui: &mut egui::Ui) -> Option<Action> {
        let d = Density::Touch;
        Words::Heading.show(ui, d, "Import phone tasks");
        if let Some(error) = self.error {
            Words::Problem.show(ui, d, error);
        }
        if let Some(review) = &self.review {
            let count = review.count();
            if count == 0 {
                Words::Body.show(ui, d, "These tasks are already here.");
            } else {
                Words::Body.show(
                    ui,
                    d,
                    "Review your personal tasks. Existing tasks stay unchanged.",
                );
                if review.choices.contains(&Choice::WithoutLink) {
                    Words::Note.show(ui, d, "Unavailable sessions will be left unlinked. To keep those links, cancel and connect the original device first.");
                }
                egui::ScrollArea::vertical()
                    .id_salt("incoming-phone-tasks")
                    .max_height((ui.available_height() - 120.0).max(70.0))
                    .show(ui, |ui| {
                        for (task, choice) in review.tasks.iter().zip(&review.choices) {
                            let status = if task.done { "Done" } else { "Open" };
                            let detail = match choice {
                                Choice::Skip => "Already here".to_owned(),
                                Choice::WithoutLink => format!("{status} · Without session"),
                                Choice::Add if task.link.is_some() => {
                                    format!("{status} · Linked session")
                                }
                                Choice::Add => status.into(),
                            };
                            ui.separator();
                            Words::Body.show(ui, d, &task.title);
                            Words::Note.show(ui, d, detail);
                        }
                    });
                let label = if count == 1 {
                    "Import 1 task".into()
                } else {
                    format!("Import {count} tasks")
                };
                if button(ui, d, &label, ButtonStyle::Primary, true).clicked() {
                    return Some(Action::Import);
                }
            }
        } else if let Some(request) = &self.request {
            Words::Title.show(ui, d, format!("Check code  {}", request.code));
            Words::Body.show(ui, d, "In the previous Togle app, open Tasks, then Task options and Transfer to Togle Native. Check that the codes match before copying.");
            Words::Note.show(
                ui,
                d,
                "Return here within 10 minutes to review the encrypted copy.",
            );
            if button(ui, d, "Paste encrypted tasks", ButtonStyle::Primary, true).clicked() {
                return Some(Action::Paste);
            }
        } else {
            Words::Body.show(ui, d, "Copy your personal tasks from the previous Togle app on this phone. Sign in to the same account in both apps.");
            Words::Note.show(ui, d, "Only a one-time request and an encrypted copy go on the clipboard. You can review the tasks before saving.");
            if button(ui, d, "Copy transfer request", ButtonStyle::Primary, true).clicked() {
                return Some(Action::Copy);
            }
        }
        button(ui, d, "Close", ButtonStyle::Link, true)
            .clicked()
            .then_some(Action::Cancel)
    }
}

fn signed_in(vault: &Vault, personal: &PersonalTasks, time: u64) -> Option<()> {
    let saved = vault.read(Record::Account).ok()??;
    let session = Account::new(ACCOUNT?, PUBLIC?).ok()?.restore(&saved).ok()?;
    let (scope, user) = personal.scope();
    (device_scope(ACCOUNT?, RELAY?) == scope
        && session.user() == user
        && session.access(time).is_some())
    .then_some(())
}

impl Phone {
    pub(in crate::phone) fn show_task_transfer(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(personal) = self.personal_tasks.as_mut() else {
            return false;
        };
        let Some(mut transfer) = personal.transfer.take() else {
            return false;
        };
        let time = now().unwrap_or_default();
        if let Some(request) = &transfer.request {
            if time >= request.until {
                transfer.request = None;
                transfer.error = Some("Request expired. Copy a new one.");
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(request.until - time));
            }
        }
        let action = egui::Frame::new()
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("import-phone-tasks")
                    .show(ui, |ui| transfer.show(ui))
                    .inner
            })
            .inner;
        let Some(action) = action else {
            personal.transfer = Some(transfer);
            return true;
        };
        ui.ctx().request_repaint();
        if matches!(action, Action::Cancel) {
            return true;
        }
        let vault = Vault::new(self.store.clone());
        if signed_in(&vault, personal, time).is_none() {
            personal.error = Some("Sign in to the same account again to import tasks.");
            return true;
        }
        #[cfg(target_os = "android")]
        let board = clipboard::Clipboard(&self.android);
        #[cfg(target_os = "ios")]
        let board = clipboard::Clipboard;
        let allowed = |link: &SessionLink| {
            self.agents
                .report(&link.host, Instant::now())
                .is_some_and(|report| {
                    report
                        .tasks
                        .iter()
                        .any(|row| row.key == link.session && row.can_read)
                })
        };
        transfer.error = None;
        match action {
            Action::Copy => {
                let request = envelope::Request::new(personal.scope(), time);
                if board.copy(&request.text).is_ok() {
                    transfer.request = Some(Box::new(request));
                } else {
                    transfer.error = Some("Could not copy a request. Check clipboard access.");
                }
            }
            Action::Paste => {
                let incoming = board
                    .paste()
                    .ok()
                    .map(Zeroizing::new)
                    .and_then(|text| transfer.request.as_ref()?.open(&text, now().ok()?))
                    .and_then(|plain| Review::read(&plain, personal, &allowed));
                if let Some(review) = incoming {
                    transfer.request = None;
                    transfer.review = Some(review);
                } else {
                    transfer.error = Some(
                        "Could not read this copy. Use Transfer to Togle Native in the previous app and allow pasting here.",
                    );
                }
            }
            Action::Import => {
                if let Some(review) = &mut transfer.review {
                    match review.apply(personal, &allowed, |data| {
                        vault.save(Record::PersonalTasks, data).is_ok()
                    }) {
                        Ok(()) => return true,
                        Err(message) => transfer.error = Some(message),
                    }
                }
            }
            Action::Cancel => return true,
        }
        personal.transfer = Some(transfer);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &[u8] = br#"[
        {"id":"one","title":"First","done":false,"session":"remote:host-a:session:7"},
        {"id":"two","title":"First","done":true},
        {"id":"three","title":"Other","done":false,"session":"remote:host-b:session:7"}
    ]"#;

    fn tasks(owner: &str, stored: Option<&str>) -> PersonalTasks {
        let mut personal = PersonalTasks::new("service".into(), owner.into());
        personal.load(stored);
        personal
    }

    fn allowed(link: &SessionLink) -> bool {
        link.host == "host-a" && link.session == "session:7"
    }

    #[test]
    fn review_is_additive_account_bound_and_idempotent_after_reopening() {
        let mut local = tasks("user", None);
        assert!(local.add_title("Keep", None, |_| true));
        let mut review = Review::read(SOURCE, &local, &allowed).unwrap();
        assert_eq!(review.count(), 3);
        assert_eq!(local.items().len(), 1);
        let mut other = tasks("other", None);
        assert!(review.apply(&mut other, &allowed, |_| panic!()).is_err());
        assert!(review.apply(&mut local, &allowed, |_| false).is_err());
        assert_eq!(local.items().len(), 1);
        let mut saved = String::new();
        review
            .apply(&mut local, &allowed, |text| {
                saved = text.to_owned();
                true
            })
            .unwrap();
        let mut reopened = tasks("user", Some(&saved));
        assert_eq!(reopened.items().len(), 4);
        assert_eq!(reopened.items()[0].title, "First");
        assert!(reopened.items()[0].link.as_ref().is_some_and(allowed));
        assert!(reopened.items()[1].done);
        assert!(reopened.items()[2].link.is_none());
        assert_eq!(reopened.items()[3].title, "Keep");
        assert!(reopened.set_done(2, true, |_| true));
        let mut repeat = Review::read(SOURCE, &reopened, &allowed).unwrap();
        assert_eq!(repeat.count(), 0);
        assert!(repeat.apply(&mut reopened, &allowed, |_| panic!()).is_err());
        assert!(reopened.items()[0].done);
        assert!(tasks("other", Some(&saved)).items().is_empty());
    }

    #[test]
    fn revoked_link_requires_another_review_and_never_reconnects_by_name() {
        let mut local = tasks("user", None);
        let mut review = Review::read(SOURCE, &local, &allowed).unwrap();
        assert!(review.apply(&mut local, &|_| false, |_| panic!()).is_err());
        assert!(local.items().is_empty());
        assert!(review.choices[0] == Choice::WithoutLink);
        review.apply(&mut local, &|_| false, |_| true).unwrap();
        assert!(local.items().iter().all(|task| task.link.is_none()));
    }

    #[test]
    fn already_migrated_expo_ids_and_existing_links_are_skipped() {
        let mut local = tasks("user", None);
        local.import_expo(std::str::from_utf8(SOURCE).unwrap(), |_| true);
        assert_eq!(Review::read(SOURCE, &local, &allowed).unwrap().count(), 0);
        let mut local = tasks("user", None);
        let link = SessionLink {
            host: "host-a".into(),
            session: "session:7".into(),
        };
        assert!(local.link_session("Keep title", link, |_| true));
        assert_eq!(Review::read(SOURCE, &local, &allowed).unwrap().count(), 2);
    }

    #[test]
    fn invalid_exports_never_reach_review() {
        let local = tasks("user", None);
        for text in [
            "[]",
            r#"[{"id":"a","title":"One","done":true},{"id":"a","title":"Two","done":false}]"#,
            r#"[{"id":"a","title":"One","done":true,"session":"local:x"}]"#,
            r#"[{"id":"a","title":" ","done":true}]"#,
            r#"[{"id":"../x","title":"One","done":true}]"#,
        ] {
            assert!(Review::read(text.as_bytes(), &local, &allowed).is_none());
        }
    }

    #[test]
    fn narrow_phone_can_review_and_cancel_before_any_task_is_saved() {
        let ctx = egui::Context::default();
        togle_native_terminal::theme::apply(&ctx);
        let local = tasks("user", None);
        let mut transfer = Transfer::default();
        let draw = |state: &Transfer, label: &str| {
            let frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320., 568.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        egui::Frame::new()
                            .inner_margin(egui::Margin::same(12))
                            .show(ui, |ui| {
                                assert!(state.show(ui).is_none());
                            });
                    });
                },
            );
            for required in [label, "Close"] {
                assert!(
                    frame.shapes.iter().any(|shape| {
                        let egui::Shape::Text(text) = &shape.shape else {
                            return false;
                        };
                        let rect = text.visual_bounding_rect();
                        text.galley.text() == required
                            && rect.left() >= 0.
                            && rect.right() <= 320.
                            && rect.bottom() <= 568.
                    }),
                    "missing {required}"
                );
            }
        };
        draw(&transfer, "Copy transfer request");
        transfer.request = Some(Box::new(envelope::Request::new(
            local.scope(),
            1_700_000_000_000,
        )));
        draw(&transfer, "Paste encrypted tasks");
        transfer.request = None;
        transfer.review = Review::read(SOURCE, &local, &allowed);
        draw(&transfer, "Import 3 tasks");
        assert!(local.items().is_empty());
    }
}
