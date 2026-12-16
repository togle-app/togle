import React, { useState } from 'react';
import { Text, View } from 'react-native';
import { eligibleForGoal, goalProgress, suggestedSessions } from '../../../src/shared/geni-goal';
import { assistantName } from '../../../src/shared/geni-presence';
import { Button, useTheme } from '../ui';
import { Card, Chip, Field, SourcePicker, Tip, g, useGeni } from './Common';

export function Goal() {
  const { state, view, client, open } = useGeni();
  const { s } = useTheme();
  const goal = view.goal;
  if (!goal) return null;
  const edit = () => client.push({page: 'goal'});
  const { first, attention, sessions, summary, missing, group } = goalProgress(view)!;
  return <Card tint>
    <View style={g.wrap}>
      <Text style={s.meta}>Current goal</Text>
      {!!sessions.length && <Chip label={group} onPress={() => client.push({page: 'pick', action: 'review', ids: goal.sources})} />}
      <Chip label="Edit goal" onPress={edit} />
    </View>
    <Text style={s.title}>{goal.title}</Text>
    <Text style={s.text}>{summary}</Text>
    {!!missing && <Text style={s.meta}>{missing} unavailable · Check the device or sign-in</Text>}
    <View style={g.wrap}>
      {first && <Chip label={attention ? 'Review blocker' : 'Open session'}
        onPress={() => attention ? client.insight(attention) : open(first)} />}
      {!!sessions.length && <Chip label="Plan next steps" disabled={!!state.pending || state.busy}
        onPress={() => { client.planGoal(goal.id); }} />}
    </View>
  </Card>;
}

export function GoalEditor({ initial }: { initial?: string }) {
  const { view, state, client } = useGeni();
  const { s } = useTheme();
  const [base] = useState(view.goal);
  const [title, setTitle] = useState(initial ?? base?.title ?? '');
  const [selection, select] = useState<string[] | undefined>(initial ? undefined : base?.sources);
  const sessions = view.sessions.filter(eligibleForGoal);
  const ids = selection ?? suggestedSessions(title, sessions);
  const changed = view.goal?.id !== base?.id;
  const disabled = state.busy || changed || !!state.pending;
  const valid = title.trim() && title.length <= 240 && ids.length && ids.every(id => sessions.some(row => row.id === id));
  const save = (plan: boolean) => { client.saveGoal(base?.id, title.trim(), ids, plan); };
  return <>
    <Text style={s.h2}>{base ? 'Edit goal' : 'Set goal'}</Text>
    <Field label="What should the agents accomplish?" value={title} maxLength={240} onChangeText={setTitle}
      placeholder="Ship the pricing page by Friday" />
    <Text style={s.secondary}>{assistantName(view)} follows these sessions, flags blockers and drafts next steps. You review each message before it goes out.</Text>
    {changed && <Tip warn>This goal changed elsewhere. Reopen it to see the latest version.</Tip>}
    {!!base?.missing && <Tip warn>Saving removes {base.missing} unavailable session{base.missing === 1 ? '' : 's'}.</Tip>}
    {selection === undefined && !!ids.length && <Text style={s.meta}>Suggested from the goal. Adjust the selection below.</Text>}
    <SourcePicker value={ids} sessions={sessions} onChange={select} />
    <Text style={s.secondary}>{view.proactive ? 'AI suggestions include this goal.' : 'Following uses local checks.'} Planning uses {view.connection.model || view.connection.name}.</Text>
    <Button title="Save & plan" primary disabled={disabled || !valid} onPress={() => save(true)} />
    <Button title="Save goal" disabled={disabled || !valid} onPress={() => save(false)} />
    {base && <Button title="Clear goal" link disabled={disabled} onPress={() => { client.saveGoal(base.id, undefined, []); }} />}
  </>;
}
