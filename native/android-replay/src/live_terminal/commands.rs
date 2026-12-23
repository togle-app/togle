//! A reload may close the window while the paired host keeps the PTY.
//! Keep a receipt from enqueue through the host response. An empty channel
//! alone says nothing about the write currently on the wire.
use super::{Message, SyncSender, TrySendError};
use std::sync::{
    Arc,
    mpsc::{self, Receiver},
};
#[cfg(target_os = "android")]
use std::time::Duration;

type Delivery = (Message, Arc<()>);

pub(super) struct Sender {
    sender: SyncSender<Delivery>,
    outstanding: Arc<()>,
}

pub(super) fn channel(limit: usize) -> (Sender, Receiver<Delivery>) {
    let (sender, receiver) = mpsc::sync_channel(limit);
    (
        Sender {
            sender,
            outstanding: Arc::new(()),
        },
        receiver,
    )
}

impl Sender {
    pub(super) fn try_send(&self, command: Message) -> Result<(), TrySendError<Message>> {
        self.sender
            .try_send((command, self.outstanding.clone()))
            .map_err(|error| match error {
                TrySendError::Full((command, _)) => TrySendError::Full(command),
                TrySendError::Disconnected((command, _)) => TrySendError::Disconnected(command),
            })
    }

    pub(super) fn idle(&self) -> bool {
        Arc::strong_count(&self.outstanding) == 1
    }
}

#[cfg(target_os = "android")]
impl super::LiveTerminal {
    pub(crate) fn can_reload(&self) -> bool {
        !self.editing
            && self.worker.idle()
            && self.pending_input.is_empty()
            && !self.keys.pending()
            && self.input_since.is_none()
            && self.selection.is_none()
            && !self.yolo_control.is_open()
            && self.requested_pane.is_none()
            && self.gesture.is_none()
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
        let (sender, receiver) = channel(1);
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
        drop(receiver);
        assert!(sender.try_send(Message::History(1)).is_err());
        assert!(sender.idle());
    }
}
