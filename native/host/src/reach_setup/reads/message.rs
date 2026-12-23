//! A Quick Task uses its own message ID. It never edits the recipient's saved
//! Chat draft. An interrupted transfer is never replayed on another connection.

use super::{chat, request_id};
use crate::codex::images;
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;
use zeroize::Zeroizing;

const CHUNK: usize = 96 * 1024;

enum Stage {
    Review,
    Begin,
    Chunk(usize),
    Send,
}

struct Upload {
    transfer: String,
    files: Value,
    bytes: Zeroizing<Vec<u8>>,
}

impl Upload {
    fn new(image: images::SharedImage) -> Result<Self> {
        let files = json!([{
            "name": image.name(),
            "size": image.bytes.len(),
            "digest": URL_SAFE_NO_PAD.encode(Sha256::digest(&image.bytes)),
        }]);
        Ok(Self {
            transfer: request_id()?,
            files,
            bytes: Zeroizing::new(image.bytes),
        })
    }
}

pub(super) struct Message {
    pub id: String,
    pub link_task: bool,
    task: String,
    text: String,
    conversation: Option<String>,
    image: Option<Upload>,
    stage: Stage,
}

impl Message {
    pub fn new(
        task: String,
        text: String,
        image: Option<&Path>,
        conversation: Option<String>,
    ) -> Result<Self> {
        ensure!(
            (1..=200).contains(&task.len()) && !task.chars().any(char::is_control),
            "Invalid conversation"
        );
        ensure!(
            conversation
                .as_ref()
                .is_none_or(|tag| tag.len() == 64 && tag.bytes().all(|b| b.is_ascii_hexdigit())),
            "Refresh this conversation"
        );
        if !text.is_empty() || image.is_none() {
            super::validate_reply(&text)?;
        }
        Ok(Self {
            id: request_id()?,
            link_task: false,
            task,
            text,
            conversation,
            image: image
                .map(|path| Upload::new(images::selected(path)?))
                .transpose()?,
            stage: Stage::Review,
        })
    }

    pub fn started(&self) -> bool {
        !matches!(self.stage, Stage::Review)
    }

    fn receipt(&self) -> String {
        match self.stage {
            Stage::Review => format!("review-{}", self.id),
            Stage::Begin => format!("begin-{}", self.id),
            Stage::Chunk(offset) => format!("{offset}-{}", self.id),
            Stage::Send => self.id.clone(),
        }
    }

    pub fn note(&self, at: u64) -> Value {
        let n = self.receipt();
        let mut act = match self.stage {
            Stage::Review => return chat::request(&n, &self.task, at, true),
            Stage::Begin => {
                let image = self.image.as_ref().expect("image upload started");
                json!({"what":"attachment-begin", "transfer":image.transfer, "files":image.files})
            }
            Stage::Chunk(offset) => {
                let image = self.image.as_ref().expect("image upload started");
                let bytes = &image.bytes[offset..(offset + CHUNK).min(image.bytes.len())];
                json!({"what":"attachment-chunk", "transfer":image.transfer, "file":0,
                    "offset":offset, "data":URL_SAFE_NO_PAD.encode(bytes)})
            }
            Stage::Send => {
                let mut send = json!({"what":"send-message", "createdAt":at, "text":self.text});
                if let Some(image) = &self.image {
                    send["transfer"] = json!(image.transfer);
                    send["attachments"] = image.files.clone();
                }
                send
            }
        };
        act["id"] = json!(self.id);
        act["task"] = json!(self.task);
        if let Some(tag) = &self.conversation {
            act["conversation"] = json!(tag);
        }
        let mut request = json!({"kind":"act", "n":n, "at":at, "act":act});
        if self.link_task && matches!(self.stage, Stage::Send) {
            request["linkTask"] = json!(true);
        }
        request
    }

    pub fn receive(&mut self, note: &Value) -> Option<Result<bool>> {
        let kind = if self.started() {
            "acted"
        } else {
            "phone-report"
        };
        if note["n"] != self.receipt() || note["kind"] != kind {
            return None;
        }
        Some(self.advance(note))
    }

    fn advance(&mut self, note: &Value) -> Result<bool> {
        if !self.started() {
            let view = chat::view(&note["report"], &self.task)?;
            ensure!(
                view.can_send,
                "This conversation no longer accepts messages"
            );
            ensure!(
                view.conversation.is_some()
                    && (self.conversation.is_none() || self.conversation == view.conversation),
                "This conversation changed"
            );
            ensure!(
                self.image.is_none() || view.accepts_image,
                "This conversation cannot receive images"
            );
            self.conversation = view.conversation;
            self.stage = if self.image.is_some() {
                Stage::Begin
            } else {
                Stage::Send
            };
            return Ok(false);
        }
        chat::result(note)?;
        self.stage = match self.stage {
            Stage::Begin => Stage::Chunk(0),
            Stage::Chunk(offset)
                if self
                    .image
                    .as_ref()
                    .is_some_and(|image| offset + CHUNK < image.bytes.len()) =>
            {
                Stage::Chunk(offset + CHUNK)
            }
            Stage::Chunk(_) => Stage::Send,
            Stage::Send => return Ok(true),
            Stage::Review => unreachable!(),
        };
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn confirm(message: &mut Message) -> Result<bool> {
        let reply = json!({"kind":"acted","n":message.receipt(),"ok":true});
        message.receive(&reply).unwrap()
    }

    fn review(message: &Message, image: bool) -> Value {
        json!({"kind":"phone-report", "n":message.receipt(), "report":{
            "kind":"session","activity":[],"task":"8","conversation":"a".repeat(64),
            "canSend":true, "native_image_upload":image
        }})
    }

    #[test]
    fn photo_is_bound_to_the_reviewed_chat_and_waits_for_each_chunk() -> Result<()> {
        let mut message = Message::new("8".into(), "Review".into(), None, Some("a".repeat(64)))?;
        message.link_task = true;
        assert!(message.note(0).get("linkTask").is_none());
        message.image = Some(Upload::new(images::SharedImage {
            content_type: "image/png",
            bytes: vec![42; CHUNK + 7],
        })?);
        assert!(message.receive(&review(&message, false)).unwrap().is_err());
        assert!(!message.receive(&review(&message, true)).unwrap()?);
        assert_eq!(message.note(1)["act"]["what"], "attachment-begin");
        assert!(message.note(1).get("linkTask").is_none());
        let old = message.receipt();
        assert!(!confirm(&mut message)?);
        assert!(
            message
                .receive(&json!({"kind":"acted","n":old,"ok":true}))
                .is_none()
        );
        assert_eq!(message.note(2)["act"]["offset"], 0);
        assert!(!confirm(&mut message)?);
        let second = message.note(3);
        assert_eq!(second["act"]["offset"], CHUNK);
        assert!(second.get("linkTask").is_none());
        assert_eq!(
            URL_SAFE_NO_PAD.decode(second["act"]["data"].as_str().unwrap())?,
            vec![42; 7]
        );
        assert!(!confirm(&mut message)?);
        let send = message.note(4);
        assert_eq!(send["act"]["what"], "send-message");
        assert_eq!(send["linkTask"], true);
        assert_eq!(send["act"]["conversation"], "a".repeat(64));
        assert_eq!(send["act"]["task"], "8");
        assert!(confirm(&mut message)?);
        Ok(())
    }

    #[test]
    fn revoked_or_replaced_chat_cannot_receive_the_message() -> Result<()> {
        let mut unbound = Message::new("8".into(), "Review".into(), None, None)?;
        let mut no_id = review(&unbound, true);
        no_id["report"]["conversation"] = Value::Null;
        assert!(unbound.receive(&no_id).unwrap().is_err());
        assert!(!unbound.started());
        let mut message = Message::new("8".into(), "Review".into(), None, Some("b".repeat(64)))?;
        let mut report = review(&message, false);
        assert!(message.receive(&report).unwrap().is_err());
        report["report"]["conversation"] = json!("b".repeat(64));
        report["report"]["canSend"] = json!(false);
        assert!(message.receive(&report).unwrap().is_err());
        assert!(!message.started());
        Ok(())
    }
}
