import { assistantName } from '../../../src/shared/geni-presence';
import React, { useState } from 'react';
import { Text, View } from 'react-native';
import { geniDate } from '../../../src/shared/geni';
import { activeHabits, preferenceArea, preferenceScope, type GeniHabit, type GeniPreference, type PreferenceArea } from '../../../src/shared/geni-memory';
import { Button, useTheme } from '../ui';
import { Card, Chip, Field, SwitchBar, Tip, g, useGeni } from './Common';

function Habit({item, compact}: {item: GeniHabit; compact?: boolean}) {
  const { view, client, state } = useGeni();
  const { s } = useTheme();
  return <Card tint={compact}>
    <Text style={s.title}>{item.title}</Text>
    <Text style={s.secondary}>{item.detail}</Text>
    {!compact && <Text style={s.meta}>{item.muted ? 'Ignored · ' : ''}{item.count} {item.count === 1 ? 'choice' : 'choices'} · {geniDate(item.at, view.zone)}</Text>}
    <View style={g.wrap}>
      {item.action && <Chip active label={item.action.kind === 'call' ? item.action.edit ? 'Review new time' : 'Review schedule' : 'Review skill'} onPress={() => client.habit(item)} />}
      <Chip disabled={state.busy} label={item.muted ? 'Use again' : 'Ignore'} onPress={() => {
        client.change({op: 'mute-habit', id: item.id, muted: !item.muted});
      }} />
      {compact ? <Chip label="Why this?" onPress={() => client.push({page: 'memory'})} /> :
        <Chip disabled={state.busy} label="Forget" onPress={() => { client.change({op: 'forget', id: item.id}); }} />}
    </View>
  </Card>;
}

export function Routine({calls}: {calls?: boolean}) {
  const { view } = useGeni();
  const first = activeHabits(view.memory).find(h => !calls || h.action?.kind === 'call');
  return first ? <Habit item={first} compact /> : null;
}

function Teach({initial, saved}: {initial?: string; saved?: GeniPreference}) {
  const { client, state } = useGeni();
  const { s } = useTheme();
  const [original] = useState(saved);
  const [text, change] = useState((original?.text ?? initial ?? '').slice(0, 240));
  const [area, choose] = useState<PreferenceArea>(original?.area ?? preferenceScope(initial, state.mode));
  const submit = async () => {
    if (await client.change({op: 'preference', text, area, id: original?.id, version: original?.version})) client.back();
  };
  return <>
    <Text style={s.h2}>{original ? 'Edit preference' : 'Teach ' + assistantName(state.view)}</Text>
    <SwitchBar<PreferenceArea> value={area} options={[['all','Everywhere'], ['agents','Agents'], ['meeting','Meetings']]} onSelect={choose} />
    <Field label={'What should ' + assistantName(state.view) + ' remember?'} multiline maxLength={240} value={text}
      placeholder="Keep replies short and show blockers first." onChangeText={change} />
    <Text style={s.secondary}>Relevant preferences go to your connected AI when you ask for help. They cannot grant permissions.</Text>
    <Button primary title="Save preference" disabled={!text.trim() || state.busy} onPress={submit} />
  </>;
}

export function Memory({initial, edit}: {initial?: string; edit?: string}) {
  const { client, state, view } = useGeni();
  const { s } = useTheme();
  const [confirm, ask] = useState(false);
  const m = view.memory;
  if (!m) return <Tip>Update this desktop to use preferences.</Tip>;
  const saved = m.notes.find(p => p.id === edit);
  if (edit && !saved) return <Tip>This preference is no longer available.</Tip>;
  if (initial !== undefined || edit) return <Teach saved={saved} initial={initial} />;
  return <>
    <Text style={s.h2}>What {assistantName(view)} remembers</Text>
    <Card>
      <Text style={s.title}>{m.enabled ? 'Learning on' : 'Learning paused'}</Text>
      <Text style={s.secondary}>Patterns stay on {view.host} for up to 90 days. Pausing stops learning and applying preferences.</Text>
      <Button disabled={state.busy} title={m.enabled ? 'Pause learning' : 'Resume learning'}
        onPress={() => { client.change({op: 'learn', enabled: !m.enabled}); }} />
    </Card>
    <View style={g.row}>
      <Text style={[s.title, s.grow]}>Preferences</Text>
      <Chip active label={'Teach ' + assistantName(view)} icon="plus" onPress={() => client.push({page: 'memory', initial: ''})} />
    </View>
    {!m.notes.length && <Tip>Try “Remember that I want one sentence for each decision.”</Tip>}
    {m.notes.map(n => <Card key={n.id}>
      <Text style={s.meta}>{preferenceArea(n.area)}</Text>
      <Text style={s.text}>{n.text}</Text>
      <View style={g.wrap}>
        <Chip label="Edit" onPress={() => client.push({page: 'memory', edit: n.id})} />
        <Chip label="Forget" disabled={state.busy} onPress={() => { client.change({op: 'forget', id: n.id, version: n.version}); }} />
      </View>
    </Card>)}
    <Text style={s.title}>Habits</Text>
    {!m.habits.length && <Tip>Repeated checks, meeting choices and requests will appear here.</Tip>}
    {m.habits.map(item => <Habit key={item.id} item={item} />)}
    {confirm ? <Card>
      <Text style={s.text}>Forget this account’s preferences and patterns? Chats, skills and schedules stay as they are.</Text>
      <Button danger title="Forget all" disabled={state.busy} onPress={async () => {
        if (await client.change({op: 'reset-memory'})) ask(false);
      }} />
      <Button link title="Keep" onPress={() => ask(false)} />
    </Card> : <Button title="Reset memory" onPress={() => ask(true)} />}
  </>;
}
