import React, { useEffect, useState } from 'react';
import { Text, View } from 'react-native';
import { geniDate, geniError, geniWorkerName, type CheckFrequency } from '../../../src/shared/geni';
import type { TodoRef } from '../../../src/shared/todo';
import { checkPreview, taskSelection, todoWorkers } from '../../../src/shared/geni-todos';
import { Button, useTheme } from '../ui';
import { Card, Chip, Field, Item, SwitchBar, Tip, g, useGeni } from './Common';

export function Models() {
  const { client, state, view } = useGeni();
  const { s } = useTheme();
  const previous = view.connection.chatModel ?? null;
  const [models, set] = useState<Awaited<ReturnType<typeof client.models>>>();
  const [filter, search] = useState('');
  const [error, fail] = useState('');
  useEffect(() => {
    let current = true;
    client.models().then(rows => { if (current) set(rows); }, e => { if (current) fail(geniError(e)); });
    return () => { current = false; };
  }, [client, view.epoch]);
  const select = async (model: string | null) => {
    if (model === previous || await client.change({op:'model', model, previous})) client.back();
  };
  const rows = models?.filter(m => (m.label + ' ' + m.id).toLowerCase().includes(filter.toLowerCase()));
  return <>
    <Text style={s.h2}>Chat model</Text>
    <Text style={s.secondary}>Chat and planning on {view.host} · {view.connection.name}. Other agents keep their models.</Text>
    {models && models.length > 7 && <Field label="Find a model" value={filter} onChangeText={search} />}
    <Card>
      <Item title="Automatic" detail="Follow the connection default" disabled={state.busy}
        selected={!previous} onPress={() => { select(null); }} />
      {rows?.map(m => <Item key={m.id} divider title={m.label} selected={previous === m.id}
        detail={[m.id !== m.label && m.id, m.tools ? 'Chat and actions' : 'Chat only'].filter(Boolean).join(' · ')}
        disabled={state.busy} onPress={() => { select(m.id); }} />)}
      {!rows?.length && <Text style={s.secondary}>{error || (rows ? 'No matching models.' : 'Loading available models…')}</Text>}
    </Card>
  </>;
}

export function Checks({ initial }: { initial?: CheckFrequency }) {
  const { client, view, state } = useGeni();
  const { s } = useTheme();
  const [base] = useState(view.checks!);
  const [frequency, choose] = useState(initial ?? base.frequency);
  const [items, pick] = useState<TodoRef[]>([]);
  const [choice, select] = useState(() => todoWorkers(view)[0]?.worker);
  const { workers, worker, row, count, ready, queue, command, problem, action } = checkPreview(view, frequency, base.version, items, choice);
  const save = async () => { if (await client.change(command, view.epoch)) client.back(); };
  return <>
    <Text style={s.h2}>To-do checks</Text>
    <Text style={s.meta}>{view.host} · {count} open{base.next ? ' · Next ' + geniDate(base.next, view.zone) : ''}</Text>
    <SwitchBar<CheckFrequency> value={frequency} options={[['hourly','Hourly'],['daily','Daily'],['off','Off']]} onSelect={choose} />
    <Text style={s.secondary}>Checks use To-do on {view.host} while Togle is open. Only selected items go to an agent. Your phone list stays separate.</Text>
    {base.note && <Text style={s.meta}>Last check · {base.note}</Text>}
    {!!queue && <Card>
      <Text style={s.title}>{queue} queued. Saving replaces this queue.</Text>
      {base.queued.map(line => <Text key={line} style={s.text}>{view.todos.find(t => t.line === line)?.text || 'Changed to-do'}</Text>)}
    </Card>}
    {!!ready.length && <Card>
      <Text style={s.title}>Give work to an agent</Text>
      {ready.map(t => <Item key={t.line} title={t.text} divider selected={items.some(i => i.line === t.line)}
        disabled={items.length >= 12 && !items.some(i => i.line === t.line)} onPress={() => pick(taskSelection(items, t))} />)}
    </Card>}
    {!!items.length && <>
      <Text style={s.title}>Run on</Text>
      {!workers.length && <Text style={s.secondary}>Choose a project folder on {view.host} or wait for an agent with available usage.</Text>}
      <View style={g.wrap}>{workers.map(c => <Chip key={c.worker.id} label={geniWorkerName(c.worker)}
        active={c.worker === worker} onPress={() => select(c.worker)} />)}</View>
      {worker && <Text style={s.meta}>{worker.folder} · {row?.metered ? 'Metered usage' : row?.left === undefined ? 'Unknown allowance' : row.left + '% left'}</Text>}
      <Text style={s.secondary}>{items.length === 1 ? 'Start now.' : 'Start the first now. Each check starts at most one more after the previous result.'} Review results before marking items done.</Text>
    </>}
    {problem && <Tip warn>{problem}</Tip>}
    <Button title={action} primary disabled={state.busy || !!problem} onPress={save} />
  </>;
}
