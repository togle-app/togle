//! Tasks stay together under the computer that keeps them.
use super::{Density, Icon, agent_row::single_line, glyph::Glyph};
use crate::theme::{palette, semibold};
use egui::{Rect, Sense, Ui, WidgetInfo, WidgetType, pos2, vec2};
use std::cmp::Reverse;

/// The device that keeps a task. The ID separates two devices with one name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskOwner<'a> {
    ThisComputer,
    ThisPhone,
    Paired {
        id: &'a str,
        name: &'a str,
        server: bool,
    },
}

impl<'a> TaskOwner<'a> {
    pub fn paired(self) -> bool {
        matches!(self, Self::Paired { .. })
    }

    fn id(self) -> Option<&'a str> {
        match self {
            Self::Paired { id, .. } => Some(id),
            _ => None,
        }
    }

    pub fn name(self) -> &'a str {
        match self {
            Self::ThisComputer => "This computer",
            Self::ThisPhone => "This phone",
            Self::Paired { name, .. } => name,
        }
    }

    /// The end of a row's spoken label, such as "on this phone".
    pub(super) fn place(self) -> String {
        match self {
            Self::ThisComputer => "on this computer".into(),
            Self::ThisPhone => "on this phone".into(),
            Self::Paired { name, .. } => format!("on {name}"),
        }
    }
}

pub trait OwnedTask {
    fn owner(&self) -> TaskOwner<'_>;
    fn updated_at(&self) -> u64;
}

/// This device leads and the others follow by name. Each group starts with
/// its newest task. Equal times keep the order they arrived in.
pub fn sort_tasks<T: OwnedTask>(rows: &mut [T]) {
    rows.sort_by_cached_key(|row| {
        let owner = match row.owner() {
            TaskOwner::Paired { id, name, .. } => Some((name.to_lowercase(), id.to_owned())),
            _ => None,
        };
        (owner, Reverse(row.updated_at()))
    });
}

/// Draws a heading where a list moves on to another device.
pub struct TaskDevices {
    shown: bool,
    last: Option<Option<String>>,
}

impl TaskDevices {
    /// A list with nothing from another device needs no headings.
    pub fn new(shown: bool) -> Self {
        Self { shown, last: None }
    }

    pub fn heading(&mut self, ui: &mut Ui, density: Density, owner: TaskOwner<'_>) {
        let repeated = self
            .last
            .as_ref()
            .is_some_and(|id| id.as_deref() == owner.id());
        if !self.shown || repeated {
            return;
        }
        let first = self.last.replace(owner.id().map(str::to_owned)).is_none();
        // The icon sits over the status rings and the name over the titles.
        let (height, ring, title, side) = match density {
            Density::Desktop => (26., 20., 39., 14.),
            Density::Touch => (30., 10., 27., 16.),
        };
        if !first {
            ui.add_space(6.);
        }
        let colors = palette(ui.visuals());
        let size = vec2(ui.available_width(), height);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let label = format!("Tasks {}", owner.place());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &label));
        let middle = rect.center().y;
        let icon = Rect::from_center_size(pos2(rect.left() + ring, middle), vec2(side, side));
        match owner {
            TaskOwner::ThisPhone => Glyph::Phone.paint(ui.painter(), icon, colors.muted),
            TaskOwner::ThisComputer => Icon::Computer.paint(ui, icon, colors.muted),
            TaskOwner::Paired { server, .. } => Icon::host(server).paint(ui, icon, colors.muted),
        }
        let left = rect.left() + title;
        single_line(
            ui,
            pos2(left, middle),
            rect.right() - left - 8.,
            owner.name(),
            semibold(12.),
            colors.muted,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Row(&'static str, &'static str, u64);

    impl OwnedTask for Row {
        fn owner(&self) -> TaskOwner<'_> {
            if self.0.is_empty() {
                return TaskOwner::ThisComputer;
            }
            TaskOwner::Paired {
                id: self.0,
                name: self.1,
                server: false,
            }
        }
        fn updated_at(&self) -> u64 {
            self.2
        }
    }

    #[test]
    fn this_device_leads_and_equal_names_stay_apart() {
        let mut rows = [
            Row("b", "Studio", 90),
            Row("z", "laptop", 10),
            Row("", "", 5),
            Row("a", "Studio", 20),
            Row("b", "Studio", 95),
            Row("", "", 7),
            Row("", "", 7),
        ];
        sort_tasks(&mut rows);
        let order: Vec<_> = rows.iter().map(|row| (row.0, row.2)).collect();
        assert_eq!(
            order,
            [
                ("", 7),
                ("", 7),
                ("", 5),
                ("z", 10),
                ("a", 20),
                ("b", 95),
                ("b", 90)
            ]
        );
    }

    #[test]
    fn a_heading_appears_once_for_each_device() {
        for density in [Density::Desktop, Density::Touch] {
            for (shown, expected) in [
                (true, vec!["This computer", "Studio", "Studio"]),
                (false, vec![]),
            ] {
                let ctx = egui::Context::default();
                crate::theme::register_fonts(&ctx);
                let output = ctx.run(Default::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let mut devices = TaskDevices::new(shown);
                        let rows = [
                            Row("", "", 7),
                            Row("", "", 5),
                            Row("a", "Studio", 9),
                            Row("b", "Studio", 9),
                            Row("b", "Studio", 8),
                        ];
                        for row in &rows {
                            devices.heading(ui, density, row.owner());
                        }
                    });
                });
                let words: Vec<_> = output
                    .shapes
                    .iter()
                    .filter_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                        _ => None,
                    })
                    .collect();
                assert_eq!(words, expected, "{density:?}");
            }
        }
    }
}
