//! Keep normalized destinations separate from chat text. The original
//! Markdown is copied intact, but a quote never carries a hidden URL.
use super::super::{
    Answer, Answers, Density, dialog,
    lines::{Lines, spans},
    page::{ButtonStyle, Words},
};
use crate::theme::palette;
use egui::{CursorIcon, Id, Sense, Stroke, Ui, WidgetInfo, WidgetType};
use std::ops::Range;
use url::Url;

#[derive(Default)]
pub(super) struct Links {
    items: Vec<Span>,
}

struct Span {
    label: Range<usize>,
    chars: Range<usize>,
    target: Url,
}

pub(super) fn web_url(value: &str) -> Option<Url> {
    if value.len() > 8192 || value.bytes().any(|b| b.is_ascii_control()) {
        return None;
    }
    let url = Url::parse(value.trim()).ok()?;
    (matches!(url.scheme(), "https" | "http")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.as_str().len() <= 8192)
        .then_some(url)
}

/// Keep sentence punctuation outside the target and preserve paired
/// parentheses in addresses such as wiki article names.
pub(super) fn bare(word: &str) -> Option<(Range<usize>, Url)> {
    let rest = word.trim_start_matches(['(', '[', '{', '"', '\'', '“', '‘']);
    let starts = |prefix: &str| {
        rest.get(..prefix.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
    };
    let www = starts("www.");
    if !www && !starts("https://") && !starts("http://") {
        return None;
    }
    let start = word.len() - rest.len();
    let mut depth = [0usize; 3];
    let mut end = rest.len();
    for (i, ch) in rest.char_indices() {
        if let Some(left) = "([{".find(ch) {
            depth[left] += 1;
        } else if let Some(right) = ")]}".find(ch) {
            if depth[right] == 0 {
                end = i;
                break;
            }
            depth[right] -= 1;
        } else if "<>\"“”‘’".contains(ch) {
            end = i;
            break;
        }
    }
    let address = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'']);
    let target = if www {
        let url = web_url(&format!("http://{address}"))?;
        url.host_str()?.get(4..)?.contains('.').then_some(url)?
    } else {
        web_url(address)?
    };
    Some((start..start + address.len(), target))
}

impl Links {
    pub(super) fn add(&mut self, words: &str, start: usize, target: Url) {
        let label = start..start + words[start..].trim_end().len();
        let text = &words[label.clone()];
        if text.trim().is_empty() {
            return;
        }
        // Markdown offsets are bytes. The layout counts Unicode characters.
        let (byte, offset) = self
            .items
            .last()
            .map_or((0, 0), |last| (last.label.end, last.chars.end));
        let begin = offset + words[byte..start].chars().count();
        self.items.push(Span {
            label,
            chars: begin..begin + text.chars().count(),
            target,
        });
    }

    fn ranges(&self) -> impl Iterator<Item = Range<usize>> {
        self.items.iter().map(|link| link.chars.clone())
    }

    /// Underlines each address and gives every wrapped part of it its own
    /// hit area, so the words beside it never open it.
    pub(super) fn show(&self, ui: &mut Ui, density: Density, lines: &Lines, source: &str) {
        if self.items.is_empty() {
            return;
        }
        let id = lines.response.id.with(source);
        let accent = palette(ui.visuals()).accent;
        let below = if density == Density::Touch { 2. } else { 3.5 };
        let mut preview = ui.data(|data| data.get_temp::<usize>(id));
        spans(
            lines.pos,
            &lines.galley,
            self.ranges(),
            |index, line, rect| {
                if !ui.is_rect_visible(rect) {
                    return;
                }
                let link = &self.items[index];
                let label = &lines.galley.text()[link.label.clone()];
                let hit = ui.interact(rect, id.with((index, line)), Sense::click());
                hit.widget_info(|| WidgetInfo::labeled(WidgetType::Link, ui.is_enabled(), label));
                let thick = if hit.has_focus() || hit.hovered() {
                    2_f32
                } else {
                    1.
                };
                let y = lines.baseline(line) + below + (thick - 1.) / 2.;
                ui.painter()
                    .hline(rect.x_range(), y, Stroke::new(thick, accent));
                if hit.clicked() || hit.middle_clicked() {
                    preview = Some(index);
                }
                let hit = hit.on_hover_cursor(CursorIcon::PointingHand);
                if density == Density::Desktop {
                    hit.on_hover_text(link.target.as_str());
                }
            },
        );
        if let Some(index) = preview
            && let Some(link) = self.items.get(index)
        {
            if confirm(ui, density, id.with("browser"), &link.target) {
                ui.data_mut(|data| data.remove::<usize>(id));
            } else {
                ui.data_mut(|data| data.insert_temp(id, index));
            }
        }
    }
}

fn confirm(ui: &Ui, density: Density, id: Id, url: &Url) -> bool {
    let preview = dialog(ui.ctx(), id, density, |ui| {
        let title = if density == Density::Touch {
            Words::Heading
        } else {
            Words::Title
        };
        title.show(ui, density, "Open in browser?");
        egui::ScrollArea::vertical()
            .max_height(ui.ctx().content_rect().height() * 0.28)
            .show(ui, |ui| Words::Note.show(ui, density, url.as_str()));
        let answers = Answers::new("Open link", ButtonStyle::Primary).or("Copy link");
        match answers.show(ui, density) {
            Some(Answer::Confirm) => ui.ctx().open_url(egui::OpenUrl::new_tab(url.as_str())),
            Some(Answer::Other) => ui.ctx().copy_text(url.as_str().to_owned()),
            Some(Answer::Cancel) => (),
            None => return false,
        }
        true
    });
    preview.inner || preview.should_close()
}

#[cfg(test)]
mod tests {
    use super::super::parse::{Block, Document, Inline};
    use super::*;

    fn passages(input: &str) -> Vec<Inline> {
        let text = |block| match block {
            Block::Text(text) => Some(text),
            _ => None,
        };
        Document::parse(input)
            .blocks
            .into_iter()
            .filter_map(text)
            .collect()
    }

    #[test]
    fn bare_addresses_skip_code_images_and_other_link_labels() {
        let input = "Look (https://example.org/a_(b)), www.example.org.\n\nhttps://example.org/?a=1&amp;b=2\n\n`https://code.invalid` ![https://image.invalid](chart.png) [https://label.invalid](notes.txt)";
        let text = passages(input);
        let links: Vec<_> = text
            .iter()
            .flat_map(|text| text.links.items.iter().map(move |span| (text, span)))
            .map(|(text, span)| (&text.words[span.label.clone()], span.target.as_str()))
            .collect();
        assert_eq!(
            links,
            [
                ("https://example.org/a_(b)", "https://example.org/a_(b)"),
                ("www.example.org", "http://www.example.org/"),
                (
                    "https://example.org/?a=1&b=2",
                    "https://example.org/?a=1&b=2"
                )
            ]
        );
        assert_eq!(
            text[0].words,
            "Look (https://example.org/a_(b)), www.example.org."
        );
        assert!(text[2].words.starts_with("https://code.invalid Image: "));
        assert!(passages("    https://code.invalid").is_empty());
    }

    #[test]
    fn only_explicit_web_addresses_without_credentials_can_open() {
        for input in [
            "file:///tmp/readme",
            "javascript:alert(1)",
            "data:text/plain,hello",
            "ssh://host",
            "//shared",
            "mailto:user@example.org",
            "https://someone@example.org",
            "https://user:pass@host",
            "https://host\n.test",
            "https://",
            "/relative",
        ] {
            assert!(web_url(input).is_none(), "{input:?}");
        }
        assert!(web_url(&format!("https://host/{}", "x".repeat(8192))).is_none());
        assert_eq!(
            web_url(" HTTPS://ExAmple.org/a b ").unwrap().as_str(),
            "https://example.org/a%20b"
        );
        let text = &passages(
            "[go](https://example.org) [bad](javascript:alert) ![pic](https://image.invalid) ![own](file:///private) <http://localhost:3000>",
        )[0];
        let targets: Vec<_> = text
            .links
            .items
            .iter()
            .map(|span| (&text.words[span.label.clone()], span.target.as_str()))
            .collect();
        assert_eq!(
            targets,
            [
                ("go", "https://example.org/"),
                ("Image: pic", "https://image.invalid/"),
                ("http://localhost:3000", "http://localhost:3000/"),
            ]
        );
        assert_eq!(
            text.words,
            "go bad Image: pic Image: own http://localhost:3000"
        );
    }

    #[test]
    fn links_use_unicode_character_offsets_across_formatting_and_newlines() {
        let body = &passages(
            "📷 [**café** team](https://example.org)\nü [β][other]\n\n[other]: http://example.net",
        )[0];
        let mut last = 0;
        for span in &body.links.items {
            assert!(span.chars.start >= last);
            assert_eq!(
                &body.words[span.label.clone()],
                body.words
                    .chars()
                    .skip(span.chars.start)
                    .take(span.chars.len())
                    .collect::<String>()
            );
            last = span.chars.end;
        }
        assert_eq!(body.links.items.len(), 2);
        assert_eq!(&body.words[body.links.items[0].label.clone()], "café team");
        assert_eq!(&body.words[body.links.items[1].label.clone()], "β");
    }

    #[test]
    #[cfg(feature = "window")]
    fn a_wrapped_link_cannot_include_words_before_or_after_it() {
        let ctx = egui::Context::default();
        let body =
            &passages("ü first [a long visible link across lines](https://example.org) tail")[0];
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut job = egui::text::LayoutJob::simple(
                    body.words.clone(),
                    egui::FontId::proportional(14.),
                    egui::Color32::BLACK,
                    88.,
                );
                job.break_on_newline = true;
                let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
                let mut words = String::new();
                let mut lines = 0;
                spans(
                    egui::Pos2::ZERO,
                    &galley,
                    body.links.ranges(),
                    |_, line, rect| {
                        lines += 1;
                        let row = &galley.rows[line];
                        for glyph in &row.glyphs {
                            if rect.contains(glyph.logical_rect().center() + row.pos.to_vec2()) {
                                words.push(glyph.chr);
                            }
                        }
                    },
                );
                assert!(lines >= 2);
                assert_eq!(words, "a long visible link across lines");
            });
        });
    }
}
