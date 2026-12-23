//! Dictated words for the fields of Togle's own window. They come in like a
//! paste, into the field that had the cursor when the person spoke.
use super::field::{Entered, MOVED, NOT_A_FIELD, Target, UNAVAILABLE, one_line};
use egui::{Context, DroppedFile, Event, Id, RawInput};
use std::path::PathBuf;
use togle_native_terminal::ui::typing::{Takes, cursor};

pub enum Put {
    Words(String),
    Picture(PathBuf),
}

#[derive(Default)]
pub struct Own {
    /// The field of the newest question.
    noted: Option<(u64, Id, Takes)>,
    /// They go in with the next frame.
    waits: Vec<(u64, Put)>,
}

impl Own {
    /// Remembers the field with the cursor.
    pub fn note(&mut self, ctx: &Context, ticket: u64) -> Target {
        self.noted = None;
        let (id, takes) = match cursor(ctx) {
            Some((_, Takes::Nothing)) => return Target::unknown(UNAVAILABLE),
            Some(found) => found,
            None => return Target::unknown(NOT_A_FIELD),
        };
        self.noted = Some((ticket, id, takes));
        Target {
            label: "Togle".into(),
            own: true,
            terminal: takes == Takes::Line,
            ..Target::default()
        }
    }

    pub fn put(&mut self, ctx: &Context, ticket: u64, what: Put) {
        self.waits.push((ticket, what));
        ctx.request_repaint();
    }

    /// Before a frame: puts what waits into its input, as if it was pasted
    /// or dropped. Returns what became of each.
    pub fn hook(&mut self, ctx: &Context, input: &mut RawInput) -> Vec<(u64, Entered)> {
        let waits = std::mem::take(&mut self.waits);
        waits
            .into_iter()
            .map(|(ticket, what)| (ticket, self.enter(ctx, input, ticket, what)))
            .collect()
    }

    fn enter(&self, ctx: &Context, input: &mut RawInput, ticket: u64, what: Put) -> Entered {
        let Some((noted, id, takes)) = self.noted else {
            return Entered::No(MOVED.into());
        };
        // Someone clicked elsewhere while the words were on their way.
        if noted != ticket || ctx.memory(|memory| memory.focused()) != Some(id) {
            return Entered::No(MOVED.into());
        }
        let text = match what {
            Put::Picture(path) if takes == Takes::Files => {
                input.dropped_files.push(DroppedFile {
                    path: Some(path),
                    ..DroppedFile::default()
                });
                return Entered::Yes(None);
            }
            // The words that follow need a space.
            Put::Picture(path) => format!("\"{}\" ", path.display()),
            Put::Words(text) if takes == Takes::Line => one_line(&text),
            Put::Words(text) => text,
        };
        input.events.push(Event::Paste(text));
        Entered::Yes(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{CentralPanel, TextEdit};
    use togle_native_terminal::ui::typing::takes;

    struct Stage {
        ctx: Context,
        own: Own,
        texts: [String; 2],
        dropped: usize,
    }

    impl Stage {
        fn new() -> Self {
            Self {
                ctx: Context::default(),
                own: Own::default(),
                texts: ["Dear ".into(), String::new()],
                dropped: 0,
            }
        }

        fn frame(&mut self, focus: Option<&str>, kind: Option<Takes>) -> Vec<(u64, Entered)> {
            let mut input = RawInput::default();
            let answers = self.own.hook(&self.ctx, &mut input);
            let texts = &mut self.texts;
            let dropped = &mut self.dropped;
            let _ = self.ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    if let Some(name) = focus {
                        ui.memory_mut(|memory| memory.request_focus(Id::new(name)));
                    }
                    for (name, text) in ["one", "two"].into_iter().zip(texts.iter_mut()) {
                        ui.add(TextEdit::multiline(text).id(Id::new(name)));
                    }
                    if let Some(kind) = kind {
                        takes(ctx, Id::new("two"), kind);
                    }
                    *dropped += ctx.input(|input| input.raw.dropped_files.len());
                });
            });
            answers
        }
    }

    #[test]
    fn the_words_land_where_the_cursor_was_and_nowhere_else() {
        let mut stage = Stage::new();
        stage.frame(None, None);
        assert_eq!(
            stage.own.note(&stage.ctx, 1).reason.as_deref(),
            Some(NOT_A_FIELD)
        );
        stage.frame(Some("one"), None);
        assert!(stage.own.note(&stage.ctx, 2).own);
        let words = || Put::Words("Ms. Lee,\nhello".into());
        stage.own.put(&stage.ctx, 2, words());
        assert_eq!(stage.frame(None, None), [(2, Entered::Yes(None))]);
        assert!(stage.texts[0].contains("Ms. Lee,\nhello"));
        // The cursor went to another field before the words were ready.
        stage.frame(Some("one"), None);
        stage.own.note(&stage.ctx, 3);
        stage.frame(Some("two"), None);
        stage.own.put(&stage.ctx, 3, words());
        assert_eq!(stage.frame(None, None), [(3, Entered::No(MOVED.into()))]);
        assert_eq!(stage.texts[1], "");
    }

    #[test]
    fn a_terminal_gets_one_line_a_password_nothing_and_a_reply_the_picture() {
        let mut stage = Stage::new();
        stage.frame(Some("two"), Some(Takes::Line));
        assert!(stage.own.note(&stage.ctx, 1).terminal);
        let words = Put::Words("first\nsecond".into());
        stage.own.put(&stage.ctx, 1, words);
        stage.frame(None, None);
        assert_eq!(stage.texts[1], "first second");
        stage.frame(Some("two"), Some(Takes::Nothing));
        assert_eq!(
            stage.own.note(&stage.ctx, 2).reason.as_deref(),
            Some(UNAVAILABLE)
        );
        let picture = || Put::Picture("C:/pictures/show.png".into());
        stage.frame(Some("two"), Some(Takes::Files));
        stage.own.note(&stage.ctx, 3);
        stage.own.put(&stage.ctx, 3, picture());
        assert_eq!(stage.frame(None, None), [(3, Entered::Yes(None))]);
        assert_eq!(
            (stage.dropped, stage.texts[1].as_str()),
            (1, "first second")
        );
        stage.texts[1].clear();
        stage.frame(Some("two"), Some(Takes::Words));
        stage.own.note(&stage.ctx, 4);
        stage.own.put(&stage.ctx, 4, picture());
        stage.frame(None, None);
        assert_eq!(stage.texts[1], "\"C:/pictures/show.png\" ");
    }
}
