//! Explicit, additive import when the old and new apps have separate sandboxes.
use super::super::{
    ACCOUNT, PUBLIC, Phone, RELAY, Record, Vault, clipboard, device_scope, now, services,
};
use super::{ExpoTask, PersonalTask, PersonalTasks, SessionLink, egui, expo_tasks};
use std::{collections::BTreeSet, path::Path, time::Instant};
use togle_native_reach::Account;
use togle_native_terminal::{
    pages::{route::warning, tree::form::Fields},
    view::{self, *},
};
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Copy,
    Paste,
    Import,
    Cancel,
}

impl Transfer {
    fn dialog(&self, form: Fields) -> Dialog<'static, Action> {
        let p = form.p;
        let mut rows = form
            .rows()
            .maybe(self.error.map(|error| warning(p, error).m(0.)));
        let mut footer = vec![btn(p, Look::Plain, "Cancel").on(Action::Cancel)];
        let mut next = |words: &str, action| {
            footer.push(btn(p, Look::Primary, words).on(action));
        };
        if let Some(review) = &self.review {
            match review.count() {
                0 => rows = rows.kid(para("These tasks are already here.")),
                count => {
                    let unlinked = "Unavailable sessions will be left unlinked. To keep those links, cancel and connect the original device first.";
                    let loses = review.choices.contains(&Choice::WithoutLink);
                    rows = rows
                        .kid(para(
                            "Review your personal tasks. Existing tasks stay unchanged.",
                        ))
                        .kid_if(loses, || small(p, unlinked))
                        .kid(review.list(form));
                    let words = match count {
                        1 => "Import 1 task".to_owned(),
                        _ => format!("Import {count} tasks"),
                    };
                    next(&words, Action::Import);
                }
            }
        } else if let Some(request) = &self.request {
            rows = rows.kids([
                h2(p, format!("Check code  {}", request.code)).px(17.),
                para("In the previous Togle app, open Tasks, then Task options and Transfer to Togle Native. Check that the codes match before copying."),
                small(p, "Return here within 10 minutes to review the encrypted copy."),
            ]);
            next("Paste encrypted tasks", Action::Paste);
        } else {
            rows = rows.kids([
                para("Copy your personal tasks from the previous Togle app on this phone. Sign in to the same account in both apps."),
                small(p, "Only a one-time request and an encrypted copy go on the clipboard. You can review the tasks before saving."),
            ]);
            next("Copy transfer request", Action::Copy);
        }
        Dialog {
            title: "Import phone tasks".to_owned(),
            width: 478.,
            body: rows,
            footer,
            close: Action::Cancel,
        }
    }
}

impl Review {
    /// Every task of the copy, and what happens to it.
    fn list(&self, form: Fields) -> El<'static, Action> {
        let p = form.p;
        let row = |(task, choice): (&PersonalTask, &Choice)| {
            let status = if task.done { "Done" } else { "Open" };
            let detail = match choice {
                Choice::Skip => "Already here".to_owned(),
                Choice::WithoutLink => format!("{status} · Without session"),
                Choice::Add if task.link.is_some() => format!("{status} · Linked session"),
                Choice::Add => status.to_owned(),
            };
            col()
                .gap(2.)
                .pad((10., 0.))
                .border_t(1., p.line)
                .kids([text(&task.title).ink(p.ink), small(p, detail)])
        };
        block().kids(self.tasks.iter().zip(&self.choices).map(row))
    }
}

fn signed_in(store: &Path, personal: &PersonalTasks, time: u64) -> Option<()> {
    let vault = services::vault(store).ok()?;
    let saved = vault.read(Record::Account).ok()??;
    let session = Account::new(ACCOUNT?, PUBLIC?).ok()?.restore(&saved).ok()?;
    let (scope, user) = personal.scope();
    (device_scope(ACCOUNT?, RELAY?) == scope
        && session.user() == user
        && session.access(time).is_some())
    .then_some(())
}

impl Phone {
    /// The import of tasks from the previous app, over the list.
    pub(in crate::phone) fn show_task_transfer(&mut self, ctx: &egui::Context) {
        let Some(personal) = self.personal_tasks.as_mut() else {
            return;
        };
        let Some(transfer) = &mut personal.transfer else {
            return;
        };
        let time = now().unwrap_or_default();
        if let Some(request) = &transfer.request {
            if time >= request.until {
                transfer.request = None;
                transfer.error = Some("Request expired. Copy a new one.");
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(request.until - time));
            }
        }
        let id = egui::Id::new("import-phone-tasks");
        let form = Fields::new(ctx);
        let seen = view::dialog(ctx, id, form.narrow, transfer.dialog(form));
        let Some(action) = seen.actions.into_iter().next() else {
            return;
        };
        ctx.request_repaint();
        // A press that fails closes the import. Nothing of it is half done,
        // because the list and its file change in one step.
        let Some(mut transfer) = personal.transfer.take() else {
            return;
        };
        if matches!(action, Action::Cancel) {
            return;
        }
        let vault = Vault::new(self.store.clone());
        if signed_in(&self.store, personal, time).is_none() {
            personal.error = Some("Sign in to the same account again to import tasks.");
            return;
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
                        Ok(()) => return,
                        Err(message) => transfer.error = Some(message),
                    }
                }
            }
            Action::Cancel => return,
        }
        personal.transfer = Some(transfer);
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
        let frame = |state: &Transfer| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320., 568.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    let form = Fields::new(ctx);
                    let id = egui::Id::new("import");
                    let seen = view::dialog(ctx, id, form.narrow, state.dialog(form));
                    assert!(seen.actions.is_empty());
                },
            )
        };
        let draw = |state: &Transfer, label: &str| {
            // The first frame only measures the dialog.
            frame(state);
            let frame = frame(state);
            for required in [label, "Cancel"] {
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
