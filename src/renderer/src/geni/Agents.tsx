import { ASSISTANT_PURPOSE, ASSISTANT_ROLE, assistantName, jobRoutes, latestWorkLabel, routeLabel, workAction, workModel } from '@shared/geni-presence'
import { Routine } from './Memory'
import { Goal } from './Goal'
import { canDraftForGoal } from '@shared/geni-goal'
import { nextCard } from '@shared/geni-card'
import { useEffect, useState } from 'react'
import { geniDate, geniTarget, geniTaskName, type GeniEvidence, type GeniInsight, type GeniProposal,
  type GeniRequestItem, type GeniSession } from '@shared/geni'
import { agentReport, GENI_PROGRESS_LIMIT, beforeReleaseMeeting, insightAction, matchesSession, questionKey } from '@shared/geni-logic'
import { AgentMark } from '../AgentMark'
import { Icon, type IconName } from '../Icon'
import { GeniSessionRow, Heading, Links, Row, Section, SessionPicker, Time, ToolButton } from './Common'
import { useGeni } from './desktop'

const styles: Record<GeniInsight['kind'], [IconName, string]> = {
  duplicate: ['copy', 'Matching work'], blocked: ['alert', 'Blocked'], failure: ['alert', 'Needs attention'],
  waiting: ['clock', 'Waiting for you'], question: ['ask', 'Shared question'], result: ['file', 'Agent report'],
  schedule: ['calendar', 'Agent call'], capacity: ['usage', 'Allowance'], overlap: ['alert', 'Possible conflict'],
  meeting: ['calendar', 'Coming up'], suggestion: ['sparkle', 'Geni suggests']
}

function useEvidence(ids: string[], versions: string[]) {
  const [evidence, set] = useState<GeniEvidence[]>([])
  const { client } = useGeni()
  const key = ids.join(' ') + '/' + versions.join(' ')
  useEffect(() => {
    if (!ids.length) return
    let current = true
    const timer = setTimeout(() => {
      void client.updates(ids).then(result => {
        if (current) set(result)
      }).catch(() => {})
    }, 180)
    return () => { current = false; clearTimeout(timer) }
  }, [key])
  return evidence.filter(row => ids.some((id, i) => row.id === id && versions[i] === row.version))
}

export function Insight({ item, full = false }: { item: GeniInsight; full?: boolean }) {
  const { view, client, state } = useGeni()
  const { kind, sources } = item
  const later = beforeReleaseMeeting(view!, item)
  const [, label] = styles[kind]
  const session = view!.sessions.find(s => s.id === sources[0])
  const dismiss = async () => {
    if (await client.change({ op: 'dismiss', id: item.id }) && full) client.back()
  }
  const open = () => client.insight(item)
  const title = insightAction(item, session)
  return <article className="g-focus" data-urgent={item.priority <= 2} aria-label={label}>
    <div className="g-line"><h3>{item.title}</h3>
      {kind !== 'duplicate' && <ToolButton title="Dismiss recommendation" icon="close" size={13} onClick={() => void dismiss()} disabled={state.busy} />}
    </div>
    <p>{item.detail}</p>
    <div className="g-actions">
      {!!sources.length && <Links ids={sources} max={3} />}
      <button className="link" onClick={open}>{title}</button>
      {kind === 'duplicate' && <button className="link" onClick={() => void dismiss()}>Keep both</button>}
      {later && <button className="link" onClick={() => client.review({ kind: 'call', call: later.call })}>
        <Icon name="clock" size={13} />{later.label}</button>}
      {item.event && kind !== 'meeting' && <button className="link" onClick={() => client.meeting(item.event)}>Meeting brief</button>}
    </div>
  </article>
}

export function AgentHome() {
  const { client, view, state, openTask } = useGeni()
  const v = view!
  const { kind, focus, recent, priority, more, status, changed } = nextCard(v)
  const next = focus.next
  const conversation = !!state.messages.length || !!state.pending
  if (conversation && (kind === 'empty' || kind === 'recent') && !changed?.length) return null
  return <>
    <section className="g-next" aria-label="Next action">
      {kind === 'goal' ? <Goal /> : kind === 'todo' && next ? <>
        <small>{focus.summary} · {v.host}</small>
        <b>{next.item.text}</b>
        {next.session && <p>{next.session.agent} · {next.session.host} · {next.session.status}</p>}
        <div className="g-actions">
          {next.session && <button onClick={() => openTask(next.session!.id)}>Open session</button>}
          {next.rank === 1 && <button onClick={() => client.review({ kind: 'todo', change: {
            action: 'done', done: true, ref: { line: next.item.line, text: next.item.text } } })}>Review completion</button>}
          <button onClick={() => client.show('checks')}>{next.rank === 2 ? 'Work through To-do' : 'To-do checks'}</button>
        </div>
      </> : kind === 'insight' ? <Insight item={priority} /> : kind === 'recent' ? <>
        <b>{recent.session.title}</b><small>{recent.status}</small>
        {recent.detail && <p>{recent.detail}</p>}
        <button className="link" onClick={() => openTask(recent.session.id)}>Open session <Icon name="geniExternal" size={13} /></button>
      </> : <>
        <b>What should we work on?</b>
        <p>Ask me to show a session, check usage or work through your to-dos.</p>
        <div className="g-actions"><button onClick={() => client.show('todo')}>Open To-do</button>
          <button onClick={() => client.show('agents')}>Open Agents</button></div>
      </>}
      {more > 0 && <button className="link" onClick={() => client.show('decisions')}>View all decisions · {v.insights.length}</button>}
      {v.team && !conversation && <button className="link" onClick={() => client.push({ page: 'team' })}>
        {v.team.length ? 'My team · ' + v.team.length : 'Set up my team'}</button>}
    </section>
    {!conversation && !!v.sessions.length && <div className="g-line">
      <small>{status}</small><button className="link" onClick={() => client.show('updates')}>Get updates</button>
    </div>}
    {!!changed?.length && <div className="g-line">
      <button className="link" onClick={() => client.push({ page: 'pick', action: 'review', ids: changed.map(s => s.id) })}>Changed while paused · {changed.length}</button>
      <ToolButton title="Dismiss catch-up" icon="close" onClick={() => void client.change({ op: 'catch-up' }, undefined, true)} /></div>}
  </>
}

export function LatestUpdates() {
  const { view, state, openTask, client } = useGeni()
  const groups = agentReport(view!.sessions, state.latest)
  return <>
    <Heading>Latest updates</Heading>
    <p className="g-sub">From shared sessions. No messages sent.</p>
    {groups.map(group => <div className="g-progress g-report" key={group.title}>
      <h4>{group.title} <small>{group.rows.length}</small></h4>
      {group.rows.map(({ session, detail }) => <button key={session.id}
        aria-label={'Open session ' + session.title} onClick={() => openTask(session.id)}>
        <AgentMark name={session.agent} runner={session.runner} quiet />
        <span><b>{session.title} <Icon name="geniExternal" size={13} /></b>
          <small>{geniTaskName(session)}{group.title === 'Recent' ? ' · ' + session.status : ''}</small>
          {detail && <span>{detail}</span>}
        </span>
      </button>)}
    </div>)}
    {!groups.length && <p className="g-sub">No shared sessions.</p>}
    {view!.sessions.length > GENI_PROGRESS_LIMIT && <button className="link" onClick={() => client.push({ page: 'sessions' })}>View all sessions</button>}
  </>
}

export function Decisions() {
  const { client, view } = useGeni()
  return <><Heading>Decisions & suggestions</Heading>
    <Routine />
    {!view!.insights.length && <p className="g-sub">Nothing needs your attention.</p>}
    {view!.insights.map(item => <Row key={item.id} icon={styles[item.kind][0]} title={item.title} note={item.detail}
      onClick={() => client.push({ page: 'insight', id: item.id })} />)}
  </>
}

export function Activity() {
  const { client, view, openTask, now } = useGeni()
  const v = view!
  const { detail, active, latest, monitor, running, waiting, next } = now!
  return <><Heading>{assistantName(v)} · {ASSISTANT_ROLE}</Heading>
    <p>{ASSISTANT_PURPOSE} You decide what I send or change.</p>
    {v.checks && <Row title="To-do checks" icon="clock" note={v.checks.frequency + (v.checks.note ? ' · ' + v.checks.note : '')}
      onClick={() => client.show('checks')} />}
    <Section title="Right now">
      {!active.length && <><b>{now!.headline}</b><p>{detail}</p></>}
      {v.goal && <p>Goal · {v.goal.title}</p>}
      {active.map((work, i) => <div className="g-receipt" key={i}>
        <div className="g-line"><b>{workAction(work)}</b><Time at={work.at} /></div>
        <p>{workModel(work)}</p>
      </div>)}
      {latest && <div className="g-receipt">
        <div className="g-line"><b>{latestWorkLabel(latest)}</b><Time at={latest.ended} /></div>
        <p>{workModel(latest)}</p>
      </div>}
      <Row icon="sparkle" title={monitor} note={v.presence?.lastCheck ? 'Last AI check · ' + geniDate(v.presence.lastCheck, v.zone) :
        v.proactive ? 'AI reviews important changes when usage allows' : 'Local rules check for blockers and low allowances'}
        onClick={client.settings} />
      {!v.paused && [...waiting, ...running].map(r => <Row key={r.id} icon="agents" title={r.title}
        note={r.agent + ' · ' + r.host + ' · ' + r.status} onClick={() => client.push({ page: 'report', id: r.id })} />)}
      {next && <Row icon="clock" title="Next agent call" note={geniDate(next.due, v.zone)}
        onClick={() => client.push({ page: 'calls' })} />}
    </Section>
    <Section title={'AI on ' + v.host} detail={<button className="link" onClick={() => client.push({ page: 'usage' })}>Usage</button>}>
      {jobRoutes(v.connection).map(([label, route]) => <div key={label} className="g-model">
        <small>{label}</small><span>{routeLabel(route)}{!route.available && ' · Offline'}</span>
      </div>)}
    </Section>
    <Heading>Activity</Heading>
    {!view!.activity.length && <p className="g-sub">Reviewed changes and agent reports will appear here.</p>}
    {view!.activity.map(row => <div key={row.id} className="g-receipt">
      <div className="g-line"><b>{row.label}</b><Time at={row.at} /></div>
      <p>{row.detail}</p>
      <div className="g-actions">
        {row.session && <button className="link" onClick={() => openTask(row.session!)}>Open session <Icon name="corner" size={12} /></button>}
        {row.run && view!.runs.some(r => r.id === row.run) && <button className="link" onClick={() => client.push({ page: 'report', id: row.run! })}>View call</button>}
        {row.event && view!.events.some(e => e.id === row.event) && <button className="link" onClick={() => client.meeting(row.event)}>View meeting</button>}
      </div>
    </div>)}
  </>
}

export function Sessions({ action, ids }: { action?: string; ids?: string[] }) {
  const { view, client } = useGeni()
  const [search, set] = useState('')
  const rows = view!.sessions.filter(s => (!ids || ids.includes(s.id)) && (action !== 'message' || s.online && s.send) &&
    matchesSession(s, search))
  return <><Heading>{action === 'message' ? 'Message an agent' : 'Sessions'}</Heading>
    <input type="search" aria-label="Find sessions" placeholder="Search sessions and devices" value={search} onChange={e => set(e.target.value)} />
    {!rows.length && <p className="g-sub">No matching sessions are available.</p>}
    {rows.map(s => <GeniSessionRow key={s.id} session={s} onClick={action === 'message' ?
      () => client.review({ kind: 'session', decision: { ...geniTarget(s), action: 'send', text: '' } }) : undefined} />)}
  </>
}

function Request({ item: q, session: s }: { item: GeniRequestItem; session: GeniSession }) {
  const { client, openTask } = useGeni()
  const target = { ...geniTarget(s), request: q.id }
  return <div className="g-confirm">
    <b>{q.kind === 'question' ? 'Question' : q.kind === 'command' ? 'Command' : 'File change'}</b>
    <pre>{q.text}</pre>{q.folder && <small>{q.folder}</small>}{q.danger && <p className="g-danger">{q.danger}</p>}
    <div className="g-actions">
      {q.canAnswer && <button className="primary small" onClick={() => client.review({ kind: 'session', decision: { ...target, action: 'reply', text: '' } })}>Answer</button>}
      {q.choices?.map((word, choice) => <button key={choice} onClick={() => client.review({ kind: 'session', decision: { ...target, action: 'choose', choice } })}>{word}</button>)}
      {q.canDecide && <button onClick={() => client.review({ kind: 'session', decision: { ...target, action: 'decide', allow: true } })}>Review approval</button>}
      {q.canRefuse && <button onClick={() => client.review({ kind: 'session', decision: { ...target, action: 'decide', allow: false } })}>Refuse</button>}
      {!q.canDecide && !q.canAnswer && !q.choices && <button className="link" onClick={() => openTask(s.id)}>Review in session</button>}
    </div>
  </div>
}

export function SessionDetail({ session: s }: { session: GeniSession }) {
  const { client, openTask } = useGeni()
  const [update] = useEvidence([s.id], [s.version])
  const target = geniTarget(s)
  return <>
    <Heading>{s.title}</Heading>
    <p className="g-sub">{geniTaskName(s)} · {s.project}</p>
    <div className="g-line"><b>{s.status}</b><small>{geniDate(s.at)}</small></div>
    <p className="g-words">{update?.text || s.line}</p>
    <button className="g-action" onClick={() => openTask(s.id)}>Open session <Icon name="corner" /></button>
    {s.requests.map(q => <Request key={q.id} item={q} session={s} />)}
    {s.terminal && <p className="g-sub">Use this agent’s terminal for input.</p>}
    <div className="g-actions">
      {s.send && <button onClick={() => client.review({ kind: 'session', decision: { ...target, action: 'send', text: '' } })}>Message</button>}
      {s.stop && <button onClick={() => client.review({ kind: 'session', decision: { ...target, action: 'stop' } })}>Stop turn</button>}
      {s.yolo?.change && <button onClick={() => client.review({ kind: 'session', decision: { ...target, action: 'yolo', enabled: !s.yolo!.enabled } })}>
        Turn YOLO {s.yolo.enabled ? 'off' : 'on'}</button>}
    </div>
    {s.yolo?.enabled && <p className="g-sub">{s.yolo.until ? 'YOLO ends by ' + geniDate(s.yolo.until) : 'YOLO is active.'}</p>}
  </>
}

export function AnswerTogether({ ids }: { ids: string[] }) {
  const { view, client, state } = useGeni()
  const [original] = useState(() => view!.sessions.filter(s => ids.includes(s.id)))
  const [picked, setPicked] = useState(ids.slice(0, 12))
  const [text, setText] = useState('')
  const sessions = original.filter(s => picked.includes(s.id))
  const changed = sessions.some(s => !view!.sessions.some(row => row.version === s.version && row.id === s.id))
  const submit = async () => {
    const result = await client.change({ op: 'answers', decisions: sessions.map(s => ({
      ...geniTarget(s), action: 'reply', request: s.requests[0].id, text: text.trim()
    })) })
    if (!result) return
    if (result.failed?.length) setPicked(result.failed)
    else client.home()
  }
  return <>
    <Heading>Answer together</Heading>
    <p className="g-words">{original[0] && questionKey(original[0])}</p>
    <SessionPicker view={view!} value={picked} sessions={original} onChange={setPicked} />
    <textarea rows={4} autoFocus placeholder="Your answer" value={text} onChange={e => setText(e.target.value)} maxLength={4000} />
    {changed && <p className="g-danger">A question changed. Review the current sessions before responding.</p>}
    <button className="primary" disabled={!sessions.length || !text.trim() || state.busy || changed} onClick={() => void submit()}>
      Send to {sessions.length} {sessions.length === 1 ? 'session' : 'sessions'}</button>
  </>
}

export function DecisionReview({ decision: d, epoch }: { decision: Extract<GeniProposal, { kind: 'session' }>['decision']; epoch: string }) {
  const { view, client, openTask, state } = useGeni()
  const s = view!.sessions.find(s => s.id === d.id)
  const keep = d.action === 'stop' && d.keep ? view!.sessions.find(s => s.id === d.keep?.id) : undefined
  const evidence = useEvidence(keep && s ? [keep.id, s.id] : [], keep && s ? [keep.version, s.version] : [])
  const [text, setText] = useState('text' in d ? d.text : '')
  if (!s) return <p className="g-sub">The session is no longer shared.</p>
  const changed = s.version !== d.version || epoch !== view!.epoch || d.action === 'stop' && d.keep && d.keep.version !== keep?.version ||
    d.action === 'send' && !!d.goalId && (view?.goal?.id !== d.goalId || !view.goal.sources.includes(s.id) || !canDraftForGoal(s))
  const q = 'request' in d ? s.requests.find(q => q.id === d.request) : undefined
  const title = d.action === 'send' ? 'Send message' : d.action === 'stop' ? 'Stop turn' : d.action === 'yolo' ? (d.enabled ? 'Turn YOLO on' : 'Turn YOLO off') :
    d.action === 'decide' ? d.allow ? 'Allow once' : 'Refuse request' : 'Send answer'
  async function apply() {
    const result = await client.change({ op: 'session', decision: 'text' in d ? { ...d, text: text.trim() } : d }, epoch)
    if (result) client.home()
  }
  return <>
    <Heading>{keep ? 'Compare sessions' : title}</Heading>
    {keep && <>
      <div className="g-confirm"><b>Keep running</b><GeniSessionRow session={keep} open />
        <p>{evidence.find(e => e.id === keep.id)?.text || keep.line}</p></div>
      <p className="g-sub">Both sessions have the same opening instruction in this project. Check the work before stopping a turn.</p>
    </>}
    <div className="g-confirm">
      {keep && <b>Stop this turn</b>}
      <GeniSessionRow session={s} open />
      {d.action === 'stop' && <p>{evidence.find(e => e.id === s.id)?.text || s.line}</p>}
      {q && <><pre>{q.text}</pre>{q.folder && <small>{q.folder}</small>}{q.danger && <p className="g-danger">{q.danger}</p>}</>}
      {d.action === 'choose' && <b>{q?.choices?.[d.choice]}</b>}
      {d.action === 'send' && d.quote && <blockquote>{d.quote}</blockquote>}
      {'text' in d && <textarea autoFocus rows={5} maxLength={4000} placeholder="Write a message" aria-label="Message" value={text} onChange={e => setText(e.target.value)} />}
      {d.action === 'send' && <p>{assistantName(view)} will send this on your behalf. The agent may queue it until the current turn ends.</p>}
      {d.action === 'yolo' && d.enabled && <>
        <p className="g-danger">The agent can run commands and change files without asking, including pending actions. Changes may be irreversible.</p>
        {s.requests.filter(r => r.kind !== 'question').map(r => <pre key={r.id}>{r.text}</pre>)}
        <p>Automatic approval ends with this turn, after 10 minutes, or when you pause Geni.</p>
      </>}
      {d.action === 'stop' && <p>Work already done will remain. A running command may finish.</p>}
    </div>
    {changed ? <>
      <p className="g-danger">The session changed since this review opened.</p>
      <button onClick={() => client.replace({ page: 'session', id: s.id })}>Review latest session</button>
    </> : !view!.connection.tools ? <button onClick={() => openTask(s.id)}>Continue manually in Agents</button> :
      <div className="g-actions"><button onClick={client.back}>{keep ? 'Keep both' : 'Cancel'}</button>
        <button className={'primary' + (d.action === 'stop' || d.action === 'yolo' && d.enabled ? ' stop' : '')}
          onClick={() => void apply()} disabled={state.busy || 'text' in d && !text.trim()}>{title}</button></div>}
  </>
}
