import { ASSISTANT_PURPOSE, ASSISTANT_ROLE, assistantName, assistantStatus, jobRoutes, latestWorkLabel, routeLabel, workAction, workModel } from '../../../src/shared/geni-presence';
import { Routine } from './Memory';
import React, { useEffect, useState } from 'react';
import { Pressable, StyleSheet, Text, View } from 'react-native';
import {
  GENI_SOURCE_LIMIT, geniDate, geniTarget, geniTaskName, type GeniDecision,
  type GeniEvidence, type GeniInsight, type GeniRequestItem, type GeniSession, type GeniTodo,
} from '../../../src/shared/geni';
import { agentScope, type GeniPage } from '../../../src/shared/geni-client';
import { agentReport, GENI_PROGRESS_LIMIT, beforeReleaseMeeting, insightAction, matchesSession, questionKey, recentAgentWork } from '../../../src/shared/geni-logic';
import { commonReview, type GeniNative } from '../../../src/shared/geni-review';
import { AgentMark, Icon } from '../icons';
import { Button, useTheme } from '../ui';
import { Card, Chip, Field, Glyph, Item, Links, Tip, useGeni, g } from './Common';

const styles = StyleSheet.create({
  section: { borderTopWidth: 1, paddingTop: 13, gap: 7 },
  reportRow: { flexDirection: 'row', gap: 10, paddingVertical: 10 },
  reportHeading: { marginTop: 6 },
  reportTitle: { flexShrink: 1 },
  dismiss: { marginVertical: -10, marginRight: -6 },
  detail: { fontSize: 14, lineHeight: 21 },
  link: { flexDirection: 'row', alignItems: 'center', gap: 5, minHeight: 40 },
  links: { justifyContent: 'space-between' },
  action: { minHeight: 44, flexDirection: 'row', alignItems: 'center', gap: 5 },
  actions: { flexDirection: 'row', alignItems: 'stretch', gap: 6 },
  shortcut: { flexGrow: 1, flexShrink: 1, borderRadius: 11, borderWidth: 1, paddingHorizontal: 4,
    minHeight: 44, alignItems: 'center', justifyContent: 'center', flexDirection: 'row', gap: 4 },
  center: { flexShrink: 1, textAlign: 'center' },
});

function Insight({ item }: { item: GeniInsight }) {
  const { s, colors } = useTheme();
  const { client, view, state, open } = useGeni();
  const { kind, sources } = item;
  const later = beforeReleaseMeeting(view, item);
  const session = view.sessions.find(row => row.id === sources[0]);
  const label = insightAction(item, session);
  return (
    <View style={[styles.section, {borderColor: colors.line}]}>
      <View style={g.row}>
        <Text style={[s.title, s.grow]}>{item.title}</Text>
        <View style={styles.dismiss}>
          <Glyph label={kind === 'duplicate' ? 'Keep both' : 'Dismiss suggestion'} icon="close" disabled={state.busy}
            onPress={() => { client.change({ op: 'dismiss', id: item.id }); }} />
        </View>
      </View>
      <Text style={[s.text, styles.detail]}>{item.detail}</Text>
      <View style={[g.wrap, styles.links]}>
        {sources.slice(0, 2).map(id => {
          const row = view.sessions.find(r => r.id === id);
          return row ? <Pressable key={id} accessibilityRole="button" accessibilityLabel={'Open ' + row.title}
            style={styles.action} onPress={() => open(row)}>
            <Text style={[s.label, styles.center, {color:colors.muted}]} numberOfLines={2}>{row.title}</Text>
            <Icon name="geniExternal" size={14} color={colors.muted} />
          </Pressable> : null;
        })}
        <Button link title={label} onPress={() => client.insight(item)} />
        {later && <Button link title={later.label} onPress={() => client.review({ kind: 'call', call: later.call })} />}
        {item.event && kind !== 'meeting' && <Button link title="Meeting brief" onPress={() => client.meeting(item.event)} />}
      </View>
    </View>
  );
}

export function AgentHome() {
  const { client, view, state, open } = useGeni();
  const { s, colors } = useTheme();
  const { working, waiting, devices } = agentScope(view);
  const featured = view.insights.slice(0, 3);
  const remaining = view.insights.length - featured.length;
  const catchUp = view.catchUp;
  const updates = catchUp && view.sessions.filter(row => row.at > catchUp.from && row.at <= catchUp.to);
  const scheduled = view.schedules.filter(job => !job.finished && !job.paused).length;
  const shortcuts = [
    ['Delegate', 'plus', () => { client.run('/delegate'); }],
    ['Agent calls', 'clock', () => client.push({page: 'calls'})],
    ['Usage', 'geniUsage', () => client.push({page: 'usage'})],
  ] as const;
  return (
    <>
      <View style={g.tight}>
        <View style={g.row}>
          <Pressable style={[styles.action, s.grow]} accessibilityRole="button" accessibilityLabel="View sessions"
            onPress={() => client.push({page: 'sessions'})}>
            <Text style={s.meta}>{devices}{'\u00a0'}device{devices !== 1 && 's'} · {working}{'\u00a0'}working · {waiting}{'\u00a0'}waiting</Text>
          </Pressable>
          <Button title="Get updates" link disabled={!!state.pending || !view.sessions.length}
            onPress={() => client.push({page:'updates'})} />
        </View>
        <View style={styles.actions}>
          {shortcuts.map(([label, icon, action]) => <Pressable key={label} onPress={action}
            accessibilityRole="button" accessibilityLabel={label}
            style={({pressed}) => [styles.shortcut, {borderColor: colors.line, backgroundColor: pressed ? colors.tint : colors.surface}]}>
            <Icon name={icon} size={14} color={colors.muted} />
            <Text style={[s.label, styles.center]}>{label}{label === 'Agent calls' && scheduled ? ' · ' + scheduled : ''}</Text>
          </Pressable>)}
        </View>
      </View>
      {!!updates?.length && <Card tint>
        <View style={g.row}>
          <Text style={[s.title, s.grow]}>Changed while paused</Text>
          <Glyph label="Dismiss catch-up" icon="close" onPress={() => { client.change({ op: 'catch-up' }, undefined, true); }} />
        </View>
        <Links ids={updates.map(row => row.id)} />
      </Card>}
      {featured.map(item => <Insight key={item.id} item={item} />)}
      {remaining > 0 && <Button title={remaining + ' more to review'} onPress={() => client.push({page: 'decisions'})} />}
      {!featured.length && !state.messages.length && !state.pending && !updates?.length && (view.sessions.length
        ? recentAgentWork(view.sessions).map(({session, status, detail}) =>
          <View key={session.id} style={[styles.section, {borderColor: colors.line}]}>
            <Text style={s.title}>{session.title}</Text>
            <Text style={s.meta}>{status}</Text>
            {!!detail && <Text style={[s.text, styles.detail]}>{detail}</Text>}
            <Pressable style={styles.link} accessibilityRole="button" accessibilityLabel={'Open ' + session.title}
              onPress={() => open(session)}>
              <Text style={[s.label,{color:colors.accent}]}>Open session</Text>
              <Icon name="geniExternal" size={14} color={colors.accent} />
            </Pressable>
          </View>)
        : <View style={[styles.section, {borderColor:colors.line}]}>
          <Text style={s.title}>No shared sessions yet</Text>
          <Text style={s.secondary}>{view.workers.some(worker => worker.online && worker.start)
            ? 'Choose Delegate to start a task. Progress and decisions will appear here.'
            : 'Share an agent from your desktop to see its progress and decisions here.'}</Text>
        </View>)}
      <Routine />
    </>
  );
}

function LatestUpdates() {
  const { state, view, client, open } = useGeni();
  const { s, colors } = useTheme();
  const groups = agentReport(view.sessions, state.latest);
  return <>
    <Text style={s.device} accessibilityRole="header">Latest updates</Text>
    <Text style={s.secondary}>From shared sessions. No messages sent.</Text>
    {groups.map(group => <View key={group.title}>
      <View style={[g.row, styles.reportHeading]}>
        <Text style={s.title}>{group.title}</Text>
        <Text style={s.meta}>{group.rows.length}</Text>
      </View>
      {group.rows.map(({session, detail}) => <Pressable key={session.id} accessibilityRole="button"
        accessibilityLabel={'Open session ' + session.title} accessibilityHint={detail}
        onPress={() => open(session)} style={styles.reportRow}>
        <AgentMark agent={session.agent} size={23} bare />
        <View style={g.leading}>
          <View style={g.row}>
            <Text style={[s.label, styles.reportTitle, {color:colors.accent}]}>{session.title}</Text>
            <Icon name="geniExternal" size={14} color={colors.accent} />
          </View>
          <Text style={s.meta}>{geniTaskName(session)}{group.title === 'Recent' ? ' · ' + session.status : ''}</Text>
          {!!detail && <Text style={[s.text, styles.detail]}>{detail}</Text>}
        </View>
      </Pressable>)}
    </View>)}
    {!groups.length && <Text style={s.secondary}>No shared sessions.</Text>}
    {view.sessions.length > GENI_PROGRESS_LIMIT && <Button link title="View all sessions" onPress={() => client.push({page:'sessions'})} />}
  </>;
}

function Activity() {
  const { s } = useTheme();
  const { view, client, open } = useGeni();
  const {detail, active, latest, running, waiting, next, monitor} = assistantStatus(view);
  return (
    <>
      <Text style={s.h2}>{assistantName(view)} · {ASSISTANT_ROLE}</Text>
      <Text style={s.text}>{ASSISTANT_PURPOSE} You decide what I send or change.</Text>
      <Card>
        <Text style={s.section}>Right now</Text>
        {!active.length && <Text style={s.title}>{detail}</Text>}
        {active.map((work, i) => <Text key={i} style={s.text}>{workAction(work)} · {workModel(work)}</Text>)}
        {latest && <Text style={s.secondary}>{latestWorkLabel(latest)} · {workModel(latest)} · {geniDate(latest.ended, view.zone)}</Text>}
        <Item title={monitor} icon="sparkle" onPress={client.settings}
          detail={view.presence?.lastCheck ? 'Last AI check · ' + geniDate(view.presence.lastCheck, view.zone) : 'AI suggestions are managed on ' + view.host} />
        {[...waiting, ...running].map(r => <Item key={r.id} title={r.title} detail={r.agent + ' · ' + r.host + ' · ' + r.status}
          onPress={() => client.push({ page: 'report', id: r.id })} />)}
        {next && <Item title="Next agent call" detail={geniDate(next.due, view.zone)} icon="clock" onPress={() => client.push({page: 'calls'})} />}
      </Card>
      <Text style={s.section}>AI on {view.host}</Text>
      <Card>
        {jobRoutes(view.connection).map(([label, route]) => <View key={label} style={g.tight}>
          <Text style={s.meta}>{label}</Text>
          <Text style={s.text}>{routeLabel(route)}{!route.available && ' · Offline'}</Text>
        </View>)}
      </Card>
      <Text style={s.h2}>Activity</Text>
      {!view.activity.length && <Tip>{assistantName(view)}’s actions and skipped calls will appear here.</Tip>}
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
        {d.action === 'send' && <Text style={s.meta}>{assistantName(view)} will send this on your behalf. The agent may queue it until the current turn ends.</Text>}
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
            <Text style={s.secondary}>Automatic approval ends with this turn, after 10 minutes, or when you pause {assistantName(view)}.</Text>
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
    case 'updates': return <LatestUpdates />;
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
