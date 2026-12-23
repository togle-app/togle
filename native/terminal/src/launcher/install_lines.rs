//! What a computer without any agent can run to get one, as the makers'
//! own pages give it.
use eframe::egui::{self, FontId, RichText, Ui};
use togle_native_terminal::{
    theme::{palette, semibold},
    ui::{
        AgentMark, Density,
        page::{SmallStyle, Words, small_button},
    },
};
use togle_session::Provider;

const DESK: Density = Density::Desktop;

struct Install {
    provider: Provider,
    maker: &'static str,
    windows: &'static str,
    unix: &'static str,
    page: &'static str,
}

const INSTALLS: [Install; 3] = [
    Install {
        provider: Provider::Claude,
        maker: "Anthropic",
        windows: "irm https://claude.ai/install.ps1 | iex",
        unix: "curl -fsSL https://claude.ai/install.sh | bash",
        page: "https://code.claude.com/docs/en/setup",
    },
    Install {
        provider: Provider::Codex,
        maker: "OpenAI",
        windows: "powershell -ExecutionPolicy ByPass -c \"irm https://chatgpt.com/codex/install.ps1 | iex\"",
        unix: "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
        page: "https://github.com/openai/codex",
    },
    Install {
        provider: Provider::Hermes,
        maker: "Nous Research",
        windows: "iex (irm https://hermes-agent.nousresearch.com/install.ps1)",
        unix: "curl -fsSL https://hermes-agent.nousresearch.com/install.sh | bash",
        page: "https://github.com/NousResearch/hermes-agent",
    },
];

impl Install {
    const fn line(&self) -> &'static str {
        if cfg!(windows) {
            self.windows
        } else {
            self.unix
        }
    }
}

/// The line that installs one agent, its page and a button to copy the line.
pub(super) fn install_line(ui: &mut Ui, provider: Provider) {
    let Some(install) = INSTALLS.iter().find(|row| row.provider == provider) else {
        return;
    };
    let colors = palette(ui.visuals());
    ui.push_id(provider.key(), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            let (place, _) = ui.allocate_exact_size(egui::vec2(15., 15.), egui::Sense::hover());
            AgentMark::from(provider).paint(ui, place, colors.ink);
            ui.label(RichText::new(provider.label()).font(semibold(13.)));
            let maker = format!("by {} ·", install.maker);
            ui.label(RichText::new(maker).size(12.).color(colors.muted));
            ui.hyperlink_to(RichText::new("Its page").size(12.), install.page);
        });
        egui::Frame::NONE
            .fill(colors.bg)
            .stroke(egui::Stroke::new(1_f32, colors.line))
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(9, 6))
            .show(ui, |ui| copy_line(ui, provider, install.line()));
    });
}

fn copy_line(ui: &mut Ui, provider: Provider, line: &str) {
    ui.horizontal(|ui| {
        let room = (ui.available_width() - 76.).max(60.);
        ui.scope(|ui| {
            ui.set_max_width(room);
            let line = RichText::new(line).font(FontId::monospace(12.));
            ui.add(egui::Label::new(line).wrap().selectable(true));
        });
        let id = ui.id().with("copied");
        let now = ui.input(|input| input.time);
        let copied: Option<f64> = ui.data(|data| data.get_temp(id));
        let fresh = copied.is_some_and(|at| now - at < 2.);
        let words = if fresh { "Copied" } else { "Copy" };
        if small_button(ui, DESK, words, SmallStyle::Plain, true)
            .on_hover_text(format!("Copy the line that installs {}", provider.label()))
            .clicked()
        {
            ui.ctx().copy_text(line.into());
            ui.data_mut(|data| data.insert_temp(id, now));
        }
        if fresh {
            let rest = std::time::Duration::from_secs(1);
            ui.ctx().request_repaint_after(rest);
        }
    });
}

/// Shown while no agent is on this computer.
pub(super) fn show(ui: &mut Ui, providers: impl Iterator<Item = Provider>) {
    Words::Note.show(
        ui,
        DESK,
        "No agent installed on this computer. Choose one above to install it and sign in, or install one yourself.",
    );
    for provider in providers {
        ui.add_space(4.);
        install_line(ui, provider);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_provider_has_a_line_and_the_page_of_its_maker() {
        for provider in Provider::ALL {
            let install = INSTALLS
                .iter()
                .find(|row| row.provider == provider)
                .unwrap();
            assert!(install.page.starts_with("https://"));
            for line in [install.windows, install.unix] {
                assert!(line.contains("https://") && !line.contains(['\n', '\r']));
            }
        }
    }
}
