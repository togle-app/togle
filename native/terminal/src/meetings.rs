use eframe::egui;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_session::{
    Action, AgentProfile, JobRun, Meeting, MeetingAudio, MeetingCalendar, MeetingSource,
    MeetingSourceId, Provider, Reply,
};

#[derive(Default)]
pub struct Preparation {
    meetings: Vec<Meeting>,
    selected: Option<u64>,
    new_title: Option<String>,
    sources: Vec<MeetingSource>,
    selected_sources: Option<BTreeSet<MeetingSourceId>>,
    refreshed: Option<Instant>,
    profile: String,
    run: Option<JobRun>,
    error: Option<String>,
    ask: bool,
    question: String,
    share_sources: bool,
    share_transcript: Option<(u64, u64)>,
    share_live: Option<u64>,
    pending: Option<(u64, u64)>,
    recording: Option<(u64, MeetingAudio)>,
    recording_polled: Option<Instant>,
    audio: Option<(u64, MeetingAudio)>,
    show_audio: bool,
}

impl Preparation {
    pub fn show_agenda(&mut self) {
        self.selected = None;
        self.new_title = None;
        self.selected_sources = None;
        self.ask = false;
    }

    pub fn recording_indicator(&mut self, ui: &mut egui::Ui, client: &mut Client) {
        let Some((id, audio)) = self.recording.as_ref() else {
            return;
        };
        let id = *id;
        let interval = Duration::from_millis(350);
        ui.ctx().request_repaint_after(interval);
        if self
            .recording_polled
            .is_none_or(|last| last.elapsed() >= interval)
        {
            self.recording_polled = Some(Instant::now());
            match client.call(Action::MeetingAudio { id }) {
                Ok(Reply::MeetingAudio(status)) => self.set_audio(id, status),
                _ => {
                    ui.colored_label(ui.visuals().error_fg_color, "Microphone status unavailable");
                    return;
                }
            }
        } else if !audio.capturing {
            self.recording = None;
        }
        if let Some((id, audio)) = &self.recording {
            ui.colored_label(
                ui.visuals().error_fg_color,
                if audio.paused {
                    "Mic paused"
                } else {
                    "Mic capture on"
                },
            );
            if ui
                .add_enabled(audio.can_control, egui::Button::new("Stop mic"))
                .clicked()
            {
                self.audio_action(client, *id, Action::StopMeetingCapture { id: *id });
            }
        }
    }

    pub fn open_calendar(&mut self, client: &mut Client, calendar: MeetingCalendar) {
        self.save(
            client,
            Action::SaveMeeting {
                id: None,
                version: None,
                title: String::new(),
                starts_at: None,
                calendar: Some(calendar),
            },
        );
    }

    pub fn header(&mut self, ctx: &egui::Context, client: &mut Client) -> bool {
        let interval = Duration::from_secs(1);
        ctx.request_repaint_after(interval);
        if self.refreshed.is_none_or(|last| last.elapsed() >= interval) {
            self.refreshed = Some(Instant::now());
            if let Ok(Reply::Meetings(meetings)) = client.call(Action::Meetings) {
                self.meetings = meetings;
            }
            if let Some(id) = self.selected
                && let Ok(Reply::Meeting(detail)) = client.call(Action::Meeting { id })
                && let Some(meeting) = self.meetings.iter_mut().find(|meeting| meeting.id == id)
            {
                *meeting = detail;
            }
            if let Some(id) = self.selected
                && let Ok(Reply::MeetingAudio(audio)) = client.call(Action::MeetingAudio { id })
            {
                self.set_audio(id, audio);
            }
            let job = self
                .meetings
                .iter()
                .find(|meeting| Some(meeting.id) == self.selected)
                .and_then(|meeting| meeting.preparation_job);
            if let Some(id) = job
                && let Ok(Reply::ScheduledJobs(jobs)) = client.call(Action::ScheduledJobs)
            {
                self.run = jobs
                    .jobs
                    .into_iter()
                    .find(|job| job.id == id)
                    .and_then(|job| job.latest);
            }
        }
        egui::TopBottomPanel::top("meeting-preparation").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(
                        self.selected.is_none() && self.new_title.is_none(),
                        "Agenda",
                    )
                    .clicked()
                {
                    self.show_agenda();
                }
                if ui.button("New meeting").clicked() {
                    self.selected = None;
                    self.selected_sources = None;
                    self.new_title = Some(String::new());
                    self.ask = false;
                }
                if !self.meetings.is_empty() {
                    egui::ComboBox::from_id_salt("meeting-list")
                        .selected_text(
                            self.meetings
                                .iter()
                                .find(|meeting| Some(meeting.id) == self.selected)
                                .map_or("Prepared meetings", |meeting| meeting.title.as_str()),
                        )
                        .show_ui(ui, |ui| {
                            for meeting in &self.meetings {
                                if ui
                                    .selectable_value(
                                        &mut self.selected,
                                        Some(meeting.id),
                                        &meeting.title,
                                    )
                                    .clicked()
                                {
                                    self.new_title = None;
                                    self.selected_sources = None;
                                    self.refreshed = None;
                                    self.run = None;
                                    self.question.clear();
                                    self.share_sources = false;
                                }
                            }
                        });
                }
            });
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
        });
        self.selected.is_some() || self.new_title.is_some()
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        profiles: &[AgentProfile],
        folder: &str,
    ) -> Option<u64> {
        self.poll_geni(client);
        let mut action = None;
        let mut audio_action = None;
        let mut open_run = None;
        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(title) = &mut self.new_title {
                ui.heading("New meeting");
                ui.add(egui::TextEdit::singleline(title).hint_text("Meeting title"));
                if ui
                    .add_enabled(
                        !title.trim().is_empty(),
                        egui::Button::new("Create preparation"),
                    )
                    .clicked()
                {
                    action = Some(Action::SaveMeeting {
                        id: None,
                        version: None,
                        title: title.clone(),
                        starts_at: None,
                        calendar: None,
                    });
                }
                return;
            }
            let Some(meeting) = self
                .meetings
                .iter()
                .find(|meeting| Some(meeting.id) == self.selected)
            else {
                return;
            };
            ui.heading(&meeting.title);
            let audio = self.audio.as_ref()
                .filter(|(id, audio)| *id == meeting.id && audio.available)
                .map(|(_, audio)| audio);
            if let Some(audio) = audio {
                if ui.selectable_label(self.show_audio, "Meeting audio").clicked() {
                    self.show_audio = !self.show_audio;
                }
                if self.show_audio {
                    ui.label("Start after everyone agrees. Live captions send microphone audio to OpenAI.");
                    let id = meeting.id;
                    ui.horizontal_wrapped(|ui| {
                        if !audio.capturing && ui.button("Start recording").clicked() {
                            audio_action = Some((id, Action::StartMeetingCapture { id, live: false }));
                        }
                        if !audio.capturing && ui.button("Start with live captions").clicked() {
                            audio_action = Some((id, Action::StartMeetingCapture { id, live: true }));
                        }
                        if audio.can_control
                            && ui.button(if audio.paused { "Resume mic" } else { "Pause mic" }).clicked()
                        {
                            audio_action = Some((id, Action::PauseMeetingCapture { id, paused: !audio.paused }));
                        }
                    });
                    if let Some(notice) = &audio.notice {
                        ui.label(notice);
                    }
                    egui::ScrollArea::vertical().id_salt("meeting-audio").max_height(210.0).show(ui, |ui| {
                        if let Some(live) = &audio.live_transcript {
                            ui.strong("Live captions");
                            if live.is_empty() {
                                ui.weak("Waiting for speech");
                            } else {
                                ui.label(live);
                            }
                        }
                        for clip in &audio.clips {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(format!("Recording {} · {} s", clip.id, clip.seconds));
                                if audio.playing == Some(clip.id) {
                                    if ui.add_enabled(audio.can_stop_playback, egui::Button::new("Stop playback")).clicked() {
                                        audio_action = Some((id, Action::StopMeetingPlayback { id }));
                                    }
                                } else if ui.add_enabled(clip.seconds > 0 && !audio.capturing && audio.playing.is_none(), egui::Button::new("Play")).clicked() {
                                    audio_action = Some((id, Action::PlayMeetingClip { id, clip: clip.id }));
                                }
                                if clip.transcribing {
                                    ui.spinner();
                                } else if clip.transcript.is_none()
                                    && ui.add_enabled(clip.seconds > 0, egui::Button::new("Transcribe with OpenAI")).clicked()
                                {
                                    audio_action = Some((id, Action::TranscribeMeetingClip { id, clip: clip.id }));
                                }
                            });
                            if let Some(transcript) = &clip.transcript {
                                if clip.live_caption {
                                    ui.strong("Live captions from this recording onward");
                                }
                                ui.label(transcript);
                            }
                        }
                    });
                }
            }
            if ui.selectable_label(self.ask, "Ask Geni").clicked() {
                self.ask = !self.ask;
            }
            if self.ask {
                #[cfg(feature = "voice")]
                if meeting.share_chat {
                    let mut allow = meeting.device_captions;
                    if ui.checkbox(&mut allow, "Allow live captions from paired phones")
                        .on_hover_text("When a person starts captions on their phone, its microphone audio goes to the configured transcription provider.")
                        .changed()
                    {
                        action = Some(Action::AllowDeviceCaptions { id: meeting.id, version: meeting.version, allow });
                    }
                }
                if meeting.calendar.is_some() {
                    let mut share_chat = meeting.share_chat;
                    let can_share = !meeting.geni_private_sources || meeting.geni_history.is_empty();
                    if ui.add_enabled(
                        self.pending.is_none() && (can_share || share_chat),
                        egui::Checkbox::new(&mut share_chat, "Share this Geni conversation with paired calendar devices"),
                    ).on_disabled_hover_text("This conversation contains private meeting context.").changed() {
                        action = Some(Action::ShareMeetingChat { id: meeting.id, version: meeting.version, share: share_chat });
                    }
                }
                egui::ScrollArea::vertical()
                    .id_salt("private-meeting-chat")
                    .max_height((ui.available_height() - 85.0).max(80.0))
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for message in &meeting.geni_history {
                            ui.strong(if message.user { "You" } else { "Geni" });
                            ui.label(&message.text);
                        }
                    });
                if !meeting.share_chat {
                    ui.checkbox(
                        &mut self.share_sources,
                        "Include selected preparation sources",
                    );
                }
                if let Some(audio) = audio.filter(|_| !meeting.share_chat) {
                    if audio.live_transcript.as_ref().is_some_and(|text| !text.is_empty()) {
                        let mut include_live = self.share_live == Some(meeting.id);
                        ui.checkbox(&mut include_live, "Include live transcript");
                        self.share_live = include_live.then_some(meeting.id);
                    }
                    let mut clip = self.share_transcript.filter(|(id, _)| *id == meeting.id).map(|(_, clip)| clip);
                    if audio.clips.iter().any(|clip| clip.transcript.is_some()) {
                        egui::ComboBox::from_id_salt(("meeting-transcript", meeting.id))
                            .selected_text(clip.map_or_else(|| "Choose transcript to include".into(), |id| format!("Recording {id} transcript")))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut clip, None, "No transcript");
                                for recording in audio.clips.iter().filter(|clip| clip.transcript.is_some()) {
                                    let label = if recording.live_caption {
                                        format!("Live captions starting at recording {}", recording.id)
                                    } else {
                                        format!("Recording {}", recording.id)
                                    };
                                    ui.selectable_value(&mut clip, Some(recording.id), label);
                                }
                            });
                        self.share_transcript = clip.map(|clip| (meeting.id, clip));
                    }
                }
                ui.horizontal(|ui| {
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut self.question)
                            .desired_width((ui.available_width() - 60.0).max(100.0))
                            .hint_text("Ask about this meeting"),
                    );
                    let enter =
                        edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    let can_send = self.pending.is_none() && !self.question.trim().is_empty();
                    if (ui
                        .add_enabled(can_send, egui::Button::new("Send"))
                        .clicked()
                        || enter)
                        && can_send
                    {
                        action = Some(Action::AskMeetingGeni {
                            id: meeting.id,
                            text: self.question.clone(),
                            include_sources: !meeting.share_chat && self.share_sources,
                            transcript: self.share_transcript.filter(|(id, _)| !meeting.share_chat && *id == meeting.id).map(|(_, clip)| clip),
                            live_transcript: !meeting.share_chat && self.share_live == Some(meeting.id)
                                && audio.is_some_and(|audio| audio.live_transcript.is_some()),
                        });
                    }
                });
                return;
            }
            if ui.button("Choose sources").clicked() {
                match client.call(Action::MeetingSources) {
                    Ok(Reply::MeetingSources(sources)) => {
                        self.sources = sources;
                        self.selected_sources = Some(
                            meeting
                                .sources
                                .iter()
                                .map(|source| source.id.clone())
                                .collect(),
                        );
                    }
                    _ => self.error = Some("Could not load preparation sources.".into()),
                }
            }
            if let Some(selected) = &mut self.selected_sources {
                ui.group(|ui| {
                    if self.sources.is_empty() {
                        ui.label("Run an agent or check an inbox to add it as a source.");
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("preparation-sources")
                        .max_height(220.0)
                        .show(ui, |ui| {
                            for source in &self.sources {
                                let mut checked = selected.contains(&source.id);
                                if ui.checkbox(&mut checked, &source.label).changed() {
                                    if checked {
                                        selected.insert(source.id.clone());
                                    } else {
                                        selected.remove(&source.id);
                                    }
                                }
                            }
                        });
                    if ui.button("Save sources").clicked() {
                        action = Some(Action::SetMeetingSources {
                            id: meeting.id,
                            version: meeting.version,
                            sources: selected.iter().cloned().collect(),
                        });
                    }
                });
            } else {
                for source in &meeting.sources {
                    ui.label(&source.label);
                }
            }
            ui.separator();
            let agents: Vec<_> = profiles
                .iter()
                .filter(|profile| profile.provider == Provider::Codex)
                .collect();
            let selected = agents
                .iter()
                .find(|profile| profile.id == self.profile)
                .map_or("Choose a profile", |profile| profile.name.as_str());
            ui.horizontal_wrapped(|ui| {
                ui.label("Prepare with");
                egui::ComboBox::from_id_salt("meeting-prep-agent")
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        for agent in &agents {
                            ui.selectable_value(&mut self.profile, agent.id.clone(), &agent.name);
                        }
                    });
                let running = self.run.as_ref().is_some_and(|run| run.state.active());
                if ui
                    .add_enabled(
                        !self.profile.is_empty() && !running,
                        egui::Button::new("Prepare meeting"),
                    )
                    .on_hover_text("Send the selected source summaries to this profile")
                    .clicked()
                {
                    action = Some(Action::PrepareMeeting {
                        id: meeting.id,
                        version: meeting.version,
                        profile: self.profile.clone(),
                        folder: PathBuf::from(folder),
                    });
                }
                if let Some(run) = &self.run {
                    if let Some(notice) = &run.notice {
                        ui.small(notice);
                    }
                    if let Some(id) = run.session
                        && ui.button("Open run").clicked()
                    {
                        open_run = Some(id);
                    }
                }
            });
            if meeting.calendar.is_some() && meeting.preparation_current {
                let mut allow = meeting.device_preparation;
                if ui.checkbox(&mut allow, "Allow paired devices to prepare this meeting")
                    .on_hover_text("Reuses the selected sources and agent profile. Review the new preparation here before sharing it.")
                    .changed()
                {
                    action = Some(Action::AllowDevicePreparation { id: meeting.id, version: meeting.version, allow });
                }
            }
            if let Some(answer) = &meeting.preparation {
                ui.separator();
                if meeting.calendar.is_some() {
                    let label = if meeting.share_preparation {
                        "Stop sharing preparation"
                    } else {
                        "Share preparation with paired devices"
                    };
                    if ui.button(label).on_hover_text("Includes a preparation excerpt for devices with access to this project calendar.").clicked() {
                        action = Some(Action::ShareMeetingPreparation {
                            id: meeting.id,
                            version: meeting.version,
                            share: !meeting.share_preparation,
                        });
                    }
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.label(answer);
                });
            }
        });
        if let Some((id, action)) = audio_action {
            self.audio_action(client, id, action);
            ctx.request_repaint();
        }
        if let Some(action) = action {
            if let Action::AskMeetingGeni { id, .. } = &action {
                let id = *id;
                self.error = match client.call(action) {
                    Ok(Reply::GeniTicket(ticket)) => {
                        self.pending = Some((id, ticket));
                        self.question.clear();
                        None
                    }
                    Ok(Reply::Error(error)) => Some(error),
                    _ => Some("Could not start the meeting question.".into()),
                };
            } else {
                self.save(client, action);
            }
            ctx.request_repaint();
        }
        open_run
    }

    fn set_audio(&mut self, id: u64, audio: MeetingAudio) {
        if self
            .recording
            .as_ref()
            .is_some_and(|(active, _)| *active == id)
        {
            self.recording = audio.capturing.then(|| (id, audio.clone()));
        }
        if self.selected == Some(id) {
            self.audio = Some((id, audio));
        }
    }

    fn audio_action(&mut self, client: &mut Client, id: u64, action: Action) {
        let start = matches!(action, Action::StartMeetingCapture { .. });
        self.error = match client.call(action) {
            Ok(Reply::MeetingAudio(audio)) => {
                if start && audio.capturing {
                    self.recording = Some((id, audio.clone()));
                    self.recording_polled = None;
                }
                self.set_audio(id, audio);
                None
            }
            Ok(Reply::Error(error)) => Some(error),
            _ => Some("Could not update meeting audio.".into()),
        };
        self.refreshed = None;
    }

    fn poll_geni(&mut self, client: &mut Client) {
        let Some((id, ticket)) = self.pending else {
            return;
        };
        match client.call(Action::GeniAnswer { ticket }) {
            Ok(Reply::GeniPending) => return,
            Ok(Reply::GeniAnswer(_)) => {
                self.refreshed = None;
                if self.selected == Some(id) {
                    self.error = None;
                }
            }
            Ok(Reply::Error(error)) if self.selected == Some(id) => self.error = Some(error),
            _ if self.selected == Some(id) => {
                self.error = Some("Could not read the meeting reply.".into())
            }
            _ => {}
        }
        self.pending = None;
    }

    fn save(&mut self, client: &mut Client, action: Action) {
        self.error = match client.call(action) {
            Ok(Reply::Meeting(meeting)) => {
                self.selected = Some(meeting.id);
                self.new_title = None;
                self.selected_sources = None;
                self.run = None;
                None
            }
            Ok(Reply::JobRun(run)) => {
                self.run = Some(run);
                None
            }
            Ok(Reply::Error(error)) => Some(error),
            _ => Some("Could not update the meeting.".into()),
        };
        self.refreshed = None;
    }
}
