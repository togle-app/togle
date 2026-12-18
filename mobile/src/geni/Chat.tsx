import {calendarLabel,clock} from '../../../src/shared/calendar';
import { useWork } from '../Work';
import {serviceReport} from '../../../src/shared/geni-team';
import React, { useRef, useState } from 'react';
import { Keyboard, Pressable, ScrollView, StyleSheet, Text, TextInput, useWindowDimensions, View } from 'react-native';
import { assistantName, workModel } from '../../../src/shared/geni-presence';
import { GENI_TEXT_LIMIT, geniShort, type GeniMessage, type GeniProposal } from '../../../src/shared/geni';
import { shortcutItems } from '../../../src/shared/geni-client';
import { progressRows } from '../../../src/shared/geni-logic';
import { proposalLabel } from '../../../src/shared/geni-review';
import { places } from '../../../src/shared/geni-navigation';
import { ChatText } from '../ChatText';
import { Icon } from '../icons';
import { Button, useGutter, useTheme } from '../ui';
import { Card, Chip, Copy, Glyph, Item, Links, g, useGeni } from './Common';

export function MessageActions({ message }: { message: GeniMessage }) {
  const {client, view, open} = useGeni();
  const review = (p: GeniProposal) => {
    if (p.kind !== 'open') { client.review(p, message.epoch); return; }
    const session = view.sessions.find(row => row.id === p.id);
    if (session) open(session);
    else client.error('This session is no longer shared.');
  };
  return <>
    {!view.paused && message.calendar && <View style={g.stack}>
      {message.calendar.items?.map(id => {
        const event = view.events.find(e => e.id === id);
        return event && <Item key={id} icon="calendar" title={event.title}
          detail={[event.start && clock(event.start,view.zone),calendarLabel(event.calendar,view,view.host)].filter(Boolean).join(' · ')}
          onPress={() => client.openCalendar({mode:'meeting',event:id})}/>;
      })}
      <Chip label={message.calendar.label} onPress={() => client.openCalendar(message.calendar!.route)}/>
    </View>}
    {!view.paused && !!message.quickReplies?.length && client.get().messages.slice(-1)[0]?.id === message.id && !client.get().pending &&
      <View style={g.wrap}>
        {message.quickReplies.map(label =>
          <Chip key={label} label={label} onPress={() => void client.chooseReply(message,label)} />)}
      </View>}
    {!view.paused && !!message.confirmSchedule && client.get().messages.slice(-1)[0]?.id === message.id && !client.get().pending &&
      <View style={g.wrap}>
        <Chip label={message.confirmSchedule} onPress={() => void client.answerSchedule(message,true)} />
        <Chip label="Cancel" onPress={() => void client.answerSchedule(message,false)} />
      </View>}
    {!view.paused && message.place && <Chip label={'Open ' + places[message.place]} onPress={() => client.show(message.place!)} />}
    {!view.paused && (!message.goalId || message.goalId === view.goal?.id) && !!message.proposals?.length && (
      <View style={g.wrap}>
        {message.proposals.map((p, i) => {
          const target = message.goalId && p.kind === 'session' && view.sessions.find(row => row.id === p.decision.id);
          return <Chip key={i} label={target ? 'Review · ' + target.title : proposalLabel(p)} onPress={() => review(p)} />;
        })}
      </View>
    )}
  </>;
}

function Message({ message }: { message: GeniMessage }) {
  const { s, colors } = useTheme();
  const { client, view, open } = useGeni();
  const report = !view.paused && progressRows(message, view.sessions);
  const [all, expand] = useState(false);
  const work = useWork();
  const service = !view.paused && serviceReport(message.serviceRun, view);
  const run = view.runs.find(r => r.id === message.serviceRun && !r.stale);
  const member = run && view.team?.find(m => m.id === run.teamId);
  if (message.role === 'user') return (
    <View style={[styles.mine, {backgroundColor: colors.tint}]}>
      <Text style={s.text} selectable>{message.text}</Text>
    </View>
  );
  return (
    <Card>
      <View style={g.row}>
        <Icon name="sparkle" color={colors.accent} size={18} />
        <View style={g.leading}>
          <Text style={s.title}>{message.author || 'Geni'}</Text>
          {message.work && <Text style={s.meta}>{workModel(message.work)}</Text>}
        </View>
        <Copy text={message.text} />
      </View>
      {report ? <>
        {report.rows.slice(0, all ? undefined : 3).map(({session, detail, evidence}, index) => (
          <Item key={session.id} agent={session.agent} title={session.title} label={'Open session ' + session.title}
            detail={[detail, evidence].filter(Boolean).join('\n')} divider={index > 0} onPress={() => open(session)} />
        ))}
        {report.rows.length > 3 && <Button link title={all ? 'Show fewer' : 'Show ' + (report.rows.length - 3) + ' more'}
          onPress={() => expand(!all)} />}
        {!!report.more && <View style={g.wrap}>
          <Text style={s.meta}>{report.more}</Text>
          <Button link title="View all matches" onPress={() => client.showMatches(message)} />
        </View>}
      </> : <>
        <ChatText text={message.text} />
        {!view.paused && !!message.sources?.length && <Links ids={message.sources} />}
      </>}
      {!!service && <Text style={s.text} selectable accessibilityLiveRegion="polite">{service}</Text>}
      {work && member && !view.paused && <Chip label={'Chat with '+member.role+' agent'}
        onPress={() => work.follow({page:'inbox',member:member.id,thread:run?.findings?.find(f => f.thread)?.thread})}/>}
      <MessageActions message={message}/>
    </Card>
  );
}

export function Chat() {
  const { state } = useGeni();
  const { s, colors } = useTheme();
  const [length, more] = useState(8);
  if (!state.messages.length && !state.pending) return null;
  return (
    <View style={g.stack}>
      {length < state.messages.length && <Button title="Earlier messages" link onPress={() => more(n => n + 10)} />}
      {state.messages.slice(-length).map(message => <Message key={message.id} message={message} />)}
      {state.pending && (
        <>
          <View style={[styles.mine, {backgroundColor: colors.tint}]}>
            <Text style={s.text}>{state.pending.text}</Text>
          </View>
        </>
      )}
    </View>
  );
}

export function Composer() {
  const { client, state } = useGeni();
  const { s, colors } = useTheme();
  const gutter = Math.max(14, useGutter());
  const { width, fontScale } = useWindowDimensions();
  const field = useRef<React.ComponentRef<typeof TextInput>>(null);
  const [list, setList] = useState(false);
  const text = state.draft;
  const searching = /^\/[^\s]*$/.test(text);
  const show = list || searching;
  const items = show ? shortcutItems(state, searching ? text : '') : [];
  const disabled = !text.trim() || state.busy;
  const submit = (value: string) => {
    setList(false);
    Keyboard.dismiss();
    client.run(value);
  };
  const name = assistantName(state.view);
  const narrow = width / fontScale < 365;
  const hint = state.mode === 'meeting' && state.event ? 'Ask about this meeting…' :
    narrow || name.length > 7 ? 'Ask ' + name : 'Ask ' + name + ' or type / for skills';
  return (
    <View style={[styles.dock, {paddingHorizontal: gutter, backgroundColor: colors.surface}]}>
      {show && (
        <ScrollView style={styles.skills} keyboardShouldPersistTaps="handled" nestedScrollEnabled>
          {items.map(item => (
            <Item key={item.key} title={item.name} detail={'/' + item.key + '  ·  ' + geniShort(item.description, 65)}
              onPress={() => {
                if (item.id && item.description.includes('{input}')) {
                  client.setDraft('/' + item.key + ' ' + (searching ? '' : text));
                  setList(false);
                  field.current?.focus();
                } else submit('/' + item.key);
              }} />
          ))}
          {!items.length && <Item title="Create skill" detail={text} icon="plus" onPress={() => submit('/create ' + text.slice(1))} />}
        </ScrollView>
      )}
      <View style={[styles.entry, {backgroundColor: colors.surface, borderColor: colors.line}]}>
        <View style={[styles.skill, {borderColor: colors.line}]}>
          <Glyph label={show ? 'Close skills' : 'Choose skill'} icon={show ? 'close' : 'slash'} active={show} onPress={() => {
            if (searching) client.setDraft('');
            setList(!show);
          }} />
        </View>
        <TextInput multiline accessibilityLabel={'Ask ' + name + ' a question'} placeholder={hint} placeholderTextColor={colors.muted}
          ref={field} style={[s.text, s.grow, styles.input]} maxLength={GENI_TEXT_LIMIT} value={text}
          onChangeText={value => { setList(false); client.setDraft(value); }} />
        {state.pending ? <Glyph label={'Stop ' + name + '’s answer'} icon="stop" onPress={client.stop} /> :
          <Pressable accessibilityLabel={'Send to ' + name} accessibilityRole="button"
            accessibilityState={{disabled}} disabled={disabled} onPress={() => submit(text)}
            style={[styles.send, {backgroundColor: colors.ink}]}>
            <Icon name="arrowUp" color={colors.surface} />
          </Pressable>}
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  mine: { alignSelf: 'flex-end', maxWidth: '90%', borderRadius: 15, borderBottomRightRadius: 5, paddingVertical: 10, paddingHorizontal: 14 },
  dock: { paddingTop: 8, paddingBottom: 14 },
  skill: { borderWidth: 1, borderRadius: 11, width: 40, height: 40, alignItems: 'center', justifyContent: 'center', margin: 2 },
  skills: { maxHeight: 220, marginBottom: 6 },
  entry: { flexDirection: 'row', alignItems: 'flex-end', gap: 4, padding: 3, borderRadius: 14, borderWidth: 1 },
  input: { minHeight: 44, fontSize: 15, paddingVertical: 11, maxHeight: 135 },
  send: { width: 40, height: 40, margin: 2, borderRadius: 11, alignItems: 'center', justifyContent: 'center' },
});
