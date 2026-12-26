//! What a running meeting does with the microphone. The title bar shows it on
//! every page.
use super::Preparation;
use togle_native_host::Client;
use togle_native_terminal::pages::frame::{Call, Microphone};
use togle_session::Action;

impl Preparation {
    /// Someone is in a live meeting. It pauses when its recording ends before
    /// the meeting does.
    pub fn call(&self) -> Option<Call> {
        match self.microphone() {
            Some(Microphone::Paused { .. }) => Some(Call::Paused),
            Some(_) => Some(Call::Running),
            None => self.live.active().then_some(Call::Paused),
        }
    }

    pub fn microphone(&self) -> Option<Microphone> {
        let (_, audio) = self.recording.as_ref()?;
        let stops = audio.can_control;
        Some(match audio.paused {
            _ if self.recording_unknown => Microphone::Unknown,
            true => Microphone::Paused { stops },
            false => Microphone::On { stops },
        })
    }

    pub fn stop_microphone(&mut self, client: &mut Client) {
        if let Some((id, _)) = self.recording {
            self.audio_action(client, id, Action::StopMeetingCapture { id });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_that_does_not_come_leaves_the_state_open() {
        let audio = |paused: bool, control: bool| {
            let audio = serde_json::json!({
                "available": true, "capturing": true, "paused": paused,
                "can_control": control, "clips": [], "notice": null,
            });
            serde_json::from_value(audio).unwrap()
        };
        let mut meeting = Preparation::default();
        assert_eq!((meeting.microphone(), meeting.call()), (None, None));
        meeting.recording = Some((4, audio(false, true)));
        let on = Microphone::On { stops: true };
        assert_eq!(meeting.microphone(), Some(on));
        assert_eq!(meeting.call(), Some(Call::Running));
        meeting.recording = Some((4, audio(true, false)));
        let paused = Microphone::Paused { stops: false };
        assert_eq!(meeting.microphone(), Some(paused));
        assert_eq!(meeting.call(), Some(Call::Paused));
        meeting.recording_unknown = true;
        assert_eq!(meeting.microphone(), Some(Microphone::Unknown));
        assert!(
            meeting.is_recording(),
            "the window still warns before it closes"
        );
    }
}
