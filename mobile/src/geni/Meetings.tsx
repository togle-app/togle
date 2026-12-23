import { assistantName } from '../../../src/shared/geni-presence';
import React, { useState } from 'react';
import { Pressable, StyleSheet, Text, View } from 'react-native';
import { calendarName, geniDate, type GeniEvent, type GeniEventDraft } from '../../../src/shared/geni';
import { meetingDraft, type GeniPage } from '../../../src/shared/geni-client';
import { addresses, eventError, guestReview, timeSuggestion } from '../../../src/shared/calendar';
import { conflicts, meetingTime, suggestedCall, upcoming } from '../../../src/shared/geni-logic';
import { AgentMark, Icon } from '../icons';
import { Button, useTheme } from '../ui';
import { Card, Chip, Field, Item, Links, SourcePicker, TimeFields, Tip, g, useGeni } from './Common';

function Calendars() {
  const { client, state, view } = useGeni();
  const { s } = useTheme();
  return (
    <>
      <Text style={s.h2}>Calendars</Text>
      <Tip>Add an agent calendar in Meetings on {view.host}. You can refresh it here.</Tip>
      {view.calendars.map(row => (
        <Card key={row.id}>
          <Text style={s.title}>{calendarName(row.id)}</Text>
          <Text style={s.secondary}>{row.agent ? row.account : row.connected ? row.account || 'Connected' : 'Not connected'}</Text>
          {!!row.syncedAt && <Text style={s.meta}>Last synced {geniDate(row.syncedAt)}</Text>}
          {!!row.error && <Tip warn>{row.error}</Tip>}
          {(row.connected || !!row.agent) && <Button title={row.agent?.checking ? 'Checking…' : row.agent ? 'Check now' : 'Sync calendar'} disabled={state.busy || row.agent?.checking} onPress={() => {
            client.change({ op: 'sync', calendar: row.id });
          }} />}
        </Card>
      ))}
    </>
  );
}

export function MeetingEditor({ initial, event, saved, cancel }: {
  initial: GeniEventDraft; event?: GeniEvent; saved?(id:string):void; cancel?():void
}) {
  const { state, client, view } = useGeni();
  const { s } = useTheme();
  const [original] = useState(event);
  const [title, setTitle] = useState(initial.title);
  const [start, setStart] = useState(initial.start);
  const [minutes, setMinutes] = useState(String(initial.minutes));
  const [calendar, setCalendar] = useState(initial.calendar);
  const [lists,setLists] = useState<Record<string,string>>({[initial.calendar]:initial.guests.join(', ')});
  const guests = lists[calendar] ?? '';
  const setGuests = (text:string) => setLists({...lists,[calendar]:text});
  const [timeKey,resetTime] = useState(0);
  const [review, setReview] = useState(false);
  const external = calendar !== 'local';
  const dated = start !== undefined;
  const draft: GeniEventDraft = {
    title: title.trim(), start, calendar, minutes: Number(minutes),
    guests: external ? addresses(guests) : [],
  };
  const {invite,update,remove:removed} = guestReview(original,draft);
  const notify = external && !!(draft.guests.length || removed.length);
  const changed = original?.version !== event?.version;
  const overlap = conflicts(draft, view.events, original?.id);
  const connected = view.calendars.filter(row => row.connected && !row.agent);
  const free = overlap.length ? timeSuggestion(draft,view,original?.id) : undefined;
  const problem = changed ? 'This meeting changed. Reopen it to edit the latest version.' :
    original?.readOnly ? 'This meeting is managed by the organizer.' :
    external && !connected.some(row => row.id === calendar) ? 'This calendar is disconnected.' :
    title.trim() ? eventError(draft,view.now) : '';
  const submit = async () => {
    if (problem || !draft.title || state.busy || state.offline) return;
    if ((notify || overlap.length) && !review) { setReview(true); return; }
    const result = await client.change({
      op: 'save-event', id: original?.id, version: original?.version, draft, notifyGuests: notify && review ? true : undefined,
    });
    if (result?.id) {
      if (saved) return saved(result.id);
      client.meeting(result.id);
      if (!original && !dated) client.push({ page: 'sources', id: result.id });
    }
  };
  const action = !original && !dated ? 'Choose sessions' : original?.start || !dated ? 'Save changes' : 'Schedule meeting';
  return (
    <>
      <Text style={s.h2}>{review ? notify ? 'Review invitations' : 'Review meeting' : !dated ? 'Prepare a meeting' : original?.start ? 'Edit meeting' : 'Schedule a meeting'}</Text>
      {!original && !review && dated && view.memory?.defaultMeeting && Number(minutes) === view.memory.defaultMeeting.minutes &&
        <Text style={s.meta}>Usual length · {minutes} minutes{external && calendar === view.memory.defaultMeeting.calendar && ' · ' + calendarName(calendar)}</Text>}
      {review ? (
        <Card>
          <Text style={s.title}>{draft.title}</Text>
          <Text style={s.text}>{geniDate(start!, view.zone)} · {view.zone} · {draft.minutes} min</Text>
          <Text style={s.secondary}>{calendarName(calendar)}{notify?' will notify affected guests.':''}</Text>
          {!!invite.length && <Text selectable style={s.text}>Invited · {invite.join(', ')}</Text>}
          {!!update.length && <Text selectable style={s.text}>Updated · {update.join(', ')}</Text>}
          {!!removed.length && <Text selectable style={s.text}>Removed · {removed.join(', ')}</Text>}
          <Button title="Edit details" onPress={() => setReview(false)} />
        </Card>
      ) : (
        <>
          <Field label="Meeting title" value={title} onChangeText={setTitle} placeholder="What are you discussing?" maxLength={160} />
          {dated ? (
            <>
              <TimeFields key={timeKey} at={start} onChange={setStart} />
              <Field label="Duration in minutes" value={minutes} onChangeText={setMinutes} keyboardType="number-pad" maxLength={4} />
              <Card>
                <Text style={s.section}>Calendar</Text>
                {(!original || original.calendar === 'local') && <Item icon="calendar" title="Togle" detail="No invitations" selected={!external} onPress={() => setCalendar('local')} />}
                {connected.filter(row => !original || original.calendar === 'local' || row.id === original.calendar).map(row => (
                  <Item key={row.id} icon="calendar" title={calendarName(row.id)} selected={row.id === calendar}
                    detail={row.account} onPress={() => setCalendar(row.id)} />
                ))}
                {!connected.length && <Text style={s.secondary}>Connect Google or Outlook on {view.host} to send invitations.</Text>}
              </Card>
              {external && <Field label="Guests" multiline value={guests} onChangeText={setGuests} autoCapitalize="none"
                autoCorrect={false} placeholder="Email addresses, separated by commas" keyboardType="email-address" />}
            </>
          ) : <Tip>Choose agent sessions for your private brief. Add a date and guests when you’re ready.</Tip>}
        </>
      )}
      {!!overlap.length && <Tip warn>Overlaps with {overlap.map(row => row.title).join(', ')}.</Tip>}
      {!!free && !review && <Chip label={'Use '+geniDate(free,view.zone)} onPress={() => {setStart(free);resetTime(k=>k+1);}}/>}
      {!!problem && <Tip warn>{problem}</Tip>}
      <Button primary disabled={!draft.title || !!problem || state.busy}
        title={state.busy ? 'Saving…' : review ? !notify ? 'Confirm meeting' : original?.start ? 'Save & notify guests' : 'Send invitations' :
          notify ? 'Review invitations' : overlap.length ? 'Review meeting' : action} onPress={submit} />
      {cancel && !review && <Chip label="Cancel meeting" danger disabled={changed || state.busy || original?.readOnly} onPress={cancel}/>}
    </>
  );
}

function Sources({ event }: { event: GeniEvent }) {
  const { view, client, state } = useGeni();
  const { s } = useTheme();
  const [original] = useState(event);
  const usual = !event.sources.length && view.memory?.meetings[event.id]?.sources;
  const [ids, change] = useState(usual || event.sources);
  const missing = ids.some(id => !view.sessions.some(row => row.id === id));
  const save = async () => {
    if (await client.change({ op: 'sources', id: event.id, version: original.version, ids })) client.meeting(event.id);
  };
  return (
    <>
      <Text style={s.h2}>Agents & sessions</Text>
      <Text style={s.secondary}>{assistantName(view)} can read the selected sessions for {event.title}. Meeting guests won’t receive this context.</Text>
      {usual && <Card><Text style={s.secondary}>You linked these sessions twice for this meeting series.</Text>
        <Chip label="Clear selection" onPress={() => change([])} /></Card>}
      <SourcePicker value={ids} onChange={change} />
      {event.version !== original.version && <Tip warn>Meeting details changed. Review the latest meeting first.</Tip>}
      <Button title={ids.length ? 'Save sources' : 'Continue without sources'} primary disabled={state.busy || missing || event.version !== original.version} onPress={save} />
    </>
  );
}

function Preparation({event}: {event: GeniEvent}) {
  const { state, client, view } = useGeni();
  const { s } = useTheme();
  const [confirm, setConfirm] = useState<GeniEvent>();
  const { id, title, start, minutes, calendar, guests, sources } = event;
  const before = start && start - 900000;
  const plan = before && before > view.now;
  const cancel = async () => {
    if (!confirm) return;
    const result = await client.change({
      op: 'cancel-event', id: confirm.id, version: confirm.version, notifyGuests: confirm.guests.length ? true : undefined,
    });
    if (result) client.meeting();
  };
  return (
    <>
      <Card>
        <Text style={s.h2}>{title}</Text>
        <Text style={s.secondary}>{start ?
          geniDate(start, view.zone) + ' · ' + view.zone + ' · ' + minutes + ' min · ' + calendarName(calendar) :
          event.cancelled ? 'Cancelled · Preparation kept' : 'Private preparation'}</Text>
        {!!guests.length && <Text style={s.meta} selectable>{guests.join(', ')}</Text>}
        {!event.readOnly && !event.past && (
          <View style={g.wrap}>
            <Chip icon="calendar" label={start ? 'Edit' : 'Schedule'} onPress={() => client.push({
              page: 'event', id, draft: { title, start: start || meetingDraft(view.now, true).start, minutes, calendar, guests },
            })} />
            {!!start && !event.cancelled && <Chip label="Cancel meeting" danger onPress={() => setConfirm(event)} />}
          </View>
        )}
        {event.readOnly && <Text style={s.meta}>Edit this event in its original calendar.</Text>}
        {confirm && <View style={g.stack}>
          <Tip warn>{confirm.guests.length ? 'Notify ' + confirm.guests.join(', ') + ' of the cancellation?' : 'Cancel ' + confirm.title + ' and keep its preparation?'}</Tip>
          <Button title={confirm.guests.length ? 'Cancel & notify guests' : 'Confirm cancellation'} danger disabled={state.busy} onPress={cancel} />
          <Button title="Keep meeting" link onPress={() => setConfirm(undefined)} />
        </View>}
      </Card>
      <Card>
        <Item icon="agents" title="Agents & sessions" detail={sources.length ? sources.length + ' linked' : view.memory?.meetings[id]?.sources ? 'Review your usual sessions' : 'Choose the work to include'}
          onPress={() => client.push({page: 'sources', id})} />
        {!!sources.length && <Links ids={sources} />}
      </Card>
      <View style={g.wrap}>
        {sources.some(key => view.sessions.some(row => row.id === key && row.online && row.send)) &&
          <Chip label="Message an agent" onPress={() => client.messageSession(sources)} />}
        {!event.past && <Chip label="Draft agenda" disabled={!!state.pending} onPress={() => { client.run('/agenda'); }} />}
        <Chip label="Find blockers" disabled={!!state.pending} onPress={() => { client.run('/risks'); }} />
        {!!sources.length && !event.past && !event.cancelled && <Chip label={plan ? 'Schedule a check' : 'Delegate a check'}
          onPress={() => client.push({page: 'delegate', call: {
            ...suggestedCall('release', view, sources), event: id, ...(plan ? {timing: 'once', when: before} : {}),
          }})} />}
      </View>
    </>
  );
}

const meetingStyles = StyleSheet.create({
  date: { minWidth: 40, alignItems: 'center', padding: 4, borderWidth: 1, borderRadius: 12 },
  upcoming: { fontSize: 13, marginTop: 9 },
  link: { flexDirection: 'row', alignItems: 'center', gap: 6, minHeight: 42, alignSelf: 'flex-start', flexShrink: 1 },
  label: { flexShrink: 1 },
  dark: { backgroundColor: '#1b2033', borderColor: '#3c4668' },
  light: { backgroundColor: '#f3f4ff', borderColor: '#c4cbf6' },
  meeting: { borderWidth: 1, padding: 14, borderRadius: 15, gap: 11 },
  primary: { borderRadius: 10, minHeight: 42, alignItems: 'center', justifyContent: 'center' },
  month: { textTransform: 'uppercase' },
});

function MeetingLink({icon, label, onPress}: {icon: 'calendar' | 'geniChat'; label: string; onPress(): void}) {
  const { s, colors } = useTheme();
  return <Pressable style={meetingStyles.link} accessibilityRole="button" accessibilityLabel={label} onPress={onPress}>
    <Icon name={icon} size={16} color={colors.accent} />
    <Text style={[s.label, meetingStyles.label, {color:colors.accent}]}>{label}</Text>
  </Pressable>;
}

function UpcomingMeeting({event}: {event: GeniEvent}) {
  const { client, view } = useGeni();
  const { s, colors, isDark } = useTheme();
  const {day,month,label} = meetingTime(event.start!, event.minutes, view.now, view.zone);
  const count = event.sources.length;
  const linked = view.sessions.filter(session => event.sources.includes(session.id));
  const prepare = event.prepared ? 'Open preparation' : 'Prepare meeting';
  return <View style={[meetingStyles.meeting, isDark ? meetingStyles.dark : meetingStyles.light]}>
    <View style={g.row}>
      <View style={[meetingStyles.date,{backgroundColor:colors.bg,borderColor:colors.line}]}>
        <Text style={[s.small,meetingStyles.month,{color:colors.accent}]}>{month}</Text>
        <Text style={s.device}>{day}</Text>
      </View>
      <View style={g.leading}>
        <Text style={s.title}>{event.title}</Text>
        <Text style={s.meta}>{label}</Text>
      </View>
    </View>
    {count > 0 && <View style={g.row}>
      {linked.slice(0, 3).map(session => <AgentMark key={session.id} agent={session.agent} size={20} bare />)}
      <Text style={[s.meta, s.grow]}>{count} linked session{count !== 1 && 's'}</Text>
    </View>}
    <Pressable accessibilityRole="button" accessibilityLabel={prepare} onPress={() => client.meeting(event.id)}
      style={({pressed}) => [meetingStyles.primary,{backgroundColor: pressed ? colors.accent : colors.ink}]}>
      <Text style={[s.label, {color: colors.surface}]}>{prepare}</Text>
    </Pressable>
  </View>;
}

export function MeetingHome() {
  const { client, view, state } = useGeni();
  const { s } = useTheme();
  const [all, expand] = useState(false);
  const event = view.events.find(row => row.id === state.event);
  if (event) return <Preparation event={event} key={event.id} />;
  const next = upcoming(view.events, view.now);
  const drafts = view.events.filter(row => !row.start);
  const older = view.events.filter(row => !!row.start && !next.includes(row) && (row.sources.length || row.prepared));
  const list = (title: string, rows: GeniEvent[]) => !rows.length ? null : (
    <>
      <Text style={s.section}>{title}</Text>
      <Card>
        {(all ? rows : rows.slice(0, 4)).map((row, i) => <Item key={row.id} title={row.title} divider={i > 0}
          detail={[row.start && geniDate(row.start, view.zone), row.sources.length && row.sources.length + ' linked',
            row.cancelled && 'Cancelled', row.prepared && 'Prepared'].filter(Boolean).join(' · ')}
          icon={row.start ? 'calendar' : 'agents'} onPress={() => client.meeting(row.id)} />)}
        {rows.length > 4 && !all && <Button link title={'Show all ' + rows.length} onPress={() => expand(true)} />}
      </Card>
    </>
  );
  return (
    <>
      <View style={g.row}>
        <Text style={[s.device, s.grow]}>Meetings</Text>
        <MeetingLink icon="calendar" label={view.calendars.some(c => c.connected) ? 'Calendars' : 'Connect calendar'} onPress={() => client.push({page: 'calendars'})} />
      </View>
      <Chip label="Schedule meeting" icon="plus" onPress={() => { client.run('/schedule'); }} />
      <Text style={[s.small, meetingStyles.upcoming]}>Upcoming{view.zone !== Intl.DateTimeFormat().resolvedOptions().timeZone ? ' · ' + view.zone : ''}</Text>
      {!next.length && <Text style={s.secondary}>No upcoming meetings.</Text>}
      {next.slice(0, all ? undefined : 3).map(row => <UpcomingMeeting key={row.id} event={row} />)}
      {next.length > 3 && !all && <Button title={'All upcoming · ' + next.length} link onPress={() => expand(true)} />}
      <MeetingLink icon="geniChat" label={next.length ? 'Prepare without a date' : 'Prepare meeting'} onPress={() => { client.run('/prepare'); }} />
      <Text style={s.meta}>Prepare here. Start live notes on {view.host}.</Text>
      {list('Preparation', drafts)}
      {list('Previous briefs', older)}
    </>
  );
}

export function MeetingPage({page}: {page: GeniPage}) {
  const { view } = useGeni();
  switch (page.page) {
    case 'meeting-list': return <MeetingHome />;
    case 'calendars': return <Calendars />;
    case 'event': {
      const event = view.events.find(row => row.id === page.id);
      return page.id && !event ? <Tip>This meeting is no longer available.</Tip> :
        <MeetingEditor initial={page.draft} event={event} />;
    }
    case 'sources': {
      const event = view.events.find(row => row.id === page.id);
      return event ? <Sources event={event} /> : <Tip>This meeting is no longer available.</Tip>;
    }
  }
  return null;
}
