//! Both the list and the session breadcrumb follow the chosen group.
//! Moving a session changes neither its working directory nor its identity.
pub(crate) mod list;
pub(crate) mod paired;
pub(crate) mod places;
use eframe::egui::{self, Align2, Color32, Rect, Stroke, StrokeKind, Ui, vec2};
use std::path::{Path, PathBuf};
use togle_native_terminal::theme::{palette, semibold};
use togle_session::{AgentGroups, Session, project_folder};

pub(crate) fn name(groups: &AgentGroups, key: &str, folder: Option<&Path>) -> String {
    groups
        .name(key)
        .map(str::to_owned)
        .unwrap_or_else(|| match folder {
            Some(path) => path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned(),
            None if key == "scheduled" => "Scheduled".into(),
            None => "Everyday".into(),
        })
}

pub(crate) fn breadcrumb(groups: &AgentGroups, session: &Session) -> (String, String) {
    let key = groups.group(session);
    let folder = key.strip_prefix("project:").map(|path| {
        if key == AgentGroups::home(session) {
            PathBuf::from(project_folder(&session.folder.to_string_lossy()))
        } else {
            PathBuf::from(path)
        }
    });
    let title = name(groups, &key, folder.as_deref());
    (key, title)
}

// Keep the same unsigned 32-bit hash of UTF-16 code units as Tasks.tsx.
// Names change with renames. The group key and its color stay together.
fn color(key: &str) -> Color32 {
    const TONES: [[u8; 3]; 5] = [
        [0xf2, 0x9a, 0xc6],
        [0xc3, 0xa3, 0xff],
        [0x6e, 0xc5, 0xef],
        [0xb6, 0xd8, 0x6c],
        [0xa7, 0xb0, 0xc2],
    ];
    let hash = key
        .encode_utf16()
        .fold(0u32, |n, b| n.wrapping_mul(31).wrapping_add(u32::from(b)));
    let [r, g, b] = TONES[hash as usize % TONES.len()];
    Color32::from_rgb(r, g, b)
}
fn letter(name: &str) -> String {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .unwrap_or('?')
        .to_uppercase()
        .to_string()
}

pub(crate) fn mark(ui: &Ui, rect: Rect, key: &str, name: &str) {
    let p = ui.painter();
    let large = rect.width() > 20.;
    let radius = if large { 7 } else { 4 };
    if matches!(key, "everyday" | "scheduled") {
        let colors = palette(ui.visuals());
        p.rect(
            rect,
            radius,
            colors.surface,
            Stroke::new(1_f32, colors.line),
            StrokeKind::Inside,
        );
        let center = rect.center();
        let scale = if large { 1. } else { 0.72 };
        let point = |x, y| center + vec2(x, y) * scale;
        let stroke = Stroke::new(1.3 * scale, colors.muted);
        if key == "scheduled" {
            p.circle_stroke(center, 5.9 * scale, stroke);
            p.add(egui::Shape::line(
                vec![point(0., -3.7), center, point(2.5, 1.2)],
                stroke,
            ));
        } else {
            p.add(egui::Shape::line(
                vec![
                    point(-6., -1.),
                    point(0., -6.),
                    point(6., -1.),
                    point(6., 5.),
                    point(1.9, 5.),
                    point(1.9, 0.),
                    point(-1.9, 0.),
                    point(-1.9, 5.),
                    point(-6., 5.),
                    point(-6., -1.),
                ],
                stroke,
            ));
        }
        return;
    }
    p.rect_filled(rect, radius, color(key));
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        letter(name),
        semibold(if large { 13. } else { 9.5 }),
        Color32::from_rgb(18, 21, 28),
    );
}

/// Shared group references only coordinate labels and fold state. Selection
/// always uses the paired computer and the session key.
pub(crate) fn shared(row: &togle_session::SharedSession) -> (String, &str) {
    if let Some(group) = &row.group {
        let key = if group.kind == togle_session::SharedGroupKind::Everyday {
            "everyday".into()
        } else {
            format!("group:{}", group.member)
        };
        return (key, &group.name);
    }
    if row.folder.is_empty() {
        ("everyday".into(), "Everyday")
    } else {
        (format!("folder:{}", row.folder), &row.folder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn electron_group_marks_use_utf16_and_the_first_letter_or_digit() {
        assert_eq!(letter("... 🚀 10.0"), "1");
        assert_eq!(letter("🧪 élan"), "É");
        assert_eq!(letter("#@"), "?");
        assert_eq!(
            color("project:/home/🧪/école"),
            Color32::from_rgb(182, 216, 108)
        );
    }
}
