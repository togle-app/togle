mod agenda;
use crate::{jobs::account_name, services::ServicePanel};
use agenda::Key as CalendarSelection;
use chrono::DateTime;
use chrono_tz::Tz;
use eframe::egui;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::ui::{
    Density, Listed, StartPane,
    meetings::{AgendaEvent, CallButton, MeetingEvent, MeetingHead, Tint, meeting_column},
    page::{ButtonStyle, Field, actions, button},
    task_list::ListPane,
    toast,
};
use togle_session::planner::{PlannerCommand, PlannerResult};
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
    browser: agenda::Browser,
    /// The place beside the list, from `header` to `show` of one frame.
    pane: Option<ListPane>,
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
    #[cfg_attr(not(windows), allow(dead_code))]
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
        self.browser.refresh_search(ctx, client);
        let page = ctx.available_rect();
        let mut pane = ListPane::meetings(ctx, !self.in_agenda());
        let alone = pane.alone();
        let before = self.selected;
        let list = pane.list(ctx, |ui| self.agenda(ui, calendar, !alone));
        let listed = list.is_some();
        self.open_selection(client, ctx, list.flatten());
        // A meeting that opened just now is read before its page shows.
        self.refresh(ctx, client);
        if !listed || self.selected != before {
            // Only the row of a meeting knows its calendar and its guests.
            let calendars = calendar.calendars();
            self.browser
                .prepare(&self.meetings, &calendars, self.selected);
        }
        self.show_error(ctx, page);
        let Some(event) = &self.shared else {
            self.pane = Some(pane);
            return true;
        };
        let back = pane.details(ctx, |ui| calendar.shared_detail(ui, client, event, alone));
        if back == Some(true) {
            self.show_agenda();
            ctx.request_repaint();
        }
        false
    }

    fn open_selection(
        &mut self,
        client: &mut Client,
        ctx: &egui::Context,
        selection: Option<CalendarSelection>,
    ) {
        let Some(selection) = selection else { return };
        if self.has_unfinished_input() {
            self.error = Some("Finish the current meeting edits before switching meetings.".into());
            return;
        }
        self.error = None;
        match selection {
            CalendarSelection::Shared(event) => {
                self.show_agenda();
                self.shared = Some(event);
            }
            CalendarSelection::Saved(id) => self.select(id),
            CalendarSelection::Event(event) => self.open_calendar(client, event),
            CalendarSelection::Direct(event) => {
                if !client.supports_meeting_planner() {
                    self.error =
                        Some("Reconnect to the calendar and open this event again.".into());
                    return;
                }
                let command = PlannerCommand::Open {
                    event: event.clone(),
                };
                match client.call(Action::Planner { command }) {
                    Ok(Reply::Planner(PlannerResult::Saved(Some(meeting))))
                        if meeting.direct.as_ref() == Some(&event) =>
                    {
                        self.select(meeting.id);
                        self.refreshed = None;
                    }
                    Ok(Reply::Error(message)) => self.error = Some(message),
                    _ => self.error = Some("Could not open this calendar event.".into()),
                }
            }
        }
        ctx.request_repaint();
    }

    fn agenda(
        &mut self,
        ui: &mut egui::Ui,
        calendar: &mut ServicePanel,
        wide: bool,
    ) -> Option<CalendarSelection> {
        let checks = calendar.agenda_checks(self.shared.is_some(), self.meetings.is_empty());
        let mut asked = None;
        let calendars = calendar.calendars();
        let rows = self
            .browser
            .prepare(&self.meetings, &calendars, self.selected);
        if wide
            && self.in_agenda()
            && !self.has_unfinished_input()
            && let Some(id) = self.browser.initial(&rows, calendars.clock)
        {
            self.select(id);
        }
        let selection = self
            .selected
            .map(CalendarSelection::Saved)
            .or_else(|| self.shared.clone().map(CalendarSelection::Shared));
        let above = |ui: &mut egui::Ui| asked = checks.show(ui);
        let chosen = self
            .browser
            .show(ui, &rows, &calendars, selection.as_ref(), above);
        if let Some(prompt) = asked {
            calendar.ask_geni(prompt);
        }
        match chosen? {
            AgendaEvent::New => self.new_meeting(),
            AgendaEvent::Calendars => calendar.open_calendar_settings(),
            AgendaEvent::Open(key) => return Some(key),
            _ => {}
        }
        None
    }

    fn in_agenda(&self) -> bool {
        self.selected.is_none() && self.new_title.is_none() && self.shared.is_none()
    }

    fn new_meeting(&mut self) {
        self.draft_meeting(String::new());
    }

    pub fn draft_meeting(&mut self, title: String) {
        if self.has_unfinished_input() {
            self.error = Some("Finish your meeting edits before creating another.".into());
            return;
        }
        self.show_agenda();
        self.new_title = Some(title);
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

    /// Stands over the page, so it pushes nothing down.
    fn show_error(&mut self, ctx: &egui::Context, page: egui::Rect) {
        let id = egui::Id::new("meeting-message");
        if let Some(error) = &self.error
            && toast(ctx, id, page, error, Some("Dismiss"))
        {
            self.error = None;
        }
    }

    /// A row comes without its brief, its recap and its chat. The open meeting
    /// keeps the ones it had until its own read comes back.
    fn take(&mut self, mut rows: Vec<Meeting>) {
        let shown = self
            .meetings
            .iter_mut()
            .find(|meeting| Some(meeting.id) == self.selected);
        if let Some(shown) = shown
            && let Some(row) = rows.iter_mut().find(|row| row.id == shown.id)
        {
            row.geni_history = std::mem::take(&mut shown.geni_history);
            row.preparation = shown.preparation.take();
            row.recap = shown.recap.take();
        }
        self.meetings = rows;
    }

    fn refresh(&mut self, ctx: &egui::Context, client: &mut Client) {
        let interval = Duration::from_secs(1);
        ctx.request_repaint_after(interval);
        if self.refreshed.is_none_or(|last| last.elapsed() >= interval) {
            self.refreshed = Some(Instant::now());
            if let Ok(Reply::Meetings(meetings)) = client.call(Action::Meetings) {
                self.take(meetings);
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
            if job.is_none() {
                self.prepared_with = None;
            }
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
                    self.prepared_with = None;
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
        let pane = self.pane.take()?;
        let alone = pane.alone();
        let spacing = ctx.style().spacing.item_spacing;
        let mut back = false;
        pane.details(ctx, |ui| {
            if let Some(title) = &mut self.new_title {
                back = head(ui, "New meeting", "Local meeting", Tint::Togle, alone);
                action = meeting_column(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 12.;
                    let field = Field::line("Title", "Meeting title", 180);
                    field.show(ui, Density::Desktop, title);
                    let ready = !title.trim().is_empty();
                    actions(ui, Density::Desktop, |ui| {
                        let words = "Create preparation";
                        let style = ButtonStyle::Primary;
                        let create = button(ui, Density::Desktop, words, style, ready);
                        let style = ButtonStyle::Secondary;
                        let cancel = button(ui, Density::Desktop, "Cancel", style, true);
                        back |= cancel.clicked();
                        create.clicked().then(|| Action::SaveMeeting {
                            id: None,
                            version: None,
                            title: title.clone(),
                            starts_at: None,
                            calendar: None,
                        })
                    })
                });
                return;
            }
            if self.in_agenda() {
                let start = StartPane {
                    listed: Listed::Meetings,
                    title: "Meetings",
                    text: "Select a meeting to read its brief.",
                    action: Some("New meeting"),
                };
                if start.show(ui) {
                    self.new_meeting();
                    ctx.request_repaint();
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
            let zone = self.timezone.unwrap_or(chrono_tz::UTC);
            let (detail, tint) = match self.browser.summary(meeting.id) {
                Some((words, tint)) => (words.to_owned(), tint),
                None => described(meeting, zone),
            };
            back = head(ui, &meeting.title, &detail, tint, alone);
            meeting_column(ui, |ui| {
            ui.spacing_mut().item_spacing = spacing;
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
                    .selected_text(selected.map_or_else(|| "Choose a profile".into(), |profile| account_name(profile)))
                    .show_ui(ui, |ui| {
                        for agent in agents {
                            ui.selectable_value(&mut self.profile, agent.schedule_key(), account_name(agent));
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
        });
        if back {
            self.show_agenda();
            ctx.request_repaint();
        }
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

/// The bar over a meeting. Returns whether someone goes back to the list.
fn head(ui: &mut egui::Ui, title: &str, detail: &str, tint: Tint, alone: bool) -> bool {
    let head = MeetingHead::<()> {
        title,
        detail,
        tint,
        alone,
        can_edit: false,
        call: CallButton::Nothing,
        choices: &[],
    };
    matches!(head.show(ui), Some(MeetingEvent::Back))
}

/// What the bar says about a meeting that the list does not show.
fn described(meeting: &Meeting, zone: Tz) -> (String, Tint) {
    let (origin, tint) = if meeting.calendar.is_some() {
        ("Calendar event", Tint::Agent)
    } else {
        ("Local meeting", Tint::Togle)
    };
    let starts = meeting
        .starts_at
        .and_then(|at| DateTime::from_timestamp(at, 0))
        .map(|at| at.with_timezone(&zone).format("%b %-d, %Y · %-I:%M %p %Z"));
    let words = match starts {
        Some(starts) => format!("{origin} · {starts}"),
        None => origin.to_owned(),
    };
    (words, tint)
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
    fn the_open_meeting_keeps_its_brief_when_only_its_row_was_read() {
        let rows = || {
            let row = |id: u64| {
                serde_json::from_value::<Meeting>(serde_json::json!({
                    "id": id, "version": 1, "title": "Planning", "sources": []
                }))
                .unwrap()
            };
            vec![row(7), row(8)]
        };
        let mut page = Preparation::default();
        page.take(rows());
        page.select(7);
        for meeting in &mut page.meetings {
            meeting.preparation = Some("Decide the release date.".into());
        }
        page.take(rows());
        let brief = |page: &Preparation, id: u64| {
            let meeting = page.meetings.iter().find(|meeting| meeting.id == id);
            meeting.unwrap().preparation.clone()
        };
        assert_eq!(brief(&page, 7).as_deref(), Some("Decide the release date."));
        assert_eq!(brief(&page, 8), None);
        // The meeting is gone, and so is its brief.
        page.take(vec![rows().remove(1)]);
        page.take(rows());
        assert_eq!(brief(&page, 7), None);
    }

    #[test]
    fn a_suggested_meeting_only_prefills_a_fresh_draft() {
        let mut page = Preparation::default();
        page.draft_meeting("Discuss the proposal".into());
        assert_eq!(page.new_title.as_deref(), Some("Discuss the proposal"));
        assert!(page.meetings.is_empty());
        page.draft_meeting("Another meeting".into());
        assert_eq!(page.new_title.as_deref(), Some("Discuss the proposal"));
        assert!(page.error.is_some());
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
