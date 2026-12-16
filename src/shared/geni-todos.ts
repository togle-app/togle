import { capacities, inboxIntent } from './geni-logic'
import type { CheckFrequency, GeniSnapshot, GeniCommand } from './geni'
import type { TodoItem, TodoRef } from './todo'

export const frequencyLabel = { hourly: 'Hourly', daily: 'Daily', off: 'Off' } as const

export function nextCheck(frequency: CheckFrequency, at: number) {
  if (frequency === 'off') return
  if (frequency === 'hourly') return at + 3_600_000
  const tomorrow = new Date(at)
  tomorrow.setDate(tomorrow.getDate() + 1)
  return tomorrow.getTime()
}

export function assignable(item: TodoItem) {
  return !item.done && !item.task && !!item.text.trim() && item.text.length <= 1000 &&
    !item.text.trim().startsWith('/') && !inboxIntent(item.text)
}

export function todoWorkers(view: Pick<GeniSnapshot, 'workers' | 'reserve' | 'now' | 'connection'>) {
  return capacities(view).filter(({ worker: w, limited }) => w.online && w.start && w.folder && w.scope &&
    !w.mailbox && !w.teamOnly && !w.accountChanged && !limited && !w.busy)
    .map(row => ({ ...row, automatic: row.automatic && !!row.worker.login?.tag && !!row.worker.confirmed }))
    .sort((a, b) => Number(b.automatic) - Number(a.automatic))
}

/** Keep the next action in sync with the original list. No shadow list or guessed completions. */
export function todoFocus(view: GeniSnapshot) {
  const open = view.todos.filter(item => !item.done)
  const order = new Map(view.checks?.queued.map((line, index) => [line, index]))
  const sessions = new Map(view.sessions.filter(s => !s.accountChanged).map(s => [s.id, s]))
  const rows = open.map(item => {
    const session = item.task ? sessions.get(item.task) : undefined
    const rank = !item.task ? 2 : !session?.online ? 4 :
      session.requests.length || session.state === 'waiting' || session.state === 'failed' || session.state === 'stopped' ? 0 :
        session.state === 'working' || session.state === 'watching' ? 3 : 1
    return { item, session, rank, position: order.get(item.line) ?? order.size }
  })
  const next = rows.sort((a, b) => a.rank - b.rank || a.position - b.position)[0]
  const summary = !next ? 'No open to-dos' : next.rank === 0 ? 'Needs your decision' :
    next.rank === 1 ? 'Check the result' : next.rank === 3 ? 'In progress' :
      next.rank === 4 ? 'Linked session unavailable' : order.has(next.item.line) ? 'Work queued' : 'Next from To-do'
  return { next, summary, count: rows.length, ready: open.filter(assignable) }
}

export function taskSelection(items: TodoRef[], row: TodoItem) {
  return items.some(t => t.line === row.line) ? items.filter(t => t.line !== row.line) :
    [...items, { line: row.line, text: row.text }]
}

export function checkPreview(view: GeniSnapshot, frequency: CheckFrequency, version: number,
  items: TodoRef[], choice?: { id: string; scope?: string }) {
  const workers = todoWorkers(view)
  const row = workers.find(r => r.worker.id === choice?.id && r.worker.scope === choice.scope)
  const worker = row?.worker
  const { count, ready } = todoFocus(view)
  const queue = view.checks?.queued.length || 0
  const problem = view.checks?.version !== version ? 'Checks changed. Open this card again.' :
    !items.length ? undefined :
    items.some(ref => !ready.some(t => t.line === ref.line && t.text === ref.text)) ? 'A to-do changed. Open this card again.' :
    !view.connection.tools ? 'Choose a chat model that supports actions.' :
    !worker ? 'Choose an available agent with a working folder.' :
    items.length > 1 && frequency === 'off' ? 'Choose a check interval for queued work.' :
    items.length > 1 && !row?.automatic ? 'Queued work needs a confirmed account with a recent allowance above reserve.' : undefined
  const command: GeniCommand = { op: 'todo-checks', frequency, version, ...(worker?.scope && items.length ?
    { batch: { worker: worker.id, scope: worker.scope, items } } : {}) }
  const action = items.length ? items.length === 1 ? 'Start task' : 'Start first and queue ' + (items.length - 1) :
    frequency === 'off' ? 'Turn off checks' : queue ? 'Clear queue and save' : 'Save checks'
  return { workers, worker, row, count, ready, queue, command, problem, action }
}
