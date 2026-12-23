//! A conversation that Togle does not run on that device: the way to go on with
//! it from here, or the reason why there is none.
use super::{
    ChatControls,
    view::{ChatPane, Pressed},
};
use eframe::egui::Ui;
use togle_native_terminal::ui::{
    Background, ChatHost, Density, Icon, Reopen, ReplyNotice, continue_session, foot_line,
    page::{SmallStyle, Words, small_button},
};
use togle_session::{CliContinuation, CliTakeover, PairedChatAction};

const DESKTOP: Density = Density::Desktop;

/// Who runs the agent of a conversation on that device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::devices) enum RunBy {
    Togle,
    /// A window that Togle did not open.
    Person,
    Nobody,
}

impl ChatControls {
    /// The device can open it in Togle, and nothing ends for that.
    pub fn offer(&self) -> Option<&CliContinuation> {
        let view = &self.view;
        view.continuation.as_ref().filter(|offer| {
            (view.background || !view.working)
                && !view.can_send
                && view.pending.is_empty()
                && offer.valid_for(view.conversation.as_deref())
        })
    }

    /// It opens over there at this moment.
    pub fn opens(&self) -> bool {
        matches!(
            self.doing,
            Some(PairedChatAction::Continue { .. } | PairedChatAction::TakeOver { .. })
        )
    }
}

impl ChatPane<'_> {
    pub(super) fn offer(&self) -> Option<&CliContinuation> {
        self.chat.offer().filter(|_| self.fresh())
    }

    /// Claude Code runs it in a terminal of that device.
    fn takeover(&self) -> Option<&CliTakeover> {
        let view = &self.chat.view;
        let takeover = view.takeover.as_ref();
        takeover.filter(|_| self.fresh() && !view.can_send && view.pending.is_empty())
    }

    /// Whether a card stands in place of the reply box.
    pub(super) fn reopens(&self) -> bool {
        // A question comes first: it says where the answer goes.
        self.offer().is_some() || self.takeover().is_some() && self.chat.view.asks.is_none()
    }

    fn opening(&self) -> bool {
        self.chat.sending || self.chat.opens()
    }

    /// The card itself.
    pub(super) fn reopen(&mut self, ui: &mut Ui, pressed: &mut Pressed) {
        let state = match (self.opening(), self.settled()) {
            (true, _) => Reopen::Running,
            (false, true) => Reopen::Offered,
            (false, false) => Reopen::Waits,
        };
        if let Some(offer) = self.offer() {
            let view = &self.chat.view;
            let host = view.background.then_some(ChatHost {
                name: self.device,
                server: self.server,
                codex: false,
                background: Some(if view.asks.is_some() {
                    Background::Waits
                } else {
                    Background::Runs
                }),
            });
            if continue_session(ui, DESKTOP, host, state, None) {
                let offer = offer.clone();
                pressed.action = Some(PairedChatAction::Continue { offer });
            }
        } else if let Some(takeover) = self.takeover().cloned() {
            self.take_control(ui, takeover, state, pressed);
        }
    }

    fn take_control(
        &mut self,
        ui: &mut Ui,
        takeover: CliTakeover,
        state: Reopen,
        pressed: &mut Pressed,
    ) {
        let device = self.device;
        let conversation = self.chat.view.conversation.as_deref();
        let offered = takeover.offer_for(conversation).is_some();
        // A turn that ended meanwhile needs no question any more.
        self.chat.confirms &= offered && takeover.interrupts;
        let asks = self.chat.confirms && state != Reopen::Running;
        let title = format!("Runs in a terminal on {device}");
        let detail = if state == Reopen::Running {
            format!("Opening this conversation on {device}…")
        } else if !offered {
            "You can take control after its background commands finish.".to_owned()
        } else if asks {
            format!(
                "Taking control stops the current turn on {device} and reopens the saved conversation in Togle."
            )
        } else {
            "Take control ends it there and opens the same conversation in Togle.".to_owned()
        };
        let notice = ReplyNotice {
            icon: Icon::host(self.server),
            title: &title,
            detail: &detail,
        };
        let ready = state == Reopen::Offered;
        let (take, cancel) = notice.show(ui, DESKTOP, |ui| {
            if !offered && state != Reopen::Running {
                return (false, false);
            }
            ui.add_space(4.);
            let button = |ui: &mut Ui, label, style, enabled| {
                small_button(ui, DESKTOP, label, style, enabled).clicked()
            };
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                if asks {
                    let label = "Stop turn and take control";
                    return (
                        button(ui, label, SmallStyle::Main, ready),
                        button(ui, "Cancel", SmallStyle::Quiet, true),
                    );
                }
                let label = match state {
                    Reopen::Running => "Opening…",
                    _ => "Take control",
                };
                (button(ui, label, SmallStyle::Plain, ready), false)
            })
            .inner
        });
        if take && takeover.interrupts && !asks {
            self.chat.confirms = true;
        } else if take {
            self.chat.confirms = false;
            pressed.action = Some(PairedChatAction::TakeOver { takeover });
        } else if cancel {
            self.chat.confirms = false;
        }
    }

    /// Says why nobody can write here.
    pub(super) fn read_only(&self, ui: &mut Ui) {
        let device = self.device;
        let note = match self.run_by {
            RunBy::Person => {
                format!("It runs in its own window on {device}, where it is answered.")
            }
            RunBy::Togle => format!("Remote actions are off on {device}."),
            RunBy::Nobody => {
                format!("Read-only conversation. Continue this session on {device}.")
            }
        };
        foot_line(ui, Words::Note, &note);
    }
}
