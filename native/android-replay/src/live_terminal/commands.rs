//! A reload may close the window while the paired host keeps the PTY.
//! Keep a receipt from enqueue through the host response. An empty channel
//! alone says nothing about the write currently on the wire.
use super::{Message, SyncSender, TrySendError};
use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError,
    mpsc::{self, Receiver},
};
#[cfg(target_os = "android")]
use std::time::Duration;

/// What nobody has to wait for comes without a receipt.
pub(super) type Delivery = (Message, Option<Arc<()>>);

type Call = Box<dyn Fn() + Send>;

/// Ends the wait of a worker that listens to its host. A message in the
/// channel alone would not.
#[derive(Clone, Default)]
pub(super) struct Bell(Arc<Mutex<Option<Call>>>);

impl Bell {
    fn call(&self) -> MutexGuard<'_, Option<Call>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn calls(&self, worker: impl Fn() + Send + 'static) {
        *self.call() = Some(Box::new(worker));
    }

    pub(super) fn ring(&self) {
        if let Some(call) = &*self.call() {
            call();
        }
    }
}

/// Rings when the page is gone.
struct Farewell(Bell);

impl Drop for Farewell {
    fn drop(&mut self) {
        self.0.ring();
    }
}

pub(super) struct Sender {
    sender: SyncSender<Delivery>,
    outstanding: Arc<()>,
    /// The last field, so that the channel is closed when it rings.
    bell: Farewell,
}

pub(super) fn channel(limit: usize, bell: Bell) -> (Sender, Receiver<Delivery>) {
    let (sender, receiver) = mpsc::sync_channel(limit);
    (
        Sender {
            sender,
            outstanding: Arc::new(()),
            bell: Farewell(bell),
        },
        receiver,
    )
}

impl Sender {
    pub(super) fn try_send(&self, command: Message) -> Result<(), TrySendError<Message>> {
        self.deliver(command, Some(self.outstanding.clone()))
    }

    /// A question that changes nothing, so the terminal stays idle meanwhile.
    pub(super) fn ask(&self, question: Message) -> bool {
        self.deliver(question, None).is_ok()
    }

    fn deliver(
        &self,
        command: Message,
        receipt: Option<Arc<()>>,
    ) -> Result<(), TrySendError<Message>> {
        self.sender
            .try_send((command, receipt))
            .map_err(|error| match error {
                TrySendError::Full((command, _)) => TrySendError::Full(command),
                TrySendError::Disconnected((command, _)) => TrySendError::Disconnected(command),
            })?;
        self.bell.0.ring();
        Ok(())
    }

    /// How many commands the host has not answered.
    pub(super) fn waiting(&self) -> usize {
        Arc::strong_count(&self.outstanding) - 1
    }

    pub(super) fn idle(&self) -> bool {
        self.waiting() == 0
    }
}

#[cfg(target_os = "android")]
impl super::LiveTerminal {
    pub(crate) fn can_reload(&self) -> bool {
        !self.editing
            && self.worker.idle()
            && self.typed.keys.is_empty()
            && !self.keys.pending()
            && self.marking.is_none()
            && !self.yolo_control.is_open()
            && self.requested_pane.is_none()
            && self.screen.is_still()
            && self
                .last_edit
                .is_none_or(|last| last.elapsed() >= Duration::from_millis(1400))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reload_waits_for_host_acknowledgement_even_after_a_write_leaves_the_queue() {
        let (sender, receiver) = channel(1, Bell::default());
        assert!(sender.idle());
        assert!(
            sender
                .try_send(Message::Keys {
                    pane: None,
                    bytes: "x".into()
                })
                .is_ok()
        );
        assert!(!sender.idle());
        assert!(matches!(
            sender.try_send(Message::History(3)),
            Err(TrySendError::Full(_))
        ));
        let (_, receipt) = receiver.recv().unwrap();
        assert!(!sender.idle());
        drop(receipt);
        assert!(sender.idle());
        let lines = || Message::Lines {
            pane: None,
            load: togle_native_terminal::canvas::Load {
                rows: 40,
                drawing: None,
            },
        };
        assert!(sender.ask(lines()) && sender.idle());
        assert!(!sender.ask(lines()), "the queue is full");
        receiver.recv().unwrap();
        drop(receiver);
        assert!(sender.try_send(Message::History(1)).is_err());
        assert!(sender.idle());
    }

    #[test]
    fn a_worker_that_listens_to_its_host_hears_of_each_command_and_of_the_end() {
        let bell = Bell::default();
        let (sender, receiver) = channel(2, bell.clone());
        let receiver = Arc::new(Mutex::new(receiver));
        let heard = Arc::new(Mutex::new(Vec::new()));
        let (inbox, log) = (receiver.clone(), heard.clone());
        // Each call finds what it is about.
        bell.calls(move || {
            let came = inbox.lock().unwrap().try_recv();
            log.lock().unwrap().push(came.map(|_| ()));
        });
        assert!(sender.try_send(Message::History(1)).is_ok());
        assert!(sender.ask(Message::History(2)));
        drop(sender);
        let gone = Err(mpsc::TryRecvError::Disconnected);
        assert_eq!(*heard.lock().unwrap(), [Ok(()), Ok(()), gone]);
    }
}
