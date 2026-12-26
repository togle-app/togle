//! What the host keeps about Geni on this computer: whether it is on, whether
//! it offers ideas, and how much of a plan it leaves alone.
use crate::launcher::refresh::{Errand, Line, Watch};
use std::time::Duration;
use togle_native_host::Client;
use togle_session::{
    Action, Reply,
    geni_manage::{Command, Control, Suggestions},
};

/// Another window can change it as well.
const AGAIN: Duration = Duration::from_secs(5);
const UNCLEAR: &str = "Togle did not confirm this change. Check it and try again.";

#[derive(Default)]
pub(in crate::launcher) struct GeniControl {
    /// What the host said last.
    known: Option<Control>,
    /// The same with every change that is on its way.
    shown: Option<Control>,
    line: Line,
    sent: Vec<(Command, Errand)>,
    generation: u64,
    reads: Watch,
    pub problem: Option<String>,
}

/// How the page looks once the host took this change.
fn changed(mut control: Control, command: &Command) -> Control {
    match command {
        Command::Enable { on } => control.enabled = *on,
        Command::Suggest { on: false } => control.suggestions = Suggestions::Off,
        Command::Suggest { on: true } if !control.suggestions.on() => {
            control.suggestions = Suggestions::Ready;
        }
        Command::Reserve { percent } => control.reserve = *percent,
        Command::Workers { access } => control.workers = *access,
        _ => {}
    }
    control
}

impl GeniControl {
    /// Nothing from a host that can't keep it.
    pub fn read(&mut self, client: &mut Client) -> Option<&Control> {
        if self.generation != client.generation() {
            *self = Self {
                generation: client.generation(),
                problem: (!self.sent.is_empty()).then(|| UNCLEAR.into()),
                ..Self::default()
            };
        }
        if !client.supports_geni_control() {
            return None;
        }
        let ask = || Action::GeniManage {
            command: Command::Status,
        };
        self.settle(client);
        // What the host says before it took them all is old.
        if self.sent.is_empty()
            && let Some(Ok(Reply::GeniManage(view))) = self.reads.look(client, AGAIN, ask)
        {
            self.known = Some(view.control);
        }
        self.show();
        self.shown.as_ref()
    }

    fn show(&mut self) {
        let sent = self.sent.iter().map(|(command, _)| command);
        self.shown = self.known.clone().map(|known| sent.fold(known, changed));
    }

    /// The page shows the change at once. It goes back when the host refuses.
    pub fn change(&mut self, client: &mut Client, command: Command) {
        self.problem = None;
        self.reads.known();
        let action = Action::GeniManage {
            command: command.clone(),
        };
        self.sent.push((command, self.line.ask(client, action)));
        self.settle(client);
    }

    /// Takes the answers in the order of the changes.
    fn settle(&mut self, client: &Client) {
        while let Some((_, errand)) = self.sent.first() {
            let Some(reply) = errand.take(client) else {
                return;
            };
            self.sent.remove(0);
            self.reads.known();
            match reply {
                Ok(Reply::GeniManage(view)) => self.known = Some(view.control),
                Ok(Reply::Error(error)) => self.problem = Some(error),
                _ => {
                    self.problem = Some(UNCLEAR.into());
                    self.reads.again();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up_host::Held;
    use togle_session::geni_manage::View;

    /// What the page shows once every change has its answer.
    fn settled(control: &mut GeniControl, client: &Client) -> Control {
        Held::until(|| {
            control.settle(client);
            control.sent.is_empty().then_some(())
        });
        control.show();
        control.shown.clone().unwrap()
    }

    #[test]
    fn a_choice_shows_at_once_and_goes_back_when_the_host_refuses() {
        let host = Held::start(|action| {
            let Action::GeniManage { command } = action else {
                panic!("nobody asked for this")
            };
            let mut view = View::default();
            view.control.reserve = 30;
            match command {
                Command::Reserve { percent: 30 } => {}
                Command::Enable { on: false } => return Some(Reply::Error("Not now.".into())),
                Command::Suggest { on: true } => view.control.suggestions = Suggestions::Limited,
                _ => return None,
            }
            Some(Reply::GeniManage(Box::new(view)))
        });
        let (mut client, _window) = host.client();
        let mut control = GeniControl {
            known: Some(Control::default()),
            ..GeniControl::default()
        };
        control.change(&mut client, Command::Reserve { percent: 30 });
        control.change(&mut client, Command::Enable { on: false });
        control.change(&mut client, Command::Suggest { on: true });
        control.show();
        let shown = control.shown.clone().unwrap();
        assert_eq!((shown.reserve, shown.enabled), (30, false));
        assert_eq!(shown.suggestions, Suggestions::Ready);
        assert_eq!(control.known, Some(Control::default()));
        host.hold(false);
        let shown = settled(&mut control, &client);
        assert_eq!((shown.reserve, shown.enabled), (30, true));
        assert_eq!(shown.suggestions, Suggestions::Limited);
        assert_eq!(control.problem.as_deref(), Some("Not now."));
        assert_eq!(host.asked(), ["GeniManage"; 3]);

        // The host is gone before it answers.
        control.change(&mut client, Command::Reserve { percent: 50 });
        assert_eq!(settled(&mut control, &client).reserve, 30);
        assert_eq!(control.problem.as_deref(), Some(UNCLEAR));
    }
}
