import { Routine } from './Memory';
import React, { useEffect, useState } from 'react';
import { Text, View } from 'react-native';
import {
  GENI_SOURCE_LIMIT, geniDate, geniTarget, geniTaskName, type GeniDecision,
  type GeniEvidence, type GeniInsight, type GeniRequestItem, type GeniSession, type GeniTodo,
} from '../../../src/shared/geni';
import { agentScope, type GeniPage } from '../../../src/shared/geni-client';
import { matchesSession, questionKey } from '../../../src/shared/geni-logic';
import { commonReview, type GeniNative } from '../../../src/shared/geni-review';
import { Button, useTheme } from '../ui';
import { Card, Chip, Field, Glyph, Item, Links, Tip, useGeni, g } from './Common';

function Insight({ item }: { item: GeniInsight }) {
  const { s, colors } = useTheme();
  const { client, view, state } = useGeni();
  const { kind, sources } = item;
  const session = view.sessions.find(row => row.id === sources[0]);
  const label = item.run ? 'View report' : item.job ? 'View schedule' : kind === 'duplicate' ? 'Compare sessions' :
    kind === 'capacity' ? 'Check usage' : kind === 'question' ? 'Answer together' : kind === 'meeting' ? 'Prepare' :
    item.proposal?.kind === 'call' ? 'Review check' : session?.requests.length ? 'Review request' : 'Review session';
  return (
    <Card>
      <View style={g.row}>
        <Text style={[s.section, s.grow, {color: item.priority <= 2 ? colors.wait : colors.accent}]}>
          {item.priority <= 2 ? 'Needs attention' : kind === 'result' ? 'Agent report' : 'Suggested next step'}
        </Text>
        <Glyph label={kind === 'duplicate' ? 'Keep both' : 'Dismiss suggestion'} icon="close" disabled={state.busy}
          onPress={() => { client.change({ op: 'dismiss', id: item.id }); }} />
      </View>
      <Text style={s.device}>{item.title}</Text>
      <Text style={s.text}>{item.detail}</Text>
      {!!sources.length && <Links ids={sources.slice(0, 2)} />}
      <View style={g.wrap}>
        <Chip label={label} active onPress={() => client.insight(item)} />
        {item.event && kind !== 'meeting' && <Chip label="Meeting brief" onPress={() => client.meeting(item.event)} />}
      </View>
    </Card>
  );
}

export function AgentHome() {
  const { client, view, state } = useGeni();
  const { s } = useTheme();
  const { working, waiting, devices } = agentScope(view);
  const [first, ...other] = view.insights;
  const catchUp = view.catchUp;
  const updates = catchUp && view.sessions.filter(row => row.at > catchUp.from && row.at <= catchUp.to);
  const scheduled = view.schedules.filter(job => !job.finished && !job.paused).length;
  return (
    <>
      <Item title={working + ' working  ·  ' + waiting + ' waiting'} label="View sessions"
        detail={devices + (devices === 1 ? ' device' : ' devices') + ' online'} icon="agents"
        onPress={() => client.push({page: 'sessions'})} />
      {!!updates?.length && <Card tint>
        <View style={g.row}>
          <Text style={[s.title, s.grow]}>Changed while paused</Text>
          <Glyph label="Dismiss catch-up" icon="close" onPress={() => { client.change({ op: 'catch-up' }, undefined, true); }} />
        </View>
        <Links ids={updates.map(row => row.id)} />
      </Card>}
      {first ? (
        <>
          <Insight item={first} />
          {!!other.length && <Button title={other.length + ' more to review'} onPress={() => client.push({page: 'decisions'})} />}
        </>
      ) : !state.messages.length && !state.pending && (
        <Card>
          <Text style={s.device}>{view.sessions.length ? 'Nothing needs a decision' : 'Keep your agents in sync'}</Text>
          <Text style={s.secondary}>{view.sessions.length ?
            'I’ll flag blockers, duplicate work and low allowances as sessions change.' :
            'Start a task or open a session in Agents. I’ll watch for decisions and help you share the work.'}</Text>
        </Card>
      )}
      <Routine />
      <View style={g.wrap}>
        <Chip label="Get updates" icon="refresh" disabled={!!state.pending || !view.sessions.length}
          onPress={() => { client.run('/updates'); }} />
        <Chip label="Delegate" icon="agents" onPress={() => { client.run('/delegate'); }} />
        <Chip label="Usage" icon="usage" onPress={() => client.push({page: 'usage'})} />
      </View>
      <Card>
        <Item title="Agent calls" icon="calendar" detail={scheduled ? scheduled + ' scheduled' : 'Set up a check or review results'}
          onPress={() => client.push({page: 'calls'})} />
        <Item divider title="Activity" icon="history" detail={view.activity[0]?.label}
          onPress={() => client.push({page: 'activity'})} />
      </Card>
    </>
  );
}

function Activity() {
  const { s } = useTheme();
  const { view, client, open } = useGeni();
  return (
    <>
      <Text style={s.h2}>Activity</Text>
      {!view.activity.length && <Tip>Geni’s actions and skipped calls will appear here.</Tip>}
      {view.activity.map(item => {
        const session = view.sessions.find(row => row.id === item.session);
        return <Card key={item.id}>
          <Text style={s.meta}>{geniDate(item.at)}</Text>
          <Text style={s.title}>{item.label}</Text>
          <Text style={s.text} selectable>{item.detail}</Text>
          <View style={g.wrap}>
            {session && <Chip label="Open session" icon="agents" onPress={() => open(session)} />}
            {item.run && <Chip label="View report" onPress={() => client.push({ page: 'report', id: item.run! })} />}
            {view.events.some(row => row.id === item.event) && <Chip label="Meeting brief" onPress={() => client.meeting(item.event)} />}
          </View>
        </Card>;
      })}
    </>
  );
}

function Sessions({ ids, message }: {ids?: string[]; message?: boolean}) {
  const { view, client } = useGeni();
  const { s } = useTheme();
  const [search, setSearch] = useState('');
  const sessions = view.sessions.filter(row => (!ids || ids.includes(row.id)) && (!message || row.online && row.send) &&
    matchesSession(row, search));
  return (
    <>
      <Text style={s.h2}>{message ? 'Message an agent' : 'Shared sessions'}</Text>
      <Field label="Search sessions" placeholder="Agent, project or device" value={search} onChangeText={setSearch} />
      <Card>
        {!sessions.length && <Text style={s.secondary}>No matching sessions.</Text>}
        {sessions.map((row, i) => <Item key={row.id} agent={row.agent} title={row.title} divider={i > 0}
          detail={geniTaskName(row) + ' · ' + (row.online ? row.status : 'Offline')}
          onPress={() => message ? client.messageSession([row.id]) : client.push({page: 'session', id: row.id})} />)}
      </Card>
    </>
  );
}

function Evidence({ session }: {session: GeniSession}) {
  const { s } = useTheme();
  const { client } = useGeni();
  const { id, version, online } = session;
  const [row, set] = useState<GeniEvidence>();
  useEffect(() => {
    if (!online) return;
    let current = true;
    const timer = setTimeout(() => {
      client.updates([id]).then(items => {
        if (current) set(items.find(item => item.id === id && item.version === version));
      }).catch(() => {});
    }, 200);
    return () => { clearTimeout(timer); current = false; };
  }, [client, id, version, online]);
  return <Text style={s.text} selectable>{row && row.version === version && row.id === id ? row.text : session.line || session.status}</Text>;
}

function RequestText({ item }: {item: GeniRequestItem}) {
  const { s } = useTheme();
  return (
    <>
      <Text style={s.section}>{item.kind === 'question' ? 'Question' : item.kind === 'command' ? 'Command' : 'File change'}</Text>
      <Text style={[s.text, item.kind === 'command' && s.mono]} selectable>{item.text}</Text>
      {!!item.folder && <Text style={s.meta} selectable>{item.folder}</Text>}
      {!!item.danger && <Tip warn>{item.danger}</Tip>}
    </>
  );
}

function Session({ session }: {session: GeniSession}) {
  const { s } = useTheme();
  const { client, open } = useGeni();
  const target = geniTarget(session);
  const review = (decision: GeniDecision) => client.review({ kind: 'session', decision });
  return (
    <>
      <Text style={s.h2}>{session.title}</Text>
      <Text style={s.meta}>{[geniTaskName(session), session.project, session.status, session.at && geniDate(session.at)].filter(Boolean).join(' · ')}</Text>
      <Card>
        <Evidence session={session} />
        <Button title="Open session" onPress={() => open(session)} />
      </Card>
      {session.requests.map(q => {
        const request = q.id;
        return (
          <Card key={request}>
            <RequestText item={q} />
            <View style={g.wrap}>
              {q.canAnswer && <Chip active label="Answer" onPress={() => review({ ...target, action: 'reply', request, text: '' })} />}
              {q.choices?.map((label, choice) => <Chip key={choice} label={label}
                onPress={() => review({ ...target, action: 'choose', request, choice })} />)}
              {q.canDecide && <Chip label="Review approval" onPress={() => review({ ...target, action: 'decide', request, allow: true })} />}
              {q.canRefuse && <Chip label="Refuse" onPress={() => review({ ...target, action: 'decide', request, allow: false })} />}
            </View>
          </Card>
        );
      })}
      {session.terminal && <Tip>Use the agent’s terminal for input.</Tip>}
      <View style={g.wrap}>
        {session.send && <Chip label="Message" icon="send" onPress={() => review({ ...target, action: 'send', text: '' })} />}
        {session.stop && <Chip label="Stop turn" danger onPress={() => review({ ...target, action: 'stop' })} />}
        {session.yolo?.change && <Chip label={'Turn YOLO ' + (session.yolo.enabled ? 'off' : 'on')}
          onPress={() => review({ ...target, action: 'yolo', enabled: !session.yolo!.enabled })} />}
      </View>
      {session.yolo?.enabled && <Tip warn>{session.yolo.until ? 'YOLO ends by ' + geniDate(session.yolo.until) : 'YOLO is active.'}</Tip>}
    </>
  );
}

function Answers({ ids }: {ids: string[]}) {
  const { client, view, state } = useGeni();
  const { s } = useTheme();
  const [original] = useState(() => view.sessions.filter(row => ids.includes(row.id)));
  const [picked, pick] = useState(ids.slice(0, GENI_SOURCE_LIMIT));
  const [text, edit] = useState('');
  const sessions = original.filter(row => picked.includes(row.id));
  const question = original.length ? questionKey(original[0]) : undefined;
  const changed = !question || sessions.some(row => questionKey(row) !== question ||
    !view.sessions.some(now => now.id === row.id && now.version === row.version));
  async function submit() {
    const result = await client.change({ op: 'answers', decisions: sessions.map(row => ({
      ...geniTarget(row), action: 'reply', request: row.requests[0].id, text: text.trim(),
    })) });
    if (!result) return;
    if (result.failed?.length) pick(result.failed);
    else client.home();
  }
  return (
    <>
      <Text style={s.h2}>Answer together</Text>
      <Text style={s.text}>{question}</Text>
      <Card>
        {original.map((row, i) => <Item key={row.id} title={row.title} detail={geniTaskName(row)} agent={row.agent}
          divider={i > 0} selected={picked.includes(row.id)}
          disabled={!picked.includes(row.id) && picked.length >= GENI_SOURCE_LIMIT}
          onPress={() => pick(picked.includes(row.id) ? picked.filter(id => id !== row.id) : [...picked, row.id])} />)}
      </Card>
      <Field label="Your answer" value={text} onChangeText={edit} multiline />
      {changed && <Tip warn>A question changed. Review it before sending your answer.</Tip>}
      <Button title={'Send to ' + sessions.length + (sessions.length === 1 ? ' session' : ' sessions')} primary
        disabled={state.busy || changed || !text.trim() || !sessions.length} onPress={submit} />
    </>
  );
}

function Decision({ decision: d, epoch }: { decision: GeniDecision; epoch: string }) {
  const { view, client, state, open } = useGeni();
  const { s } = useTheme();
  const [text, edit] = useState('text' in d ? d.text : '');
  const session = view.sessions.find(row => row.id === d.id);
  if (!session) return <Tip>This session is no longer shared.</Tip>;
  const keep = d.action === 'stop' && d.keep ? view.sessions.find(row => row.id === d.keep?.id) : undefined;
  const changed = session.version !== d.version || epoch !== view.epoch ||
    (d.action === 'stop' && !!d.keep && d.keep.version !== keep?.version);
  const request = 'request' in d ? session.requests.find(q => q.id === d.request) : undefined;
  const title = d.action === 'send' ? 'Send message' : d.action === 'stop' ? 'Stop turn' :
    d.action === 'yolo' ? (d.enabled ? 'Turn YOLO on' : 'Turn YOLO off') :
    d.action === 'decide' ? d.allow ? 'Allow once' : 'Refuse request' : 'Send answer';
  const apply = async () => {
    const result = await client.change({ op: 'session', decision: 'text' in d ? {...d, text: text.trim()} : d }, epoch);
    if (result) client.home();
  };
  return (
    <>
      <Text style={s.h2}>{keep ? 'Compare sessions' : title}</Text>
      {keep && (
        <>
          <Tip>Both sessions started with the same instruction in this project. Check their progress before stopping one.</Tip>
          <Card>
            <Text style={s.section}>Keep running</Text>
            <Links ids={[keep.id]} />
            <Evidence session={keep} />
          </Card>
        </>
      )}
      <Card>
        {keep && <Text style={s.section}>Stop this turn</Text>}
        <Links ids={[session.id]} />
        {request && <RequestText item={request} />}
        {d.action === 'choose' && <Text style={s.title}>{request?.choices?.[d.choice]}</Text>}
        {d.action === 'send' && !!d.quote && <Tip>{d.quote}</Tip>}
        {'text' in d && <Field label={d.action === 'reply' ? 'Your answer' : 'Message'} multiline value={text} onChangeText={edit} />}
        {d.action === 'send' && <Text style={s.meta}>Sent as Geni on your behalf. The agent may queue it until the current turn ends.</Text>}
        {d.action === 'stop' && (
          <>
            <Evidence session={session} />
            <Tip warn>Work already done will remain. A running command may finish.</Tip>
          </>
        )}
        {d.action === 'yolo' && d.enabled && (
          <>
            <Tip warn>The agent can run commands and change files without asking, including pending actions. Changes may be irreversible.</Tip>
            {session.requests.filter(row => row.kind !== 'question').map(row => <RequestText key={row.id} item={row} />)}
            <Text style={s.secondary}>Automatic approval ends with this turn, after 10 minutes, or when you pause Geni.</Text>
          </>
        )}
      </Card>
      {changed ? <>
        <Tip warn>The session changed since this review opened.</Tip>
        <Button title="Review latest session" onPress={() => client.replace({page: 'session', id: session.id})} />
      </> : !view.connection.tools ? <Button title="Continue in Agents" onPress={() => open(session)} /> : (
        <Button title={title} primary disabled={state.busy || ('text' in d && !text.trim())} onPress={apply} />
      )}
      <Button title={keep ? 'Keep both' : 'Cancel'} onPress={client.back} link />
    </>
  );
}

function TodoReview({ change, epoch }: {change: GeniTodo; epoch: string}) {
  const { s } = useTheme();
  const { client, view, state, addTodo } = useGeni();
  const [text, edit] = useState('text' in change ? change.text : '');
  const current = 'ref' in change && view.todos.find(row => row.line === change.ref.line && row.text === change.ref.text);
  const title = change.action === 'add' ? 'Add to-do' : change.action === 'remove' ? 'Remove to-do' :
    change.action === 'link' ? (change.task ? 'Link session' : 'Unlink session') :
    change.action === 'edit' ? 'Edit to-do' : change.done ? 'Mark done' : 'Reopen to-do';
  const apply = async () => {
    if (change.action === 'add') {
      if (!addTodo(text.trim())) { client.error('Open To-do and check your list on this phone.'); return; }
      client.tell('Added to To-do on this phone.');
    } else if (!await client.change({op: 'todo', change: change.action === 'edit' ? {...change, text: text.trim()} : change}, epoch)) return;
    client.home();
  };
  return (
    <>
      <Text style={s.h2}>{title}</Text>
      <Text style={s.secondary}>{change.action === 'add' ? 'On this phone' : 'On ' + view.host}</Text>
      {'ref' in change && <Text style={s.text}>{change.ref.text}</Text>}
      {change.action === 'link' && change.task && <Links ids={[change.task]} />}
      {'text' in change && <Field label="To-do" value={text} onChangeText={edit} maxLength={1000} />}
      {'ref' in change && !current ? <Tip warn>This to-do changed. Review it on your desktop.</Tip> :
        <Button title={title} disabled={state.busy || ('text' in change && !text.trim())} primary={change.action !== 'remove'}
          danger={change.action === 'remove'} onPress={apply} />}
    </>
  );
}

function NativeReview({ proposal, epoch }: { proposal: GeniNative; epoch: string }) {
  const { client, view, state, agents, todo } = useGeni();
  const { s } = useTheme();
  const item = commonReview(view, proposal);
  if (!item) return <Tip>Review this action in Togle on {view.host}.</Tip>;
  const { route } = item;
  async function confirm() {
    switch (route.kind) {
      case 'agents': client.back(); agents(); break;
      case 'todo': client.back(); todo(); break;
      case 'change': if (await client.change(route.value, epoch)) client.back(); break;
      case 'page': client.replace(route.value); break;
      case 'meeting': client.meeting(route.id); break;
    }
  }
  return (
    <>
      <Text style={s.h2}>{item.title}</Text>
      {!!item.detail && <Text style={s.text}>{item.detail}</Text>}
      {route.kind !== 'missing' && <Button title={route.kind === 'change' ? item.title : 'Continue'} primary={!item.danger}
        disabled={state.busy} danger={item.danger} onPress={confirm} />}
      <Button title="Cancel" onPress={client.back} link />
    </>
  );
}

export function AgentPage({page}: {page: GeniPage}) {
  const { view } = useGeni();
  const { s } = useTheme();
  switch (page.page) {
    case 'activity': return <Activity />;
    case 'decisions': return <>
      <Text style={s.h2}>To review</Text>
      {!view.insights.length && <Tip>Nothing needs your attention.</Tip>}
      {view.insights.map(item => <Insight key={item.id} item={item} />)}
    </>;
    case 'insight': {
      const found = view.insights.find(item => item.id === page.id);
      return found ? <Insight item={found} /> : <Tip>This suggestion has been resolved.</Tip>;
    }
    case 'sessions': return <Sessions />;
    case 'pick': return <Sessions message={page.action === 'message'} ids={page.ids} />;
    case 'session': {
      const session = view.sessions.find(row => row.id === page.id);
      return session ? <Session session={session} /> : <Tip>This session is no longer available.</Tip>;
    }
    case 'answers': return <Answers ids={page.ids} />;
    case 'review': {
      const p = page.proposal;
      if (p.kind === 'session') return <Decision decision={p.decision} epoch={page.epoch} />;
      if (p.kind === 'todo') return <TodoReview change={p.change} epoch={page.epoch} />;
      if (p.kind === 'native') return <NativeReview proposal={p} epoch={page.epoch} />;
      if (p.kind === 'open') return <Links ids={[p.id]} />;
    }
  }
  return null;
}
