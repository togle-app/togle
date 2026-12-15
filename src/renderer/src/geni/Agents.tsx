import { Routine } from './Memory'
import { useEffect, useState } from 'react'
import { geniDate, geniTarget, geniTaskName, type GeniEvidence, type GeniInsight, type GeniProposal,
  type GeniRequestItem, type GeniSession } from '@shared/geni'
import { matchesSession, questionKey } from '@shared/geni-logic'
import { agentScope } from '@shared/geni-client'
import { Icon, type IconName } from '../Icon'
import { GeniSessionRow, Heading, Links, Row, SessionPicker, Time, ToolButton } from './Common'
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
  const { kind, sources, proposal } = item
  const [icon, label] = styles[kind]
  const sessions = view!.sessions.filter(s => sources.includes(s.id))
  const session = sessions[0]
  const dismiss = async () => {
    if (await client.change({ op: 'dismiss', id: item.id }) && full) client.back()
  }
  const open = () => client.insight(item)
  const title = item.run ? 'View report' : item.job ? 'View schedule' : kind === 'duplicate' ? 'Compare sessions' :
    kind === 'capacity' ? 'Compare usage' : kind === 'question' ? 'Answer together' : kind === 'meeting' ? 'Prepare' :
      proposal?.kind === 'call' ? 'Review check' : session?.requests.length ? 'Review request' : 'Review session'
  return <article className="g-focus" data-urgent={item.priority <= 2}>
    <div className="g-kicker"><Icon name={icon} />{label}<span className="g-grow" />
      <ToolButton title={kind === 'duplicate' ? 'Keep both' : 'Dismiss recommendation'} icon="close" onClick={() => void dismiss()} disabled={state.busy} /></div>
    <h3>{item.title}</h3><p>{item.detail}</p>
    {!!sources.length && <Links ids={sources} max={3} />}
    <div className="g-actions">
      <button className="primary small" onClick={open}>{title}</button>
      {kind === 'duplicate' && <button className="ghost small" onClick={() => void dismiss()}>Keep both</button>}
      {item.event && kind !== 'meeting' && <button className="ghost small" onClick={() => client.meeting(item.event)}>Meeting brief</button>}
    </div>
  </article>
}

export function AgentHome() {
  const { client, view, state } = useGeni()
  const v = view!
  const { working, waiting, devices } = agentScope(v)
  const [first, ...remaining] = v.insights
  const changes = v.catchUp && v.sessions.filter(s => s.at > v.catchUp!.from && s.at <= v.catchUp!.to)
  const active = v.schedules.filter(j => !j.finished && !j.paused).length
  const messages = state.messages.length > 0 || state.pending
  return <>
    <button className="g-scope" onClick={() => client.push({ page: 'sessions' })}>
      <span><b>{working}</b> working</span><span><b>{waiting}</b> waiting</span><span>{devices} device{devices !== 1 && 's'}</span><Icon name="chevron" size={13} />
    </button>
    {!!changes?.length && <div className="g-note">
      <div className="g-line"><b>Changed while paused</b>
        <ToolButton title="Dismiss catch-up" icon="close" onClick={() => void client.change({ op: 'catch-up' }, undefined, true)} /></div>
      <Links ids={changes.map(s => s.id)} />
    </div>}
    {first ? <>
      <Insight item={first} />
      {!!remaining.length && <button className="g-more" onClick={() => client.push({ page: 'decisions' })}>
        {remaining.length} more to review <Icon name="chevron" size={12} /></button>}
    </> : !messages && <div className="g-welcome">
      <h3>{v.sessions.length ? 'Nothing needs a decision' : 'Keep your agents in sync'}</h3>
      <p>{v.sessions.length ? 'I’ll flag blockers, duplicated work and low allowances as your sessions change.' :
        'Open a session in Agents or connect another device. I’ll watch for decisions and help you share the work.'}</p>
    </div>}
    <Routine />
    <div className="g-actions g-quick">
      <button disabled={!v.sessions.length || !!state.pending} onClick={() => void client.run('/updates')}><Icon name="refresh" />Get updates</button>
      <button onClick={() => void client.run('/delegate')}><Icon name="agents" />Delegate</button>
      <button onClick={() => client.push({ page: 'usage' })}><Icon name="usage" />Usage</button>
    </div>
    <div className="g-box g-tight">
      <Row icon="calendar" title="Agent calls" note={active ? active + ' scheduled' : undefined} onClick={() => client.push({ page: 'calls' })} />
      <Row icon="history" title="Activity" note={v.activity[0]?.label} onClick={() => client.push({ page: 'activity' })} />
    </div>
  </>
}

export function Decisions() {
  const { client, view } = useGeni()
  return <><Heading>Decisions & suggestions</Heading>
    {!view!.insights.length && <p className="g-sub">Nothing needs your attention.</p>}
    {view!.insights.map(item => <Row key={item.id} icon={styles[item.kind][0]} title={item.title} note={item.detail}
      onClick={() => client.push({ page: 'insight', id: item.id })} />)}
  </>
}

export function Activity() {
  const { client, view, openTask } = useGeni()
  return <><Heading>Activity</Heading>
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
  const changed = s.version !== d.version || epoch !== view!.epoch || d.action === 'stop' && d.keep && d.keep.version !== keep?.version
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
      {d.action === 'send' && <p>Sent as Geni · on your behalf. The agent may queue it until the current turn ends.</p>}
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
