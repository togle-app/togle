use crate::services::{CalendarSelection, ServicePanel};
use chrono::DateTime;
use chrono_tz::Tz;
use eframe::egui;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::theme;
use togle_session::{
    Action, AgentProfile, JobRun, Meeting, MeetingAudio, MeetingCalendar, MeetingSource,
    MeetingSourceId, Reply,
};

struct PreparedWith {
    job: u64,
    profile: String,
    folder: PathBuf,
}

/// A question that Geni has not answered yet. Only the connection that asked can get the answer.
struct Waiting {
    meeting: u64,
    ticket: u64,
    connection: u64,
    question: String,
}

#[derive(Default)]
pub struct Preparation {
    meetings: Vec<Meeting>,
    selected: Option<u64>,
    shared: Option<crate::services::SharedEvent>,
    search: String,
    searching: bool,
    timezone: Option<Tz>,
    new_title: Option<String>,
    sources: Vec<MeetingSource>,
    selected_sources: Option<BTreeSet<MeetingSourceId>>,
    refreshed: Option<Instant>,
    profile: String,
    run: Option<JobRun>,
    prepared_with: Option<PreparedWith>,
    error: Option<String>,
    ask: bool,
    question: String,
    share_sources: bool,
    share_transcript: Option<(u64, u64)>,
    share_live: Option<u64>,
    pending: Option<Waiting>,
    recording: Option<(u64, MeetingAudio)>,
    recording_polled: Option<Instant>,
    audio: Option<(u64, MeetingAudio)>,
    show_audio: bool,
    recap_draft: Option<RecapDraft>,
}

struct RecapDraft {
    version: u64,
    text: String,
    follow_ups: String,
}

impl Preparation {
    pub fn has_unfinished_input(&self) -> bool {
        self.new_title.is_some()
            || self.selected_sources.is_some()
            || !self.question.trim().is_empty()
            || self.pending.is_some()
            || self.recap_draft.is_some()
    }

    pub fn is_recording(&self) -> bool {
        self.recording
            .as_ref()
            .is_some_and(|(_, audio)| audio.capturing)
    }

    /// Ends the recording. False leaves it running, so the window must stay.
    pub fn release_microphone(&mut self, client: &mut Client) -> bool {
        let stopped = matches!(client.call(Action::ReleaseMicrophone), Ok(Reply::Ok));
        if stopped {
            self.recording = None;
        } else {
            self.error = Some("Could not stop the microphone. Use Stop mic, then close.".into());
        }
        self.refreshed = None;
        stopped
    }

    pub fn show_agenda(&mut self) {
        self.selected = None;
        self.shared = None;
        self.new_title = None;
        self.selected_sources = None;
        self.ask = false;
        self.question.clear();
        self.recap_draft = None;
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

    pub fn header(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        calendar: &mut ServicePanel,
    ) -> bool {
        self.refresh(ctx, client);
        calendar.refresh_calendar(ctx, client);
        if self
            .shared
            .as_ref()
            .is_some_and(|event| !calendar.current_shared(event))
        {
            self.shared = None;
        }
        if ctx.available_rect().width() >= 680.0 {
            let colors = theme::palette(&ctx.style().visuals);
            let workspace = ctx.available_rect();
            let width = (workspace.width() * 0.30).clamp(292.0, 340.0);
            let panel = egui::SidePanel::left("meeting-browser")
                .exact_width(width)
                .show_separator_line(false)
                .frame(
                    egui::Frame::new()
                        .fill(colors.surface)
                        .inner_margin(egui::Margin::symmetric(12, 14)),
                )
                .show(ctx, |ui| self.agenda(ui, calendar));
            let right = panel.response.rect.right() - 0.5;
            ctx.layer_painter(panel.response.layer_id)
                .with_clip_rect(workspace)
                .line_segment(
                    [
                        egui::pos2(right, workspace.top()),
                        egui::pos2(right, workspace.bottom()),
                    ],
                    egui::Stroke::new(1.0_f32, colors.line),
                );
            self.open_selection(client, ctx, panel.inner);
            return self.display_selection(ctx, client, calendar);
        }

        if self.in_agenda() {
            let selected = egui::CentralPanel::default()
                .show(ctx, |ui| self.agenda(ui, calendar))
                .inner;
            self.open_selection(client, ctx, selected);
            return false;
        }

        egui::TopBottomPanel::top("meeting-preparation").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Agenda").clicked() {
                    self.show_agenda();
                }
                if ui.button("New meeting").clicked() {
                    self.new_meeting();
                }
                if ui.button("Calendars").clicked() {
                    calendar.open_calendar_settings();
                }
            });
            self.show_error(ui);
        });
        self.display_selection(ctx, client, calendar)
    }

    fn display_selection(
        &self,
        ctx: &egui::Context,
        client: &mut Client,
        calendar: &mut ServicePanel,
    ) -> bool {
        if let Some(event) = &self.shared {
            calendar.shared_detail(ctx, client, event);
            false
        } else {
            true
        }
    }

    fn open_selection(
        &mut self,
        client: &mut Client,
        ctx: &egui::Context,
        selection: Option<CalendarSelection>,
    ) {
        match selection {
            Some(CalendarSelection::Shared(event)) => {
                if self.has_unfinished_input() {
                    self.error =
                        Some("Finish the current meeting edits to open a shared brief.".into());
                } else {
                    self.error = None;
                    self.show_agenda();
                    self.shared = Some(event);
                }
            }
            Some(CalendarSelection::Saved(id)) => self.select(id),
            Some(CalendarSelection::Event(event)) => self.open_calendar(client, event),
            None => return,
        }
        ctx.request_repaint();
    }

    fn agenda(
        &mut self,
        ui: &mut egui::Ui,
        calendar: &mut ServicePanel,
    ) -> Option<CalendarSelection> {
        let search_id = ui.id().with("meeting-search-input");
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Meetings").font(theme::display(18.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let new_meeting = ui.button("+ New").on_hover_text("New meeting");
                new_meeting.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "New meeting")
                });
                if new_meeting.clicked() {
                    self.new_meeting();
                }
                let search = togle_native_terminal::ui::ToolbarIcon::search(
                    ui,
                    togle_native_terminal::ui::Density::Desktop,
                    self.searching,
                    "Search meetings",
                );
                if search.clicked() {
                    self.searching = !self.searching;
                    self.search.clear();
                    if self.searching {
                        ui.memory_mut(|memory| memory.request_focus(search_id));
                    }
                }
            });
        });
        ui.add_space(14.0);
        if self.searching {
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .id(search_id)
                    .desired_width(ui.available_width())
                    .char_limit(180)
                    .hint_text("Search meetings"),
            );
            ui.add_space(7.0);
        }
        egui::TopBottomPanel::bottom("meetings-calendar-footer")
            .show_separator_line(false)
            .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                top: 9,
                ..egui::Margin::ZERO
            }))
            .show_inside(ui, |ui| {
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new("Calendars").frame(false))
                        .clicked()
                    {
                        calendar.open_calendar_settings();
                    }
                    calendar.show_scope_dots(ui);
                });
            });
        self.show_error(ui);
        calendar.show_agenda(
            ui,
            &self.meetings,
            self.selected,
            self.shared.as_ref(),
            &self.search,
        )
    }

    fn in_agenda(&self) -> bool {
        self.selected.is_none() && self.new_title.is_none() && self.shared.is_none()
    }

    fn new_meeting(&mut self) {
        self.show_agenda();
        self.new_title = Some(String::new());
    }

    pub fn select(&mut self, id: u64) {
        self.shared = None;
        if self.selected != Some(id) {
            self.selected = Some(id);
            self.new_title = None;
            self.selected_sources = None;
            self.refreshed = None;
            self.run = None;
            self.prepared_with = None;
            self.question.clear();
            self.share_sources = false;
            self.recap_draft = None;
        }
    }

    fn show_error(&self, ui: &mut egui::Ui) {
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }

    fn refresh(&mut self, ctx: &egui::Context, client: &mut Client) {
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
            self.prepared_with = None;
            if (job.is_some()
                || (self.timezone.is_none()
                    && self
                        .meetings
                        .iter()
                        .any(|meeting| meeting.starts_at.is_some())))
                && let Ok(Reply::ScheduledJobs(jobs)) = client.call(Action::ScheduledJobs)
            {
                self.timezone = Some(jobs.timezone.parse().unwrap_or(chrono_tz::UTC));
                if let Some(id) = job {
                    let current = jobs
                        .jobs
                        .into_iter()
                        .find(|job| job.id == id && job.schedule.meeting == self.selected);
                    self.run = current.and_then(|job| {
                        self.prepared_with = Some(PreparedWith {
                            job: id,
                            profile: job.schedule.profile,
                            folder: job.schedule.folder,
                        });
                        job.latest
                    });
                }
            }
        }
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        agents: &[&AgentProfile],
        folder: &str,
    ) -> Option<u64> {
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
            if self.in_agenda() {
                ui.centered_and_justified(|ui| {
                    ui.weak("Select a meeting");
                });
                return;
            }
            let Some(meeting) = self
                .meetings
                .iter()
                .find(|meeting| Some(meeting.id) == self.selected)
            else {
                return;
            };
            ui.label(egui::RichText::new(&meeting.title).font(theme::display(24.0)));
            let zone = self.timezone.unwrap_or(chrono_tz::UTC);
            let calendar = meeting_origin(meeting);
            if let Some(starts) = meeting.starts_at.and_then(|at| DateTime::from_timestamp(at, 0)) {
                ui.weak(format!(
                    "{calendar} · {}",
                    starts.with_timezone(&zone).format("%b %-d, %Y · %-I:%M %p %Z"),
                ));
            } else {
                ui.weak(calendar);
            }
            ui.add_space(6.0);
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
            if !self.ask && client.supports_task_suggestions() {
                let ready = audio.is_some_and(MeetingAudio::can_review_recap);
                if let Some(save) = show_recap(ui, meeting, ready, &mut self.recap_draft) {
                    action = Some(save);
                }
                if self.recap_draft.is_some() {
                    return;
                }
            }
            if ui.selectable_label(self.ask, "Ask Geni").clicked() {
                self.ask = !self.ask;
            }
            if self.ask {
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
                ui.checkbox(&mut self.share_sources, "Include selected preparation sources");
                if let Some(audio) = audio {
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
                            include_sources: self.share_sources,
                            transcript: self.share_transcript.filter(|(id, _)| *id == meeting.id).map(|(_, clip)| clip),
                            live_transcript: self.share_live == Some(meeting.id)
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
            let selected = agents
                .iter()
                .find(|profile| profile.schedule_key() == self.profile);
            ui.horizontal_wrapped(|ui| {
                ui.label("Prepare with");
                egui::ComboBox::from_id_salt("meeting-prep-agent")
                    .selected_text(selected.map_or_else(|| "Choose a profile".into(), |profile| profile.label()))
                    .show_ui(ui, |ui| {
                        for agent in agents {
                            ui.selectable_value(&mut self.profile, agent.schedule_key(), agent.label());
                        }
                    });
                let running = self.run.as_ref().is_some_and(|run| run.state.active());
                if ui
                    .add_enabled(
                        selected.is_some() && !running,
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
                let target = self.prepared_with.as_ref().filter(|target| Some(target.job) == meeting.preparation_job);
                let saved = target.and_then(|target| agents.iter().find(|a| a.schedule_key() == target.profile));
                let running = self.run.as_ref().is_some_and(|run| run.state.active());
                if ui.add_enabled(allow || (saved.is_some() && !running),
                    egui::Checkbox::new(&mut allow, "Allow paired devices to prepare this meeting"))
                    .changed()
                {
                    action = Some(Action::AllowDevicePreparation { id: meeting.id, version: meeting.version, allow });
                }
                if let (Some(target),Some(saved))=(target,saved) {
                    ui.weak(format!("Requests run here with {} in {}. Review each brief here before sharing it.", saved.label(),target.folder.display()));
                    if !self.profile.is_empty() && self.profile != target.profile {
                        ui.weak("Prepare again to use the new profile. You can then allow paired requests again.");
                    }
                } else {
                    ui.weak("The saved profile is unavailable. Prepare again to choose another profile.");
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
                        self.pending = Some(Waiting {
                            meeting: id,
                            ticket,
                            connection: client.generation(),
                            question: std::mem::take(&mut self.question),
                        });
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

    /// Collects an answer that waits. This runs on every frame, whichever page shows.
    pub fn collect(&mut self, ctx: &egui::Context, client: &mut Client) {
        if self.pending.is_none() {
            return;
        }
        let connection = client.generation();
        self.collect_answer(connection, |action| client.call(action));
        ctx.request_repaint_after(Duration::from_millis(350));
    }

    fn collect_answer(
        &mut self,
        connection: u64,
        host: impl FnOnce(Action) -> std::io::Result<Reply>,
    ) {
        let Some(waiting) = self.pending.take() else {
            return;
        };
        let reply = if waiting.connection == connection {
            host(Action::GeniAnswer {
                ticket: waiting.ticket,
            })
        } else {
            Err(std::io::ErrorKind::ConnectionReset.into())
        };
        let problem = match reply {
            Ok(Reply::GeniPending) => {
                self.pending = Some(waiting);
                return;
            }
            Ok(Reply::GeniAnswer(_) | Reply::GeniSaved { .. }) => None,
            Ok(Reply::Error(error)) => Some(error),
            _ => Some("The connection to this computer’s host closed before Geni answered.".into()),
        };
        self.refreshed = None;
        self.error = problem.map(|problem| {
            let place = self
                .meetings
                .iter()
                .find(|meeting| meeting.id == waiting.meeting)
                .map_or_else(String::new, |meeting| format!(" about {}", meeting.title));
            format!(
                "{problem} You asked{place}: “{}” Ask again when you are ready.",
                waiting.question.trim()
            )
        });
    }

    fn save(&mut self, client: &mut Client, action: Action) {
        let saving_recap = matches!(action, Action::SaveMeetingRecap { .. });
        self.error = match client.call(action) {
            Ok(Reply::Meeting(meeting)) => {
                self.select(meeting.id);
                self.new_title = None;
                self.selected_sources = None;
                self.run = None;
                if saving_recap {
                    self.recap_draft = None;
                }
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

fn show_recap(
    ui: &mut egui::Ui,
    meeting: &Meeting,
    ready: bool,
    draft: &mut Option<RecapDraft>,
) -> Option<Action> {
    let Some(editor) = draft.as_mut() else {
        if let Some(recap) = &meeting.recap {
            ui.collapsing("Meeting recap", |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("recap-reading")
                    .max_height(180.0)
                    .show(ui, |ui| {
                        ui.label(&recap.text);
                        if !recap.follow_ups.is_empty() {
                            ui.strong("Suggested tasks");
                            for follow_up in &recap.follow_ups {
                                ui.label(follow_up);
                            }
                        }
                    });
            });
        }
        if ready
            && ui
                .button(if meeting.recap.is_some() {
                    "Edit recap"
                } else {
                    "Review recap"
                })
                .clicked()
        {
            *draft = Some(RecapDraft {
                version: meeting.version,
                text: meeting
                    .recap
                    .as_ref()
                    .map_or_else(String::new, |recap| recap.text.clone()),
                follow_ups: meeting
                    .recap
                    .as_ref()
                    .map_or_else(String::new, |recap| recap.follow_ups.join("\n")),
            });
        }
        return None;
    };
    let mut cancel = false;
    let mut action = None;
    ui.group(|ui| {
        ui.heading("Review meeting recap");
        ui.label("Recap");
        egui::ScrollArea::vertical()
            .id_salt("recap-text")
            .max_height(120.0)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut editor.text)
                        .desired_width(f32::INFINITY)
                        .desired_rows(4)
                        .char_limit(6_000),
                );
            });
        ui.label("Suggested tasks · one per line");
        egui::ScrollArea::vertical()
            .id_salt("recap-follow-ups")
            .max_height(92.0)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut editor.follow_ups)
                        .desired_width(f32::INFINITY)
                        .desired_rows(3)
                        .char_limit(6_020),
                );
            });
        let lines: Vec<_> = editor
            .follow_ups
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        let valid = lines.len() <= 20 && lines.iter().all(|line| line.chars().count() <= 300);
        let current = editor.version == meeting.version;
        if !current {
            ui.colored_label(
                ui.visuals().error_fg_color,
                "This meeting changed. Reopen the recap to review the latest notes.",
            );
        } else if !valid {
            ui.colored_label(
                ui.visuals().error_fg_color,
                "Add up to 20 follow-ups of 300 characters each.",
            );
        } else if !ready {
            ui.weak("Finish recording before saving the recap.");
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    ready && current && valid && !editor.text.trim().is_empty(),
                    egui::Button::new("Save recap"),
                )
                .clicked()
            {
                action = Some(Action::SaveMeetingRecap {
                    id: meeting.id,
                    version: editor.version,
                    text: editor.text.clone(),
                    follow_ups: lines.iter().map(|line| (*line).to_owned()).collect(),
                });
            }
            cancel = ui.button("Cancel").clicked();
        });
    });
    if cancel {
        *draft = None;
    }
    action
}

fn meeting_origin(meeting: &Meeting) -> &'static str {
    if meeting.calendar.is_some() {
        "Calendar event"
    } else {
        "Local meeting"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::GeniResponse;

    fn asked() -> Preparation {
        let meeting = serde_json::from_value(serde_json::json!({
            "id": 7, "version": 1, "title": "Release planning", "sources": []
        }))
        .unwrap();
        Preparation {
            meetings: vec![meeting],
            pending: Some(Waiting {
                meeting: 7,
                ticket: 31,
                connection: 2,
                question: "What is open?".into(),
            }),
            ..Default::default()
        }
    }

    fn answer() -> Reply {
        Reply::GeniAnswer(GeniResponse {
            text: "The release date.".into(),
            screen: None,
            work: None,
        })
    }

    #[test]
    fn an_answer_is_collected_without_the_page_and_frees_the_window() {
        let mut page = asked();
        // No meeting is open: the person works on another page.
        assert!(page.selected.is_none() && page.has_unfinished_input());
        page.collect_answer(2, |action| {
            assert!(matches!(action, Action::GeniAnswer { ticket: 31 }));
            Ok(Reply::GeniPending)
        });
        assert!(page.has_unfinished_input() && page.error.is_none());
        page.collect_answer(2, |_| Ok(answer()));
        assert!(!page.has_unfinished_input() && page.error.is_none());
        page.collect_answer(2, |_| panic!("nothing waits any more"));
    }

    #[test]
    fn a_lost_answer_frees_the_window_and_keeps_the_question_readable() {
        let mut restarted = asked();
        restarted.collect_answer(3, |_| {
            panic!("this ticket belongs to an earlier connection")
        });
        let mut closed = asked();
        closed.collect_answer(2, |_| Err(std::io::ErrorKind::BrokenPipe.into()));
        for page in [restarted, closed] {
            assert!(!page.has_unfinished_input());
            let error = page.error.unwrap();
            assert!(
                error.contains("closed before Geni answered")
                    && error.contains("Release planning")
                    && error.contains("“What is open?”"),
                "{error}"
            );
        }
        let mut refused = asked();
        refused.collect_answer(2, |_| Ok(Reply::Error("Connect an AI model.".into())));
        assert!(!refused.has_unfinished_input());
        assert!(refused.error.unwrap().starts_with("Connect an AI model. "));
    }

    #[test]
    fn typed_words_and_open_forms_hold_the_window_but_an_empty_question_does_not() {
        let mut page = Preparation {
            ask: true,
            ..Default::default()
        };
        assert!(!page.has_unfinished_input());
        page.question = "What did we".into();
        assert!(page.has_unfinished_input());
        page.question.clear();
        page.new_meeting();
        assert!(page.has_unfinished_input());
        page.show_agenda();
        assert!(!page.has_unfinished_input());
        page.recap_draft = Some(RecapDraft {
            version: 1,
            text: String::new(),
            follow_ups: String::new(),
        });
        assert!(page.has_unfinished_input());
    }
}
