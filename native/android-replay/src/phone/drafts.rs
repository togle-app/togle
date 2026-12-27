//! Persist text and image drafts and reconcile delivery before clearing them.
use super::{
    ChatDraft, Drafts, Operation, Phone, Record, attachment, chat_draft, picture, services,
};
use anyhow::{Context, Result, ensure};
use eframe::egui;
use std::{sync::Arc, time::Duration};
use togle_native_reach::{DeviceAction, DeviceChat, DeviceReplyState, PictureSubmission};
use zeroize::Zeroizing;

impl Phone {
    pub(super) fn checkpoint_drafts(&mut self) -> bool {
        let Some(scope) = self.drafts_scope.clone() else {
            self.drafts_changed = chat_draft::retry_after_save(false);
            return false;
        };
        // Also after a save that ends the frame, the next one is not at once.
        self.drafts_changed = chat_draft::retry_after_save(false);
        let result = Drafts::capture(scope, &self.drafts, &self.outgoing, &self.dismissed)
            .and_then(|mut saved| {
                saved.letters = self.inbox.unsaved();
                Ok(Zeroizing::new(serde_json::to_string(&saved)?))
            })
            .and_then(|data| services::vault(&self.store)?.save(Record::Drafts, &data));
        self.drafts_changed = chat_draft::retry_after_save(result.is_ok());
        if result.is_err() {
            self.error =
                Some("The draft is available here, but could not be saved on this phone.".into());
        }
        result.is_ok()
    }

    pub(super) fn bind_chat_drafts(&mut self, chat: &DeviceChat) {
        let Some(host) = &self.active else { return };
        if chat.conversation.is_none() || chat.can_send != Some(true) {
            return;
        }
        let key = chat.draft_key();
        if let Some(images) = &mut self.picture_drafts
            && let Err(error) = images.bind_legacy(&self.store, host, &chat.task, &key)
        {
            self.error = Some(error.to_string());
        }
        if chat_draft::bind_legacy(&mut self.drafts, &mut self.outgoing, host, &chat.task, &key) {
            self.checkpoint_drafts();
        }
    }

    /// Drops the messages that the conversation shows by itself now.
    pub(super) fn reconcile_outgoing(&mut self, host: &str, chat: &DeviceChat) {
        let key = chat.draft_key();
        let mut changed = false;
        self.outgoing.retain_mut(|reply| {
            // One that goes out again waits for its own answer first.
            if !reply.belongs_to(host, &key) || self.outbox.sends(&reply.id) {
                return true;
            }
            let before = (reply.acknowledged, reply.queued);
            let settled = reply.settled(chat);
            changed |= settled || before != (reply.acknowledged, reply.queued);
            !settled
        });
        if changed {
            self.checkpoint_drafts();
        }
    }

    pub(super) fn poll_picker(&mut self, ctx: &egui::Context) {
        let Some(picker) = &self.picker else { return };
        let Some(result) = picker.take() else {
            ctx.request_repaint_after(Duration::from_millis(250));
            return;
        };
        let picker = self.picker.take().expect("picker supplied this result");
        if self.active.as_ref() != Some(&picker.host)
            || self.drafts_scope.as_ref() != Some(&picker.scope)
        {
            return;
        }
        let result = result.and_then(|picked| {
            if let (Some((name, data)), Some(drafts)) = (picked, &mut self.picture_drafts) {
                let image = attachment::Attachment::new(
                    picker.host.clone(),
                    picker.task.clone(),
                    &name,
                    &data,
                )?;
                drafts.set(&self.store, image)?;
                log::info!("Paired Chat image draft saved");
            }
            Ok(())
        });
        if let Err(error) = result {
            self.error = Some(error.to_string());
        }
    }

    /// Sends the reply as it was at the press, with exactly that picture.
    pub(super) fn submit_picture(
        &mut self,
        host: &str,
        task: &str,
        draft: ChatDraft,
        instance: &Arc<()>,
    ) -> Result<()> {
        let chat = self.chat.as_ref().filter(|chat| {
            let open = chat.task == task && self.active.as_deref() == Some(host);
            open && chat.native_image_upload && chat.can_send == Some(true)
        });
        let chat = chat.context("Wait for Chat to update, then send this image again.")?;
        let key = chat.draft_key();
        let words = self.drafts.get(&(host.to_owned(), key.clone()));
        ensure!(
            words.cloned().unwrap_or_default() == draft
                && (draft.quote.is_none()
                    || chat.supports_quotes() && !draft.text.trim().is_empty()),
            "Check the current reply before sending this image."
        );
        let DeviceAction::Send { id, .. } =
            DeviceAction::reply_with_quote(draft.text.clone(), draft.quote.clone())?
        else {
            unreachable!()
        };
        let attempt = attachment::Attempt::new(host.to_owned(), chat, id);
        ensure!(
            self.checkpoint_drafts(),
            "The reply draft could not be saved."
        );
        let drafts = self
            .picture_drafts
            .as_mut()
            .context("Image draft storage is unavailable.")?;
        let image = drafts
            .get(host, &key)
            .filter(|image| Arc::ptr_eq(&image.instance, instance))
            .context("The image draft changed.")?;
        ensure!(
            image.pending.is_none(),
            "Check delivery before sending this image again."
        );
        let bytes = image.bytes()?;
        let name = image.name.clone();
        drafts.pending(
            &self.store,
            &attempt.host,
            &attempt.key,
            Some(attachment::Pending {
                id: attempt.id.clone(),
                draft: draft.clone(),
                acknowledged: false,
            }),
        )?;
        self.run_quietly(Operation::SendPicture(attachment::Submission {
            attempt: attempt.clone(),
            draft,
            name,
            bytes,
        }));
        if self.pending.is_some() {
            self.picture_upload = Some(attempt);
        } else {
            self.apply_picture_submission(
                attempt,
                PictureSubmission::Rejected("Could not start the image upload.".into()),
            );
        }
        Ok(())
    }

    pub(super) fn apply_picture_submission(
        &mut self,
        attempt: attachment::Attempt,
        outcome: PictureSubmission,
    ) {
        let Some(drafts) = &mut self.picture_drafts else {
            return;
        };
        let Some(pending) = drafts
            .get(&attempt.host, &attempt.key)
            .and_then(|draft| draft.pending.as_ref())
            .filter(|pending| pending.id == attempt.id)
        else {
            return;
        };
        let next = match outcome {
            PictureSubmission::Queued => {
                let mut pending = pending.clone();
                pending.acknowledged = true;
                Some(pending)
            }
            PictureSubmission::Rejected(problem) => {
                self.outbox.complain(&attempt.host, &attempt.task, problem);
                None
            }
            PictureSubmission::Unconfirmed => return,
        };
        if let Err(error) = drafts.pending(&self.store, &attempt.host, &attempt.key, next) {
            self.error = Some(error.to_string());
        }
    }

    pub(super) fn reconcile_picture(&mut self, chat: &DeviceChat) {
        let (Some(host), Some(drafts), Some(receipts)) =
            (&self.active, &mut self.picture_drafts, &chat.receipts)
        else {
            return;
        };
        let key = chat.draft_key();
        let Some(pending) = drafts
            .get(host, &key)
            .and_then(|draft| draft.pending.as_ref())
        else {
            return;
        };
        let Some(receipt) = receipts.iter().find(|receipt| receipt.id == pending.id) else {
            return;
        };
        if receipt.state == DeviceReplyState::Delivered {
            self.remove_picture_draft(host.clone(), key);
        } else {
            let acknowledged = receipt.state == DeviceReplyState::Queued;
            if acknowledged != pending.acknowledged {
                let mut pending = pending.clone();
                pending.acknowledged = acknowledged;
                if let Err(error) = drafts.pending(&self.store, host, &key, Some(pending)) {
                    self.error = Some(error.to_string());
                }
            }
        }
    }

    pub(super) fn remove_picture_draft(&mut self, host: String, task: String) {
        let Some(drafts) = &mut self.picture_drafts else {
            return;
        };
        let pending = drafts
            .get(&host, &task)
            .and_then(|draft| draft.pending.clone());
        if let Err(error) = drafts.remove(&self.store, &host, &task) {
            self.error = Some(error.to_string());
            return;
        }
        let key = (host, task);
        if pending.is_some_and(|pending| self.drafts.get(&key) == Some(&pending.draft)) {
            self.drafts.remove(&key);
            self.checkpoint_drafts();
        }
    }

    pub(super) fn compose_picture(
        &mut self,
        ctx: &egui::Context,
        frame: &eframe::Frame,
        host: String,
        task: String,
        action: attachment::Compose,
    ) -> Result<()> {
        let chat = self
            .chat
            .as_ref()
            .filter(|chat| chat.task == task && self.active.as_ref() == Some(&host))
            .context("This conversation changed")?;
        let key = chat.draft_key();
        match action {
            attachment::Compose::Pick => {
                let scope = self
                    .drafts_scope
                    .clone()
                    .context("Image draft storage is unavailable")?;
                #[cfg(target_os = "android")]
                let platform = {
                    let _ = frame;
                    attachment::PlatformPicker::open(&self.android)?
                };
                #[cfg(target_os = "ios")]
                let platform = attachment::PlatformPicker::open(frame)?;
                self.picker = Some(attachment::Picker::new(host, key, scope, platform));
                ctx.request_repaint_after(Duration::from_millis(250));
            }
            attachment::Compose::Preview => {
                let image = self
                    .picture_drafts
                    .as_ref()
                    .and_then(|drafts| drafts.get(&host, &key))
                    .context("The image draft changed")?;
                let preview = image.preview()?;
                self.picture = Some(picture::Viewer::draft(ctx, host, chat, image, preview));
            }
            attachment::Compose::Remove => self.remove_picture_draft(host, key),
            attachment::Compose::Cancel => {
                if let Some(attempt) = &self.picture_upload {
                    attempt.cancel();
                }
            }
        }
        Ok(())
    }
}
