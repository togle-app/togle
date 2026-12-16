import { useEffect, useState } from 'react'
import { GENI_LOCAL, geniDate, geniError, geniWorkerName, type CheckFrequency, type GeniWorker } from '@shared/geni'
import { runsInTerminal } from '@shared/runner'
import type { TodoRef } from '@shared/todo'
import { checkPreview, frequencyLabel, taskSelection, todoWorkers } from '@shared/geni-todos'
import { Heading, Row } from './Common'
import { useGeni } from './desktop'

export function Models() {
  const { client, state, view } = useGeni()
  const connection = view!.connection
  const previous = connection.chatModel ?? null
  const [models, set] = useState<Awaited<ReturnType<typeof client.models>>>()
  const [filter, search] = useState('')
  const [error, fail] = useState('')
  useEffect(() => {
    let current = true
    void client.models().then(rows => { if (current) set(rows) }, e => { if (current) fail(geniError(e)) })
    return () => { current = false }
  }, [client, view!.epoch])
  const select = async (model: string | null) => {
    if (model === previous || await client.change({ op: 'model', model, previous })) client.back()
  }
  const rows = models?.filter(m => (m.label + ' ' + m.id).toLowerCase().includes(filter.toLowerCase()))
  return <><Heading>Chat model</Heading>
    <p className="g-sub">Chat and planning on {view!.host} · {connection.name}. Other agents keep their models.</p>
    <Row title="Automatic" icon={previous ? 'sparkle' : 'check'} note="Follow the connection default" disabled={state.busy} onClick={() => void select(null)} />
    {models && models.length > 7 && <input type="search" placeholder="Find a model" value={filter} onChange={e => search(e.target.value)} />}
    {rows?.map(m => <Row key={m.id} icon={previous === m.id ? 'check' : 'sparkle'} title={m.label}
      note={[m.id !== m.label && m.id, m.tools ? 'Chat and actions' : 'Chat only'].filter(Boolean).join(' · ')}
      disabled={state.busy} onClick={() => void select(m.id)} />)}
    {!rows?.length && <p className="g-sub">{error || (rows ? 'No matching models.' : 'Loading available models…')}</p>}
  </>
}

export function Checks({ initial }: { initial?: CheckFrequency }) {
  const { client, view, state } = useGeni()
  const v = view!
  const [base] = useState(v.checks!)
  const [frequency, choose] = useState(initial ?? base.frequency)
  const [items, pick] = useState<TodoRef[]>([])
  const [choice, select] = useState<GeniWorker | undefined>(() => todoWorkers(v)[0]?.worker)
  const { workers, worker, row, count, ready, queue, command, problem, action } = checkPreview(v, frequency, base.version, items, choice)
  const local = v.workers.filter(w => w.device === GENI_LOCAL && w.online && !w.folder && !w.mailbox &&
    !w.accountChanged && w.login?.state !== 'signed-out' && !runsInTerminal(w.runner))
  const chooseFolder = async (agent: GeniWorker) => {
    const folder = await window.togle.pickRunnerFolder().catch(client.error)
    if (!folder || client.page.page !== 'checks') return
    const saved = await client.change({ op: 'worker', worker: { id: agent.id, folder, login: agent.login?.tag,
      account: agent.account, pool: agent.pool, auto: false, mailbox: false } }, v.epoch)
    if (saved) select(client.get().view?.workers.find(w => w.id === agent.id))
  }
  const save = async () => { if (await client.change(command, v.epoch)) client.back() }
  return <><Heading>To-do checks</Heading>
    <p className="g-sub">{v.host} · {count} open{base.next ? ' · Next ' + geniDate(base.next, v.zone) : ''}</p>
    <div className="g-segments">{(['hourly','daily','off'] as const).map(value =>
      <button key={value} aria-pressed={frequency === value} onClick={() => choose(value)}>{frequencyLabel[value]}</button>)}</div>
    <p>Checks run locally while Togle is open. Only the items you select go to an agent.</p>
    {base.note && <small>Last check · {base.note}</small>}
    {!!queue && <div className="g-note">{queue} queued. Saving replaces this queue.
      {base.queued.map(line => <div key={line}>{v.todos.find(t => t.line === line)?.text || 'Changed to-do'}</div>)}</div>}
    {!!ready.length && <>
      <b>Give work to an agent</b>
      {ready.map(t => <label className="g-todo-pick" key={t.line}><input type="checkbox"
        checked={items.some(i => i.line === t.line)} disabled={items.length >= 12 && !items.some(i => i.line === t.line)}
        onChange={() => pick(taskSelection(items, t))} />{t.text}</label>)}
    </>}
    {!!items.length && <>
      <label>Run on<select value={worker?.id || ''} onChange={e => select(workers.find(c => c.worker.id === e.target.value)!.worker)}>
        {!worker && <option disabled value="">Choose agent</option>}
        {workers.map(c => <option key={c.worker.id} value={c.worker.id}>{geniWorkerName(c.worker)}</option>)}
      </select></label>
      {worker && <small className="g-path">{worker.folder} · {row?.metered ? 'Metered usage' : row?.left === undefined ? 'Unknown allowance' : row.left + '% left'}</small>}
      {!workers.length && (local.length ? <>
        <small>Choose a project folder once. Togle will remember it for this agent.</small>
        {local.map(agent => <button key={agent.id} disabled={state.busy} onClick={() => void chooseFolder(agent)}>
          Choose folder for {agent.name}</button>)}
      </> : <button onClick={() => client.push({ page: 'workers' })}>Check agent availability</button>)}
      <p>{items.length === 1 ? 'Start now.' : 'Start the first now. Each check starts at most one more after the previous result.'} Review results before marking items done.</p>
    </>}
    {problem && <p className="g-note">{problem}</p>}
    <div className="g-actions g-sticky">
      <button className="link" onClick={() => client.show('todo')}>Open To-do</button>
      <button className="primary" disabled={state.busy || !!problem} onClick={() => void save()}>{action}</button>
    </div>
  </>
}
