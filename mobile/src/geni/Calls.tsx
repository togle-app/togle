import { assistantName } from '../../../src/shared/geni-presence';
import { accountGroups } from '../../../src/shared/geni-accounts';
import React, { useState } from 'react';
import { StyleSheet, Text, View } from 'react-native';
import {
  GENI_RESERVES, geniDate, geniJobTitle, geniWorkerName, type GeniCall, type GeniFinding,
  type GeniJobKind, type GeniRun, type GeniWorker,
} from '../../../src/shared/geni';
import { type GeniPage } from '../../../src/shared/geni-client';
import {
  accountLimits, callInstructions, callPreview, capacities, limitLabel, remaining, suggestedCall, usageLabel,
} from '../../../src/shared/geni-logic';
import { ChatText } from '../ChatText';
import { Button, useTheme } from '../ui';
import { Card, Chip, Copy, Field, Item, Links, SourcePicker, SwitchBar, TimeFields, Tip, g, useGeni } from './Common';

function Allowance({ left }: { left?: number }) {
  const { colors, s } = useTheme();
  const { view } = useGeni();
  if (left === undefined) return <Text style={s.meta}>No current limit reported</Text>;
  const color = left <= view.reserve ? colors.wait : colors.good;
  return (
    <View style={g.tight}>
      <Text style={[s.label, {color}]}>{left}% remaining</Text>
      <View style={[styles.track, {backgroundColor: colors.raised}]}>
        <View style={[styles.level, {width: `${Math.min(100, left)}%`, backgroundColor: color}]} />
        <View style={[styles.tick, {left: `${view.reserve}%`, backgroundColor: colors.ink}]} />
      </View>
    </View>
  );
}

function Usage() {
  const { view, client, state } = useGeni();
  const { s } = useTheme();
  const [updating, setUpdating] = useState(false);
  const { connection, reused, now, reserve } = view;
  const { tokens } = connection;
  const grouped = new Map<string, ReturnType<typeof capacities>>();
  for (const row of capacities(view)) grouped.set(row.group, [...(grouped.get(row.group) ?? []), row]);
  const same = grouped.get('account:geni');
  grouped.delete('account:geni');
  const refresh = async () => {
    setUpdating(true);
    try { await client.refresh(true); } finally { setUpdating(false); }
  };
  return (
    <>
      <View style={g.row}>
        <Text style={[s.h2, s.grow]}>Usage & reserve</Text>
        <Chip icon="refresh" label={updating ? 'Updating…' : 'Refresh'} onPress={refresh} disabled={updating} />
      </View>
      <Card>
        <Text style={s.title}>{assistantName(view)} · {connection.name}</Text>
        <Allowance left={same ? same[0].left : remaining(connection.windows, now)} />
        {accountLimits([...connection.windows, ...(same ?? []).flatMap(row => row.worker.windows)], now)
          .map((limit, i) => <Text key={i} style={s.meta}>{limit}</Text>)}
        <Text style={s.secondary}>{tokens.requests.toLocaleString()} requests today · {tokens.input.toLocaleString()} input · {tokens.output.toLocaleString()} output · {tokens.cached.toLocaleString()} cached tokens</Text>
        {!!reused && <Text style={s.meta}>Reused {reused} previous {reused === 1 ? 'check' : 'checks'}</Text>}
        {connection.saving && <Tip>{assistantName(view)} is saving tokens. Local status checks remain available.</Tip>}
        {same?.map(({worker}) => <WorkerRow key={worker.id} worker={worker} />)}
      </Card>
      <Card>
        <Text style={s.title}>Reserve for your work</Text>
        <Text style={s.secondary}>New agent calls stop at this limit. Existing work continues.</Text>
        <View style={g.wrap}>
          {GENI_RESERVES.map(percent => <Chip key={percent} label={percent + '%'} active={percent === reserve}
            disabled={state.busy} onPress={() => { if (percent !== reserve) client.change({op: 'reserve', percent}); }} />)}
        </View>
      </Card>
      {[...grouped].map(([group, rows]) => (
        <Card key={group}>
          <Text style={s.title}>{rows[0].worker.account || geniWorkerName(rows[0].worker)}</Text>
          <Allowance left={rows[0].left} />
          {accountLimits(rows.flatMap(row => row.worker.windows), now).map((limit, i) => <Text key={i} style={s.meta}>{limit}</Text>)}
          {rows.map(({worker}) => <WorkerRow key={worker.id} worker={worker} />)}
        </Card>
      ))}
      <Button title="Delegate a check" primary onPress={() => { client.run('/delegate'); }} />
    </>
  );
}

function WorkerRow({ worker }: {worker: GeniWorker}) {
  const { client } = useGeni();
  return <Item agent={worker.name} title={geniWorkerName(worker)} detail={(worker.online ? worker.busy + ' working' : 'Offline') +
    ' · ' + usageLabel(worker.usage)} onPress={() => client.push({page: 'worker', id: worker.id})} />;
}

function Workers({ id }: {id?: string}) {
  const { view, client } = useGeni();
  const { s } = useTheme();
  const workers = view.workers.filter(row => !id || row.id === id);
  if (!id) return <>
    <Text style={s.h2}>Agent accounts</Text>
    <Text style={s.secondary}>Verified sign-ins are grouped across devices. Add another account on {view.host}.</Text>
    {!workers.length && <Text style={s.secondary}>No agents available.</Text>}
    {accountGroups(view).map(group => <Card key={group[0].row.id}>
      {group.length > 1 && <Text style={s.title}>Same sign-in · {group.length} profiles</Text>}
      {group.map(({row, name, status}, i) => <Item key={row.id} divider={i > 0} title={name}
        detail={row.host + ' · ' + status} onPress={() => client.push({page:'worker', id:row.id})} />)}
    </Card>)}
  </>;
  return <>
    <Text style={s.h2}>Agent details</Text>
    <Tip>Choose folders, shared accounts and company inbox access in Geni settings on {view.host}.</Tip>
    {!workers.length && <Text style={s.secondary}>No matching workers.</Text>}
    {workers.map(worker => <Card key={worker.id}>
      <Text style={s.title}>{geniWorkerName(worker)}</Text>
      <Text style={s.secondary} selectable>{worker.folder || 'No working folder'}</Text>
      <Text style={s.secondary}>{worker.account || 'Separate account'} · {worker.mailbox ? 'Company inbox' : worker.auto ? 'Automatic selection allowed' : 'Manual selection only'}</Text>
      <Text style={s.text}>{usageLabel(worker.usage)}</Text>
      {worker.windows.map((window, i) => <Text key={i} style={s.meta}>{limitLabel(window, view.now)}</Text>)}
      {worker.measuredAt && <Text style={s.meta}>Read {geniDate(worker.measuredAt)}</Text>}
      {worker.start && worker.online && <Button title={worker.mailbox ? 'Review inbox check' : 'Start task'} primary onPress={() =>
        client.push({page: 'delegate', call: {...suggestedCall(worker.mailbox ? 'inbox' : 'custom', view), target: id}})} />}
    </Card>)}
  </>;
}

function Delegate({ initial, edit }: { initial: GeniCall; edit?: {id: string; version: number} }) {
  const { view, client, state } = useGeni();
  const { s } = useTheme();
  const [draft, set] = useState(() => ({ ...initial, when: initial.when || Math.ceil((view.now + 600000) / 900000) * 900000 }));
  const [picking, pick] = useState(false);
  const [preview, showPreview] = useState(false);
  const { call, choice, conditional, familiar, target, workers, auto, sources, worker, problem, scheduled, meeting } = callPreview(view, draft);
  const kindChanged = (kind: GeniJobKind) => {
    if (draft.kind === kind) return;
    set({ ...suggestedCall(kind, view, initial.sources), timing: draft.timing, when: draft.when, event: draft.event });
    pick(false);
    showPreview(false);
  };
  const submit = async () => {
    const result = await client.change(edit ? { op: 'reschedule', ...edit, call } : { op: 'call', call });
    if (result && edit) { client.back(); return; }
    if (result) client.replace(!scheduled && result.id ? {page: 'report', id: result.id} : {page: 'calls'});
  };
  return (
    <>
      <Text style={s.h2}>{edit ? 'Edit schedule' : scheduled ? 'Schedule a job' : 'Delegate to an agent'}</Text>
      {meeting && <Text style={s.meta}>{meeting.title}{!!meeting.start && ' · ' + geniDate(meeting.start, view.zone)}</Text>}
      <SwitchBar value={call.kind} options={[['release', 'Release'], ['inbox', 'Inbox'], ['custom', 'Custom']]}
        onSelect={kindChanged} />
      {call.kind === 'custom' ? (
        <Field label="Task instructions" placeholder="Describe the work and the result you need"
          multiline value={draft.instructions || ''} onChangeText={instructions => set({...draft, instructions})} />
      ) : (
        <Text style={s.secondary}>{call.kind === 'inbox' ?
          'Ask the designated work agent for urgent decisions, deadlines and private drafts. The request forbids mail changes, attachments and sending.' :
          'Check release readiness from session titles, statuses and the evidence available in the worker’s project.'}</Text>
      )}
      {call.kind === 'release' && (
        <>
          <Item title={'Sources · ' + draft.sources.length} icon="link" detail={sources.map(row => row.title).join(' · ') || 'Choose sessions to check'}
            onPress={() => pick(!picking)} />
          {(picking || !draft.sources.length) && <SourcePicker value={draft.sources} onChange={ids => { set({...draft, sources: ids}); pick(true); }} />}
        </>
      )}
      {!!workers.length && (
        <Card>
          <Text style={s.section}>Worker</Text>
          {!!auto.length && <Item title="Automatic" icon="sparkle" selected={target === 'auto'}
            detail={auto.length + ' approved worker' + (auto.length === 1 ? '' : 's') + ' · Keep ' + view.reserve + '% in reserve'}
            onPress={() => set({...draft, target: 'auto'})} />}
          {workers.map(row => <Item key={row.id} title={geniWorkerName(row)} agent={row.name}
            detail={row.online ? [row.folder, row.busy + ' working', target === 'auto' && auto.includes(row.id) && 'Approved'].filter(Boolean).join(' · ') : 'Offline'}
            selected={target === row.id} onPress={() => set({...draft, target: row.id})} />)}
          {choice && worker && (
            <>
              {target === 'auto' && <Text style={s.title}>Current choice · {geniWorkerName(worker)}</Text>}
              <Allowance left={choice.left} />
              {conditional && choice.retryAt && <Tip>Limit resets {geniDate(choice.retryAt, view.zone)}. {assistantName(view)} checks again before starting and skips the call if capacity is low.</Tip>}
              {familiar ? <Text style={s.meta}>Your usual agent for this project, when allowance and workload match.</Text> :
                target === 'auto' ? <Text style={s.meta}>{assistantName(view)} compares remaining allowance, then workload, at the time of the call.</Text> :
                choice.metered ? <Tip warn>Separately billed usage. This call may incur charges.</Tip> :
                !choice.automatic && !choice.limited && <Tip warn>No current subscription limit. A one-time call can use paid tokens.</Tip>}
            </>
          )}
        </Card>
      )}
      <Text style={s.title}>When</Text>
      <SwitchBar value={draft.timing} options={edit ? [['once', 'Once'], ['weekdays', 'Weekdays']] : [['now', 'Now'], ['once', 'Once'], ['weekdays', 'Weekdays']]}
        onSelect={timing => set({...draft, timing})} />
      {scheduled && (
        <>
          <TimeFields at={draft.when} onChange={when => set({...draft, when})} />
          <Tip>{view.host} needs to be awake with Togle running. Missed calls are skipped.{draft.timing === 'weekdays' ? ' Weekend dates move to Monday.' : ''}
            {draft.event ? ' Editing the meeting won’t move this call.' : ''}</Tip>
        </>
      )}
      <Item icon="agents" title={preview ? 'Hide instructions' : 'Review what the agent receives'} onPress={() => showPreview(!preview)} />
      {preview && <Card><Text style={s.text} selectable>{callInstructions(call, sources)}</Text></Card>}
      {!!problem && <Tip warn>{problem}</Tip>}
      {workers.length ? <Button primary title={state.busy ? 'Confirming…' : edit ? 'Save changes' : scheduled ? 'Schedule job' : call.kind === 'custom' ? 'Start task' : 'Run check'}
        disabled={!!problem || state.busy} onPress={submit} /> :
        <Button title="Worker settings" onPress={() => client.push({page: 'workers'})} />}
    </>
  );
}

export function ScheduledJobs() {
  const { s } = useTheme();
  const { view, client, state } = useGeni();
  const [remove, askRemove] = useState<string>();
  const [history, showHistory] = useState(false);
  const jobs = view.schedules.filter(j => !j.finished).sort((a,b) => a.due - b.due);
  return (
    <View style={g.stack}>
      <Text style={s.section} accessibilityRole="header">Scheduled jobs</Text>
      <Text style={s.meta}>{view.host} · {view.zone}{view.paused ? ' · Paused' : ''}</Text>
      <View style={g.wrap}>
        <Chip label="Schedule job" icon="plus" disabled={view.paused || state.busy} onPress={() => { client.run('/schedule-agent'); }} />
        {!!view.checks && <Chip label="To-do checks" disabled={view.paused} onPress={() => client.push({page:'checks'})} />}
      </View>
      {jobs.map(job => {
        const worker = view.workers.find(row => row.id === job.call.target);
        const key = job.id + '/' + job.version;
        const change = async (action: 'pause' | 'resume' | 'remove') => {
          if (await client.change({op: 'schedule', id: job.id, version: job.version, action})) askRemove(undefined);
        };
        return <Card key={job.id}>
          <Text style={s.title}>{geniJobTitle(job.call)}</Text>
          <Text style={s.secondary}>{worker ? geniWorkerName(worker) : job.call.target === 'auto' ? 'Automatic' : 'Worker unavailable'}</Text>
          <Text style={s.text}>{job.paused ? 'Paused' : job.finished ? 'Finished' : job.call.timing === 'once' ? 'Once' : 'Weekdays'} · {geniDate(job.due, view.zone)}</Text>
          {job.last && <Text style={s.meta}>{job.last.status} · {geniDate(job.last.at, view.zone)} · {job.last.detail}</Text>}
          {job.last?.run && <Item title="View report" onPress={() => client.push({page: 'report', id: job.last!.run!})} />}
          {job.call.team ? <Tip>Manage this team review on {view.host}.</Tip> : <View style={g.wrap}>
            {!job.finished && job.editable !== false && <Chip label="Edit schedule" onPress={() => client.reschedule(job)} disabled={state.busy} />}
            {!job.finished && <Chip label={job.paused ? 'Resume schedule' : 'Pause schedule'} disabled={state.busy}
              onPress={() => { change(job.paused ? 'resume' : 'pause'); }} />}
            <Chip label={remove === key ? 'Confirm removal' : 'Remove'} danger disabled={state.busy}
              onPress={() => { if (remove === key) change('remove'); else askRemove(key); }} />
            {remove === key && <Chip label="Cancel" onPress={() => askRemove(undefined)} />}
          </View>}
        </Card>;
      })}
      {!!view.runs.length && <Chip label={history ? 'Hide recent runs' : 'Recent runs'} onPress={() => showHistory(!history)} />}
      {history && <Card>
        {view.runs.map((run, i) => <Item key={run.id} divider={i > 0} title={run.title} agent={run.agent}
          detail={[run.agent, run.host, run.status, geniDate(run.at)].join(' · ')}
          onPress={() => client.push({page: 'report', id: run.id})} />)}
      </Card>}
    </View>
  );
}

function Finding({ item }: {item: GeniFinding}) {
  const { client, view } = useGeni();
  const session = view.sessions.find(row => row.id === (item.source || item.related));
  const { s, colors } = useTheme();
  const [draft, edit] = useState(item.draft || '');
  const [show, reveal] = useState(false);
  return (
    <Card>
      {item.urgent && <Text style={[s.section, {color: colors.wait}]}>Urgent</Text>}
      <Text style={s.title}>{item.title}</Text>
      {!!(item.sender || item.due) && <Text style={s.meta}>{[item.sender, item.due].filter(Boolean).join(' · ')}</Text>}
      <Text style={s.text} selectable>{item.next}</Text>
      {session && <View>
        <Text style={s.meta}>{item.source ? 'Source' : 'Possibly related'} · {session.status}</Text>
        <Links ids={[session.id]} />
      </View>}
      {show && <Field label="Private draft" multiline value={draft} onChangeText={edit} />}
      <View style={g.wrap}>
        {!!item.draft && (show ? <Copy text={draft} /> : <Chip label="Edit draft" onPress={() => reveal(true)} />)}
        <Chip icon="todo" label="Add to-do" onPress={() => client.review({ kind: 'todo', change: {
          action: 'add', text: [item.title, item.next, item.due].filter(Boolean).join(' · '),
        }})} />
      </View>
    </Card>
  );
}

function Report({ run }: {run: GeniRun}) {
  const { s } = useTheme();
  const { view, client, state, open } = useGeni();
  const session = view.sessions.find(row => row.id === run.session);
  return (
    <>
      <Text style={s.h2}>{run.title}</Text>
      <Text style={s.meta}>{[run.agent, run.host, geniDate(run.at), run.status].join(' · ')}</Text>
      {run.stale && <Tip warn>Sources have changed. Review the latest sessions before acting.</Tip>}
      {session && <Button title="Open session" onPress={() => open(session)} />}
      {!!run.sources.length && <Card><Text style={s.section}>Sources</Text><Links ids={run.sources} /></Card>}
      {run.findings?.length ? run.findings.map((item, i) => <Finding key={i} item={item} />) :
        run.result ? <Card><ChatText text={run.result} /><Copy text={run.result} /></Card> :
        <Tip>{run.status === 'working' ? 'This page will update when the agent finishes.' : run.status === 'waiting' ?
          'The agent needs an answer.' : run.status === 'sending' ? 'Sending the task…' : 'No report available.'}</Tip>}
      {!run.seen && (run.status === 'done' || !!run.result) && (
        <Button title="Mark reviewed" disabled={state.busy} onPress={() => { client.change({ op: 'seen', id: run.id }); }} />
      )}
    </>
  );
}

export function CallPage({page}: {page: GeniPage}) {
  const { view } = useGeni();
  switch (page.page) {
    case 'delegate': return <Delegate initial={page.call} edit={page.edit} />;
    case 'usage': return <Usage />;
    case 'calls': return <ScheduledJobs />;
    case 'workers': return <Workers />;
    case 'worker': return <Workers id={page.id} />;
    case 'report': {
      const run = view.runs.find(row => row.id === page.id);
      return run ? <Report run={run} /> : <Tip>That report is no longer available.</Tip>;
    }
  }
  return null;
}

const styles = StyleSheet.create({
  track: { height: 6, borderRadius: 4 },
  level: { height: 6, borderRadius: 4 },
  tick: { position: 'absolute', width: 2, height: 10, top: -2 },
});
