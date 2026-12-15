import { assistantName } from '@shared/geni-presence'
import { Routine } from './Memory'
import { loginLabel, type ProfileAgent } from '@shared/agent-account'
import { useState } from 'react'
import { GENI_LOCAL, GENI_RESERVES, geniDate, geniJobTitle, geniWorkerName,
  type GeniCall, type GeniFinding, type GeniJobKind, type GeniRun, type GeniWorker } from '@shared/geni'
import { accountLimits, callInstructions, callPreview, capacities, fromLocalFields, localFields,
  remaining, suggestedCall, usageLabel, weekdayAt } from '@shared/geni-logic'
import { Icon } from '../Icon'
import { Copy, Heading, Links, Row, Section, SessionPicker, Toggle, ToolButton } from './Common'
import { useGeni } from './desktop'

export function DateTime({ at, onChange }: { at: number; onChange(at: number): void }) {
  const zone = useGeni().view!.zone
  const [fields, setFields] = useState(() => Number.isFinite(at) ? localFields(at, zone) : { day: '', time: '' })
  function update(day: string, time: string) {
    setFields({ day, time })
    onChange(fromLocalFields(day, time, zone))
  }
  return <><div className="g-date">
    <label>Date<input type="date" value={fields.day} onChange={e => update(e.target.value, fields.time)} /></label>
    <label>Time<input type="time" value={fields.time} onChange={e => update(fields.day, e.target.value)} /></label>
  </div><small>{Number.isFinite(at) ? zone.replaceAll('_', ' ') : 'Choose a valid local time.'}</small></>
}

function Allowance({ left, reserve }: { left?: number; reserve: number }) {
  if (left === undefined) return <small>Allowance unknown</small>
  return <div className="g-allowance" data-low={left <= reserve}>
    <span><span style={{ width: Math.min(100, left) + '%' }} /></span><b>{left}% left</b>
  </div>
}

export function Usage() {
  const { view, client, state } = useGeni()
  const v = view!
  const rows = capacities(v)
  const tokens = v.connection.tokens
  const [refresh, setRefresh] = useState(false)
  const groups = [...new Set(['account:geni', ...rows.map(r => r.group)])]
  return <>
    <Heading action={<ToolButton icon="refresh" title="Refresh usage" disabled={refresh} onClick={() => {
      setRefresh(true)
      void client.refresh(true).finally(() => setRefresh(false))
    }} />}>{refresh ? 'Refreshing usage…' : 'Agent usage'}</Heading>
    <p className="g-sub">Keep room for urgent work. Automatic calls use recently measured plans above your reserve. Manual sessions are unaffected.</p>
    <div className="g-segments" role="group" aria-label="Keep in reserve">
      {GENI_RESERVES.map(percent => <button key={percent} onClick={() => void client.change({ op: 'reserve', percent })}
        disabled={state.busy} aria-pressed={v.reserve === percent}>{percent}%</button>)}
    </div>
    {groups.map(key => {
      const account = rows.filter(row => row.group === key)
      const own = key === 'account:geni'
      const first = account[0]
      const title = own ? assistantName(v) + ' · ' + v.connection.name : first.worker.account || geniWorkerName(first.worker)
      const left = first ? first.left : remaining(v.connection.windows, v.now)
      const limits = accountLimits([...(own ? v.connection.windows : []), ...account.flatMap(row => row.worker.windows)], v.now)
      return <section key={key} className="g-confirm">
        <b>{title}</b>
        <Allowance left={left} reserve={v.reserve} />
        {limits.map((limit, i) => <small key={i}>{limit}</small>)}
        {own && <p>Today · {tokens.requests} {tokens.requests === 1 ? 'request' : 'requests'} · {tokens.input.toLocaleString()} in · {tokens.output.toLocaleString()} out
          {!!tokens.cached && ' · ' + tokens.cached.toLocaleString() + ' cached'}</p>}
        {account.map(({ worker: w, metered, automatic }) => <Row key={w.id} title={geniWorkerName(w)}
          note={[w.usage || !w.windows.length ? usageLabel(w.usage) : '', w.busy ? w.busy + ' busy' : '', !w.online ? 'Offline' : metered ? 'Metered' :
            !w.folder ? 'Choose a folder' : w.mailbox ? 'Company inbox' : w.auto && automatic ? 'Available for checks' : 'Manual'].filter(Boolean).join(' · ')}
          onClick={() => client.push({ page: 'worker', id: w.id })} />)}
      </section>
    })}
    <small>Shared accounts count once. Percentages show remaining allowance within each plan. They don’t predict the cost of a task.</small>
    {!!v.reused && <p className="g-note">{v.reused} repeat {v.reused === 1 ? 'call' : 'calls'} avoided by reusing work.</p>}
  </>
}

export function Profiles() {
  const { view, client, state } = useGeni()
  const [name, setName] = useState('')
  const [agent, setAgent] = useState<ProfileAgent>('claude')
  const [directory, setDirectory] = useState('')
  const [remove, setRemove] = useState('')
  const profiles = view?.profiles ?? []
  const add = async () => {
    const result = await client.change({ op: 'profile-add', name: name.trim(), agent, directory: directory || undefined })
    if (result) { setName(''); setDirectory(''); void client.refresh(true) }
  }
  return <>
    <Heading>Agent profiles</Heading>
    <p className="g-sub">Use work and personal sign-ins side by side. You can still pick your usual agent when you start a task.</p>
    {profiles.map(p => {
      const worker = view?.workers.find(w => w.device === GENI_LOCAL && w.runner === p.id)
      const choice = view?.setup?.choices.find(w => w.id === GENI_LOCAL + '/' + p.id)
      const current = view?.spaces?.find(space => space.current)
      const owner = choice?.assigned || (choice?.selected && current?.name)
      const tag = choice?.login ?? worker?.login?.tag
      const status = choice?.status ? { state: choice.status } : worker?.login
      return <div key={p.id} className="g-box">
        <b>{p.agent === 'claude' ? 'Claude Code' : 'Codex'} · {p.name}</b>
        <p>{[owner ? 'In ' + owner : current && 'Unassigned', choice?.mismatch ? 'Sign-in changed' : loginLabel(status),
          tag?.slice(0, 6)].filter(Boolean).join(' · ')}</p>
        <details className="g-detail"><summary>Configuration folder</summary><p className="g-path">{p.directory}</p></details>
        {remove !== p.id ? <div className="g-actions">
          {worker?.login?.tag && <button onClick={() => client.push({ page: 'worker', id: worker.id })}>Worker access</button>}
          {current && !state.live && (!owner || choice?.mismatch) && <button onClick={() =>
            client.push({ page: 'space', id: current.id })}>Edit agents</button>}
          <button disabled={state.busy} onClick={() => void client.change({ op: 'profile-signin', id: p.id })}>Sign in</button>
          <button className="ghost" disabled={state.busy} onClick={() => setRemove(p.id)}>Remove</button>
        </div> : <>
          <p>Hide this profile and its sessions in Togle? {owner && 'Jobs in ' + owner + ' will lose access. '}The agent’s files will stay on this computer.</p>
          <div className="g-actions"><button onClick={() => setRemove('')}>Keep</button>
            <button disabled={state.busy} onClick={() => void client.change({ op: 'profile-remove', id: p.id })}>Remove profile</button>
          </div></>}
      </div>
    })}
    {profiles.length > 0 && <button className="link" onClick={() => void client.refresh(true)}>Refresh sign-ins</button>}
    <Section title="Add a profile">
      <div className="g-actions">{(['claude','codex'] as const).map(id =>
        <button key={id} aria-pressed={id === agent} className={id === agent ? 'primary' : ''} onClick={() => {
          setAgent(id); setDirectory('')
        }}>{id === 'claude' ? 'Claude Code' : 'Codex'}</button>)}</div>
      {agent === 'codex' && <small>Additional Codex profiles use Chat. Finish active turns before quitting Togle.</small>}
      <label>Profile name<input placeholder="Work" value={name} maxLength={50} onChange={e => setName(e.target.value)} /></label>
      {directory ? <><p className="g-path">{directory}</p>
        <button className="link" onClick={() => setDirectory('')}>Use a new folder instead</button></> :
        <><small>Togle creates a separate configuration folder. Already have one?</small>
          <button className="link" onClick={() => void window.togle.pickRunnerFolder().then(dir => {
            if (dir) setDirectory(dir)
          }, client.error)}>Choose existing {agent === 'claude' ? 'Claude' : 'Codex'} folder</button></>}
      <button className="primary" disabled={!name.trim() || state.busy} onClick={() => void add()}>Add profile</button>
    </Section>
  </>
}

export function Workers() {
  const { view, client } = useGeni()
  return <><Heading>Worker access</Heading>
    <p className="g-sub">Choose where each agent can work and which accounts share a limit. Only agents you select can take automatic checks.</p>
    {!view!.workers.length && <p>No agents are available. Add an agent in Settings or share a project on another desktop.</p>}
    {view!.workers.map(w => <Row key={w.id} title={geniWorkerName(w)} icon={w.device === GENI_LOCAL ? 'monitor' : 'server'}
      note={(!w.online ? 'Offline' : w.accountChanged ? 'Check sign-in' : w.mailbox ? 'Company inbox' : w.auto ? 'Release checks' : w.account || loginLabel(w.login)) + ' · ' +
        (w.folder || (w.device === GENI_LOCAL ? 'Choose folder' : 'No shared project'))}
      onClick={() => client.push({ page: 'worker', id: w.id })} />)}
  </>
}

export function WorkerForm({ worker: w }: { worker: GeniWorker }) {
  const { client, state, settings, view } = useGeni()
  const [login] = useState(w.login?.tag)
  const [pool, setPool] = useState(w.pool || '')
  const others = [...new Map(view!.workers.filter(other => other.id !== w.id && other.login?.tag &&
    !other.accountChanged && other.pool !== 'geni' && (other.pool ?? other.usageId) !== w.usageId)
    .map(other => [other.pool ?? other.usageId, other])).entries()]
  const changed = login !== w.login?.tag
  const [folder, setFolder] = useState(w.folder || '')
  const [project, setProject] = useState(w.project || '')
  const [account, setAccount] = useState(w.account || '')
  const [auto, setAuto] = useState(w.auto)
  const [mailbox, setMailbox] = useState(w.mailbox)
  const local = w.device === GENI_LOCAL
  const disabled = !folder || !local && !w.root
  const save = async () => {
    const result = await client.change({ op: 'worker', worker: { id: w.id, folder, login, pool: pool || undefined, auto: !disabled && auto && !mailbox,
      mailbox: !disabled && mailbox, account: account.trim() || undefined, project: !disabled && project.trim() || undefined } })
    if (result) client.back()
  }
  return <>
    <Heading>{geniWorkerName(w)}</Heading>
    <Section title={local ? 'Working folder' : 'Shared project'}>
      <p className="g-path">{folder || (local ? 'Choose a folder for new tasks.' : 'Allow starts from this desktop in Devices on the host.')}</p>
      {local ? <div className="g-actions">
        <button onClick={() => void window.togle.pickRunnerFolder().then(value => { if (value) setFolder(value) }, client.error)}>
          <Icon name="folderPlus" />Choose folder</button>
        {folder && <button className="ghost" onClick={() => setFolder('')}>Clear</button>}
      </div> : !w.start && <button className="link" onClick={() => settings('devices')}>Open Devices</button>}
    </Section>
    <Section title="Sign-in and usage">
      <p className="g-line"><b>{loginLabel(w.login)}</b>{login && <small>Reference {login.slice(0, 6)}</small>}</p>
      {(changed || w.accountChanged) && <p className="g-note">{changed ? 'The sign-in changed. Reopen this profile.' :
        'The previous account is unavailable. Check the new sign-in before saving.'}</p>}
      <label>Account name<input value={account} onChange={e => setAccount(e.target.value)} maxLength={60} placeholder="Work Claude" /></label>
      {login ? <>
        <label>Shares usage with<select value={pool} onChange={e => setPool(e.target.value)}>
          <option value="">{w.login?.state === 'verified' ? 'Same verified account only' : 'Separate plan'}</option>
          <option value="geni">{assistantName(view)} · {view!.connection.name}</option>
          {pool && pool !== 'geni' && !others.some(([id]) => id === pool) && <option value={pool}>Linked plan</option>}
          {others.map(([id, other]) => <option key={id} value={id}>{geniWorkerName(other)}{other.account && ' · ' + other.account}</option>)}
        </select></label>
        <small>Only link profiles billed to the same plan. Names never combine limits.</small>
      </> : <small>Sign in on this computer or update the agent. Scheduling and automatic checks need an identifiable sign-in.</small>}
    </Section>
    <label>Shared project label<input value={project} onChange={e => setProject(e.target.value)} maxLength={80} disabled={disabled} placeholder="Optional" /></label>
    <small>Match this label across devices only if both folders contain the same project.</small>
    <Toggle title="Allow automatic selection" detail="Include this worker when I delegate a release check." checked={auto && !disabled && !!login}
      disabled={disabled || mailbox || !login} onChange={setAuto} />
    <Toggle title="Company inbox" detail="Reserve this worker for inbox reviews. It must already have access to your work mailbox."
      disabled={disabled || !login} checked={mailbox && !disabled && !!login} onChange={on => { setMailbox(on); if (on) setAuto(false) }} />
    <button className="primary" disabled={state.busy || changed} onClick={() => void save()}>{login && !w.confirmed ? 'Confirm sign-in and save' : 'Save worker'}</button>
  </>
}

export function Delegate({ initial, edit }: { initial: GeniCall; edit?: { id: string; version: number } }) {
  const { view, client, state } = useGeni()
  const v = view!
  const [draft, setDraft] = useState(() => ({ ...initial, when: initial.when || Math.ceil((v.now + 600_000) / 900_000) * 900_000 }))
  const [picking, setPicking] = useState(false)
  const { workers, auto, target, candidates, call, choice, conditional, familiar, sources, worker, scheduled, meeting, missing, problem } = callPreview(v, draft)
  const submit = async () => {
    const saved = await client.change(edit ? { op: 'reschedule', ...edit, call } : { op: 'call', call })
    if (saved && edit) { client.back(); return }
    if (saved) client.replace(!scheduled && saved.id ? { page: 'report', id: saved.id } : { page: 'calls' })
  }
  const changeKind = (kind: GeniJobKind) => {
    setDraft({ ...suggestedCall(kind, v, initial.sources), timing: draft.timing, when: draft.when, event: draft.event })
    setPicking(false)
  }
  return <>
    <Heading>{edit ? 'Edit schedule' : scheduled ? 'Schedule an agent call' : 'Delegate to an agent'}</Heading>
    {meeting && <p className="g-sub">{meeting.title}{meeting.start && ' · ' + geniDate(meeting.start, v.zone)}</p>}
    <div className="g-segments">{(['release', 'inbox', 'custom'] as const).map(kind =>
      <button key={kind} aria-pressed={kind === call.kind} onClick={() => changeKind(kind)}>
        {kind === 'release' ? 'Release' : kind === 'inbox' ? 'Inbox' : 'Custom'}</button>)}</div>
    {call.kind === 'custom' ? <label>Task instructions<textarea value={draft.instructions || ''} maxLength={4000}
      placeholder="Describe the work and the result you need" rows={4} onChange={e => setDraft({ ...draft, instructions: e.target.value })} /></label> :
      <p className="g-sub">{call.kind === 'inbox' ?
        'Ask the designated agent for urgent decisions, deadlines and private drafts. The instructions forbid mail changes, attachments and sending.' :
        'Check test artifacts against the release checklist. Share only selected session titles and statuses. The agent returns up to three gaps.'}</p>}
    {call.kind === 'release' && <div className="g-box">
      <Row icon="link" title={'Sources · ' + draft.sources.length} note={sources.map(s => s.title).join(' · ') || 'Choose the sessions to check'}
        tail={<Icon name={picking ? 'down' : 'chevron'} />} onClick={() => setPicking(!picking)} />
      {(picking || !draft.sources.length) && <SessionPicker view={v} value={draft.sources} onChange={sources => setDraft({ ...draft, sources })} />}
    </div>}
    {!!workers.length && <label>Worker<select value={target} onChange={e => setDraft({ ...draft, target: e.target.value })}>
      {missing && <option value={target} disabled>Choose a worker</option>}
      {!!auto.length && <option value="auto">Automatic · {auto.length} approved</option>}
      {workers.map(w => <option key={w.id} value={w.id}>{geniWorkerName(w)}{w.online ? '' : ' · Offline'}</option>)}
    </select></label>}
    {choice && worker && <div className="g-confirm">
      <div className="g-line"><b>{geniWorkerName(worker)}</b><small>{worker.busy} busy</small></div>
      <small>{worker.folder}</small>
      <Allowance left={choice.left} reserve={v.reserve} />
      {conditional && choice.retryAt ? <small>Limit resets {geniDate(choice.retryAt, v.zone)}. {assistantName(v)} will check again at run time and skip this call if there’s too little left.</small> :
        familiar ? <small>You usually choose this agent for this project. {assistantName(v)} uses that preference when allowance and workload match.</small> :
        target === 'auto' ? <small>{scheduled ? 'At run time' : 'Now'}, {assistantName(v)} picks the most remaining allowance above {v.reserve}%, then the lighter workload.</small> :
        choice.metered ? <small>Separately billed usage. This call may incur charges.</small> :
          !choice.automatic && !choice.limited && <small>Current subscription limits are unavailable. One-time calls can use paid tokens.</small>}
    </div>}
    <div className="g-line"><b>When</b><button className="link" onClick={() => client.push({ page: 'workers' })}>Worker settings</button></div>
    <div className="g-segments">{(['now', 'once', 'weekdays'] as const).filter(t => !edit || t !== 'now').map(timing =>
      <button key={timing} aria-pressed={timing === draft.timing} onClick={() => setDraft({ ...draft, timing })}>
        {timing === 'now' ? 'Now' : timing === 'once' ? 'Once' : 'Weekdays'}</button>)}</div>
    {scheduled && <>
      <DateTime at={draft.when} onChange={when => setDraft({ ...draft, when })} />
      {draft.timing === 'weekdays' && Number.isFinite(draft.when) && draft.when > v.now &&
        <small>First call · {geniDate(weekdayAt(draft.when, v.now, true), v.zone)}</small>}
      <p className="g-sub">{v.host} needs to be awake with Togle running. Missed calls are skipped.{call.event && ' Editing the meeting won’t move this call.'}</p>
    </>}
    <details className="g-detail"><summary>Review what the agent receives</summary>
      {candidates && <p>Approved workers · {workers.filter(w => candidates.includes(w.id)).map(w => geniWorkerName(w) + ' (' + w.folder + ')').join(', ')}</p>}
      <pre>{callInstructions(call, call.sources.map(id => sources.find(s => s.id === id)).filter(s => !!s))}</pre>
    </details>
    {problem && <p className="g-sub">{problem}</p>}
    {workers.length ? <button className="primary" disabled={!!problem || state.busy} onClick={() => void submit()}>
      {state.busy ? 'Confirming…' : edit ? 'Save changes' : scheduled ? 'Schedule call' : call.kind === 'custom' ? 'Start task' : 'Run check'}</button> :
      <button className="primary" onClick={() => client.push({ page: 'workers' })}>Set up a worker</button>}
  </>
}

export function AgentCalls() {
  const { view, client, state } = useGeni()
  const v = view!
  const [confirm, setConfirm] = useState('')
  return <>
    <Heading>Agent calls</Heading>
    <div className="g-actions">
      <button className="primary" onClick={() => void client.run('/schedule-agent')}><Icon name="calendar" />Schedule call</button>
      <button onClick={() => void client.run('/inbox')}>Company inbox</button>
    </div>
    <Routine calls />
    <Section title="Schedules">
      {!v.schedules.length && <p className="g-sub">Run a check before a meeting, or ask a work agent for a weekday briefing.</p>}
      {v.schedules.map(job => {
        const worker = v.workers.find(w => w.id === job.call.target)
        const last = job.last && v.runs.find(r => r.id === job.last?.run)
        const change = (action: 'remove' | 'pause' | 'resume') =>
          void client.change({ op: 'schedule', id: job.id, version: job.version, action })
        return <div key={job.id} className="g-confirm">
          <div className="g-line"><b>{geniJobTitle(job.call)}</b><small>{job.paused ? 'Paused' : job.finished ? 'Ended' : job.call.timing === 'once' ? 'Once' : 'Weekdays'}</small></div>
          <p>{worker ? geniWorkerName(worker) : job.call.target === 'auto' ? 'Automatic' : 'Worker unavailable'}</p>
          {!job.finished && <small>Next · {geniDate(job.due, v.zone)}</small>}
          {job.last && <small>Last · {geniDate(job.last.at, v.zone)} · {job.last.status} · {job.last.detail}</small>}
          <div className="g-actions">
            {!job.finished && <button disabled={state.busy} onClick={() => client.reschedule(job)}>Edit</button>}
            {last && <button className="link" onClick={() => client.push({ page: 'report', id: last.id })}>Latest call</button>}
            {!job.finished && <button disabled={state.busy} onClick={() => change(job.paused ? 'resume' : 'pause')}>{job.paused ? 'Resume' : 'Pause'}</button>}
            {confirm === job.id ? <><button onClick={() => setConfirm('')}>Keep</button>
              <button className="g-danger" disabled={state.busy} onClick={() => change('remove')}>Confirm removal</button></> :
              <button onClick={() => setConfirm(job.id)}>Remove</button>}
          </div>
        </div>
      })}
    </Section>
    <Section title="Recent calls">
      {!v.runs.length && <p className="g-sub">No agent calls yet.</p>}
      {v.runs.map(run => <Row key={run.id} icon="file" title={run.title} note={run.agent + ' · ' + run.host + ' · ' + run.status}
        onClick={() => client.push({ page: 'report', id: run.id })} />)}
    </Section>
  </>
}


function Finding({ item }: { item: GeniFinding }) {
  const { client, view } = useGeni()
  const session = view!.sessions.find(s => s.id === (item.source || item.related))
  const [draft, setDraft] = useState(item.draft ?? '')
  const [show, setShow] = useState(false)
  return <section className="g-confirm">
    <div className="g-line"><b>{item.title}</b>{item.urgent && <span className="g-chip" data-tone="wait">Urgent</span>}</div>
    {(item.sender || item.due) && <small>{[item.sender, item.due].filter(Boolean).join(' · ')}</small>}
    <p>{item.next}</p>
    {session && <div><small>{item.source ? 'Source' : 'Possibly related'} · {session.status}</small>
      <Links ids={[session.id]} /></div>}
    {show && <label>Private draft<textarea value={draft} onChange={e => setDraft(e.target.value)} rows={5} /></label>}
    <div className="g-actions">
      {!!item.draft && (show ? <Copy value={draft} label="Copy draft" /> :
        <button onClick={() => setShow(true)}><Icon name="pencil" />Edit draft</button>)}
      <button onClick={() => client.review({ kind: 'todo', change: { action: 'add',
        text: [item.title, item.next, item.due].filter(Boolean).join(' · ') } })}><Icon name="todo" />Add to-do</button>
    </div>
  </section>
}

export function Report({ run }: { run: GeniRun }) {
  const { view, client, openTask, state } = useGeni()
  const session = view!.sessions.find(s => s.id === run.session)
  return <>
    <Heading>{run.title}</Heading>
    <small>{geniDate(run.at, view!.zone)} · {run.agent} on {run.host} · {run.status}</small>
    {run.stale && <p className="g-note">The sources have changed since this check. Review the latest session before acting.</p>}
    {session && <button onClick={() => openTask(session.id)}>Open session <Icon name="chevron" /></button>}
    {!!run.sources.length && <Section title="Sources"><Links ids={run.sources} /></Section>}
    {run.findings?.length ? run.findings.map((item, i) => <Finding item={item} key={i} />) :
      run.result ? <p className="g-body">{run.result}</p> : <p className="g-sub">{run.status === 'working' ?
        'This page will update when the agent finishes.' : run.status === 'waiting' ? 'The agent needs an answer.' :
          run.status === 'sending' ? 'Sending the task…' : 'No report available.'}</p>}
    {!run.seen && (run.status === 'done' || !!run.result) &&
      <button disabled={state.busy} onClick={() => void client.change({ op: 'seen', id: run.id })}><Icon name="check" />Mark reviewed</button>}
  </>
}
