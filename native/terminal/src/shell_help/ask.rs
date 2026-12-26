//! A shell with the way to its computer. The host there reads a whole terminal
//! for an answer, and the window goes on meanwhile.
use crate::{Pane, terminal_pane::Screen};
use eframe::egui::{Context, Rect, Ui};
use std::sync::mpsc::sync_channel;
use togle_native_host::Client;
use togle_native_terminal::{
    Frame,
    port_help::{Answer, Prompt},
};
use togle_session::{
    Action, Reply,
    shell::{Help, Helped, UNCLEAR},
};

/// The answer in the reply of a host, if there is one.
pub(crate) fn helped(reply: Reply, help: Help) -> Option<Helped> {
    let said = match reply {
        Reply::ShellOutput(output) => Helped::Output(output),
        Reply::PortConflict(conflict) => Helped::Port(conflict),
        Reply::Ok => Helped::Typed,
        _ => return None,
    };
    said.to(help)
}

/// A shell in a pane, on this computer or on a paired one.
pub(crate) trait Shell: Prompt {
    /// Another one for each terminal of the window. None before it opened.
    fn number(&self) -> Option<u64>;
    /// Its host answers questions about a shell. An older one doesn't.
    fn able(&self) -> bool;
    /// The program is there and takes keys.
    fn runs(&self) -> bool;
    fn screen(&self) -> &Screen;

    /// The room for what stands over the screen, and the height of its foot.
    fn free(&self) -> Option<(Rect, f32)> {
        self.screen().room().filter(|_| self.runs())
    }
}

/// A shell of this computer.
pub(crate) struct Here<'a> {
    pub pane: &'a mut Pane,
    pub client: &'a Client,
}

impl Shell for Here<'_> {
    fn number(&self) -> Option<u64> {
        self.pane.live.as_ref().map(|live| live.session)
    }

    fn able(&self) -> bool {
        let live = self.pane.live.as_ref();
        live.is_some_and(|live| live.client.supports_shell_output())
    }

    fn runs(&self) -> bool {
        self.pane.runs()
    }

    fn screen(&self) -> &Screen {
        self.pane.screen()
    }
}

impl Prompt for Here<'_> {
    fn newest(&self) -> Option<(u64, &Frame)> {
        self.pane.newest()
    }

    fn cursor_end(&self, ui: &Ui) -> Option<f32> {
        self.newest()?;
        self.pane.screen().cursor_end(ui)
    }

    fn typing(&self) -> bool {
        self.pane.typing()
    }

    fn lend(&mut self) -> bool {
        self.pane.lend()
    }

    fn ask(&mut self, ctx: &Context, help: Help) -> Answer {
        let (tell, answer) = sync_channel(1);
        let Some(session) = self.number() else {
            return answer;
        };
        let action = match help {
            Help::Output => Action::ShellOutput { session },
            Help::Port => Action::PortConflict { session },
            Help::Free { number, port } => Action::TypeFreePort {
                session,
                number,
                port,
            },
        };
        let (ctx, endpoint) = (ctx.clone(), self.client.endpoint().to_owned());
        // Without a thread the answer is that there is none.
        let _ = std::thread::Builder::new()
            .name("togle-shell".into())
            .spawn(move || {
                let reply = Client::connect(&endpoint).and_then(|mut client| client.call(action));
                let said = match reply {
                    Ok(Reply::Error(error)) => Err(error),
                    Ok(reply) => helped(reply, help).ok_or_else(|| UNCLEAR.to_owned()),
                    Err(error) => Err(error.to_string()),
                };
                let _ = tell.send(said);
                ctx.request_repaint();
            });
        answer
    }
}
