import type { GeniChecks, GeniCommand, GeniResult, GeniSnapshot } from '@shared/geni'
import type { TodoRef } from '@shared/todo'
import { reviewedCall } from '@shared/geni-logic'
import { assignable, nextCheck, todoFocus, todoWorkers } from '@shared/geni-todos'
import { geniError } from '@shared/geni'
import { recordActivity, type GeniStore, type TodoPlan } from './store'
import type { GeniJobs } from './jobs'
import { asData, type Check } from './workspace'
import { requireThat } from './validation'

type Command = Extract<GeniCommand, { op: 'todo-checks' }>
type Host = {
  store: GeniStore
  jobs: GeniJobs
  link(ref: TodoRef, task: string): Promise<unknown>
  check(phone?: string): Check
  meeting(): boolean
}
const changed = 'To-do checks changed on another device. Open them again.'
const matches = (items: GeniSnapshot['todos'], ref: TodoRef) =>
  items.some(t => t.line === ref.line && t.text === ref.text && assignable(t))

/** An hourly local pass costs no model tokens. Future to-dos never inherit a batch approval. */
export class TodoChecks {
  private nextEmpty = 0
  private busy = false
  constructor(private readonly host: Host) {}

  reset() { this.nextEmpty = 0 }

  present(account: string, todos?: GeniSnapshot['todos']): GeniChecks {
    const current = this.host.store.data.checks?.[account]
    if (!current) return { frequency: 'hourly', version: 0, queued: [], next: this.nextEmpty || undefined }
    const { frequency, version, next, at, note, worker, items } = current
    if (todos && items.some(item => !matches(todos, item)))
      return { frequency, version, next, at, worker, queued: [], note: 'An item changed. Review the queue again.' }
    return { frequency, version, next, at, note, worker, queued: items.map(i => i.line) }
  }

  due(account: string, now: number) {
    const checks = this.present(account)
    return !this.busy && checks.frequency !== 'off' && (checks.next ?? 0) <= now
  }

  async configure(command: Command, account: string, view: GeniSnapshot, phone: string | undefined, check: Check): Promise<GeniResult> {
    const { batch, frequency, version } = command
    if (batch) {
      requireThat(!this.busy && !this.host.meeting(), 'Wait for the current check or meeting to finish.')
      const target = todoWorkers(view).find(row => row.worker.id === batch.worker && row.worker.scope === batch.scope)
      requireThat(target && view.connection.tools, 'Choose an available agent and folder.')
      requireThat(batch.items.length === 1 || target.automatic, 'Queued work needs a confirmed sign-in and a recent subscription allowance above reserve.')
      requireThat(batch.items.every(t => matches(view.todos, t)), 'The selected items changed. Review To-do again.')
    }
    const next = nextCheck(frequency, view.now)
    await this.host.store.update(data => {
      check()
      const checks = data.checks ??= {}
      requireThat((checks[account]?.version ?? 0) === version, changed)
      checks[account] = { frequency, version: version + 1, next, items: batch?.items ?? [],
        worker: batch?.worker, scope: batch?.scope, owner: phone }
      recordActivity(data, view.now, 'To-do checks', frequency + (batch ? ' · ' + batch.items.length + ' selected' : ' · local only'))
    })
    if (!batch) return { message: frequency === 'off' ? 'To-do checks stopped.' : 'To-do checks updated.' }
    return await this.run(account, view, check, version + 1) ?? { message: 'Review To-do checks.' }
  }

  async run(account: string, view: GeniSnapshot, check: Check, immediate?: number): Promise<GeniResult | undefined> {
    if (this.busy || this.host.meeting()) return
    this.busy = true
    try {
      const { store } = this.host
      check()
      const current = store.data.checks?.[account]
      if (immediate) requireThat(current?.version === immediate, changed)
      else if (current?.frequency === 'off' || (current?.next ?? this.nextEmpty) > view.now) return
      if (!view.todos.length && !current) {
        this.nextEmpty = nextCheck('hourly', view.now)!
        return
      }
      const { count, summary } = todoFocus(view)
      const item = current?.items[0]
      const target = current?.worker
      const prior = current?.lastRun ? store.data.runs.find(r => r.id === current.lastRun) : undefined
      const agent = target && todoWorkers(view).find(row => row.worker.id === target && row.worker.scope === current?.scope)
      const changedScope = target && view.workers.some(w => w.id === target && w.online &&
        (w.accountChanged || w.scope !== current?.scope))
      const failed = current?.lastRun && (!prior || prior.stale || prior.status === 'failed' || prior.status === 'stopped' ||
        prior.status === 'unknown' || (prior.status === 'done' && !prior.hasReply))
      const invalid = item && (changedScope || failed || current!.items.some(ref => !matches(view.todos, ref)))
      const finished = (sessions: GeniSnapshot['sessions']) => !current?.lastRun || prior?.status === 'done' &&
        sessions.some(s => s.id === prior.session && s.online && !s.accountChanged &&
          s.state === 'idle' && !s.requests.length && s.version === prior.workerVersion)
      const pending = !finished(view.sessions)
      const ready = item && !invalid && !pending && agent && (immediate || agent.automatic) && view.connection.tools
      const note = invalid ? changedScope ? 'The agent or project changed. Review the queue again.' :
        failed ? 'Queue stopped. Review the previous result.' : 'The to-do changed. Review the list again.' :
        pending && item ? 'Waiting for the previous result.' :
        item && !ready ? 'Waiting for an available agent and allowance.' : summary + (count ? ' · ' + count + ' open' : '')
      const stamp = await store.update(data => {
        check()
        const plans = data.checks ??= {}
        const plan: TodoPlan = plans[account] ??= { version: 0, frequency: 'hourly', items: [] }
        requireThat(plan.version === (current?.version ?? 0), changed)
        plan.at = view.now
        plan.next = nextCheck(plan.frequency, view.now)
        if (invalid) { plan.items = []; ++plan.version }
        // Claim before contacting a worker. Never resend a delivery after an interruption.
        if (ready) {
          plan.items = []
          plan.note = 'Confirm delivery in Activity before retrying.'
          ++plan.version
        } else {
          if (plan.note !== note) recordActivity(data, view.now, 'Checked To-do', note)
          plan.note = note
        }
        return plan.version
      })
      if (!ready || !item || !target) return { message: note }
      const owner = current?.owner
      const access = this.host.check(owner)
      const guard = () => {
        check()
        access()
        requireThat(!this.host.meeting() && store.data.checks?.[account]?.version === stamp, changed)
      }
      try {
        const call = reviewedCall(view, { kind: 'custom', instructions: item.text, target, timing: 'now', sources: [] })
        const result = await this.host.jobs.submit(call, guard, owner, undefined, latest => {
          const row = todoWorkers(latest).find(r => r.worker.id === target)
          requireThat(row && row.worker.scope === current?.scope &&
            (immediate || row.automatic) && finished(latest.sessions) && matches(latest.todos ?? [], item),
            'The to-do, worker or allowance changed during this check.')
        })
        guard()
        requireThat(result.session, 'Check delivery in Activity.')
        await this.host.link(item, result.session)
        await store.update(data => {
          const plan = data.checks?.[account]
          if (!plan || plan.version !== stamp) return
          plan.lastRun = result.id
          plan.items = current!.items.slice(1)
          plan.note = result.message
          recordActivity(data, view.now, 'Linked agent to To-do', result.message, { session: result.session })
        })
        return result
      } catch (error) {
        await store.update(data => {
          const plan = data.checks?.[account]
          if (!plan || plan.version !== stamp) return
          plan.items = []
          plan.note = 'Check Activity before retrying. ' + asData(geniError(error), 150)
          recordActivity(data, view.now, 'To-do needs review', plan.note)
        })
        throw error
      }
    } finally { this.busy = false }
  }
}
