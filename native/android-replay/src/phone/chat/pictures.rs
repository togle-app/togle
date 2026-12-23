//! The small pictures of the open conversation. They load one by one between
//! the reads of its page. A press never waits for them.
use super::super::picture::{Picked, Request};
use eframe::egui::{Context, TextureHandle};
use std::collections::BTreeMap;
use togle_native_reach::{ChatLine, DeviceChat, DevicePicture};
use togle_native_terminal::ui::thread::Loaded;

/// So many show with their messages. The others open on a press.
const MOST: usize = 4;
/// Only the last lines have small pictures.
const LINES: usize = 32;

struct Small {
    texture: TextureHandle,
    /// All of it, for the large view.
    source: DevicePicture,
}

#[derive(Default)]
pub(in crate::phone) struct Pictures {
    host: String,
    task: String,
    conversation: Option<String>,
    /// The newest comes first.
    wanted: Vec<String>,
    /// Nothing for a picture that its computer did not send.
    loaded: BTreeMap<String, Option<Small>>,
    running: Option<Request>,
}

fn recent<'a>(lines: impl DoubleEndedIterator<Item = &'a ChatLine>) -> Vec<String> {
    let mut wanted: Vec<String> = Vec::new();
    for line in lines.rev().take(LINES) {
        for id in line
            .attachments
            .iter()
            .filter_map(|file| file.picture.as_ref())
        {
            if !wanted.contains(id) {
                wanted.push(id.clone());
            }
            if wanted.len() == MOST {
                return wanted;
            }
        }
    }
    wanted
}

impl Pictures {
    /// Keeps the pictures of this conversation that its last lines still have.
    pub fn follow<'a>(
        &mut self,
        host: &str,
        chat: &DeviceChat,
        lines: impl DoubleEndedIterator<Item = &'a ChatLine>,
    ) {
        let same =
            self.host == host && self.task == chat.task && self.conversation == chat.conversation;
        if !same {
            self.leave();
            self.host = host.to_owned();
            self.task.clone_from(&chat.task);
            self.conversation.clone_from(&chat.conversation);
        }
        self.wanted = recent(lines);
        self.loaded.retain(|id, _| self.wanted.contains(id));
    }

    /// Someone closed the page.
    pub fn leave(&mut self) {
        self.give_way();
        *self = Self::default();
    }

    pub fn get(&self, id: &str) -> Option<Loaded> {
        let small = self.loaded.get(id)?.as_ref()?;
        Some(Loaded {
            texture: small.texture.id(),
            size: small.texture.size(),
        })
    }

    /// The whole picture, when it is on this phone already.
    pub fn source(&self, id: &str) -> Option<&DevicePicture> {
        let small = self.loaded.get(id)?.as_ref()?;
        Some(&small.source)
    }

    /// What to read now.
    pub fn next(&mut self) -> Option<Request> {
        if self.running.is_some() {
            return None;
        }
        let mut wanted = self.wanted.iter();
        let id = wanted.find(|id| !self.loaded.contains_key(*id))?;
        let request = Request::small(self.host.clone(), self.task.clone(), id.clone());
        self.running = Some(request.clone());
        Some(request)
    }

    /// Something else needs the connection. The picture comes later.
    pub fn give_way(&mut self) {
        if let Some(request) = self.running.take() {
            request.cancel();
        }
    }

    pub fn received(&mut self, ctx: &Context, request: &Request, picture: Option<Picked>) {
        let running = self.running.take_if(|running| running.is(request));
        if running.is_none() || request.canceled() {
            return;
        }
        let small = picture.and_then(|picture| {
            let name = format!("chat-picture/{}", request.picture);
            Some(Small {
                texture: ctx.load_texture(name, picture.image, Default::default()),
                source: picture.source?,
            })
        });
        self.loaded.insert(request.picture.clone(), small);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::ColorImage;
    use serde_json::json;
    use togle_native_reach::PictureFormat;

    fn chat(task: &str, pictures: &[&[&str]]) -> DeviceChat {
        let line = |ids: &&[&str]| {
            let files = ids.iter().map(|id| json!({"name": "Image", "picture": id}));
            json!({"kind": "you", "text": "", "attachments": files.collect::<Vec<_>>()})
        };
        serde_json::from_value(json!({
            "task": task, "activity": pictures.iter().map(line).collect::<Vec<_>>()
        }))
        .unwrap()
    }

    fn picked() -> Picked {
        Picked {
            image: ColorImage::filled([2, 1], eframe::egui::Color32::WHITE),
            source: Some(DevicePicture {
                format: PictureFormat::Png,
                bytes: vec![1],
            }),
        }
    }

    fn follow(pictures: &mut Pictures, chat: &DeviceChat) {
        pictures.follow("pc", chat, chat.activity.iter());
    }

    #[test]
    fn the_last_four_pictures_load_one_after_the_other() {
        let ctx = Context::default();
        let mut pictures = Pictures::default();
        let page = chat("1", &[&["a"], &["b", "c"], &[], &["d", "e"], &["d"]]);
        follow(&mut pictures, &page);
        assert_eq!(pictures.wanted, ["d", "e", "b", "c"]);
        let first = pictures.next().unwrap();
        assert_eq!(first.picture, "d");
        assert!(pictures.next().is_none(), "one at a time");
        pictures.received(&ctx, &first, Some(picked()));
        assert_eq!(pictures.get("d").unwrap().size, [2, 1]);
        assert_eq!(pictures.source("d").unwrap().bytes, [1]);
        // One that its computer does not send is not asked for again.
        let second = pictures.next().unwrap();
        pictures.received(&ctx, &second, None);
        assert!(pictures.get("e").is_none());
        assert_eq!(pictures.next().unwrap().picture, "b");
    }

    #[test]
    fn a_press_goes_first_and_the_picture_comes_later() {
        let ctx = Context::default();
        let mut pictures = Pictures::default();
        let page = chat("1", &[&["a"]]);
        follow(&mut pictures, &page);
        let request = pictures.next().unwrap();
        pictures.give_way();
        assert!(request.canceled());
        pictures.received(&ctx, &request, None);
        let again = pictures.next().unwrap();
        assert_eq!(again.picture, "a");
        // A late answer to the first request changes nothing.
        pictures.received(&ctx, &request, Some(picked()));
        assert!(pictures.get("a").is_none());
        pictures.received(&ctx, &again, Some(picked()));
        assert!(pictures.get("a").is_some());
        // Another conversation has none of them.
        follow(&mut pictures, &chat("2", &[&["a"]]));
        assert!(pictures.get("a").is_none());
    }
}
