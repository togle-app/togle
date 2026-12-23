import { readSecret, writeSecret } from '../storage'
import type {
  GeniActivity, CalendarSource, GeniConnection, GeniEvent, GeniInsight, GeniJob, GeniMessage, GeniResult, GeniRun, GeniSkill, WorkerPolicy
} from '@shared/geni'
import { digest, newId } from './workspace'

/** Private fields stay on the owner. Provider event references, phone grants,
 * dispatch receipts and source fingerprints have no place in a model prompt. */
export type CalendarLink = { calendar: CalendarSource; remote: string; revision: string; occurrence?: string; url?: string }
export type RunRecord = GeniRun & { rpc?: import('@shared/agent-request').ServiceCheck; completeTitle?: boolean; account?: string; scope?: string; key: string; input: string; workerVersion?: string; hasReply?: boolean; ended?: number; owner?: string }
export type Schedule = GeniJob & { owner?: string }
export type TodoPlan = Omit<import('@shared/geni').GeniChecks, 'queued'> & {
  items: import('@shared/todo').TodoRef[]
  scope?: string
  owner?: string
  lastRun?: string
}
export type Receipt = { owner: string; id: string; hash: string; at: number; result?: GeniResult; error?: string }
export interface GeniData {
  detachedOwners?: Record<string, string>
  agentCalendars?: import('./agent-calendar').AgentCalendar[]
  meetings?: Record<string, import('./meeting-sources').MeetingData>
  work?: Record<string, import('./work').StoredWork>
  limitPreferences?: Record<string,import('./limits-chat').LimitPreference[]>
  format: 1
  enabled: boolean
  proactive: boolean
  /** Avoid paying for the same recommendation again after a restart. */
  observation?: { key: string; at: number; connection: string; insight?: GeniInsight }
  pausedAt?: number
  catchUp?: { from: number; to: number }
  reserve: number
  phones: string[]
  todoKeys?: string[]
  checks?: Record<string, TodoPlan>
  teams?: Record<string, import('@shared/geni-team').TeamAgent[]>
  policies: WorkerPolicy[]
  dismissed: string[]
  readNotices?: string[]
  activity: GeniActivity[]
  jobs: Schedule[]
  runs: RunRecord[]
  /** Keep a fingerprint after the report expires so an old inbox session never becomes ordinary context. */
  inboxSessions?: string[]
  reused: number
  skills: GeniSkill[]
  events: GeniEvent[]
  links: Record<string, CalendarLink>
  chats: Record<string, GeniMessage[]>
  receipts: Receipt[]
  usageByAccount?: Record<string, GeniConnection['tokens'] & { day: string }>
  proactiveAccount?: string
  assistantNames?: Record<string, string>
  chatModels?: Record<string, string>
  goals?: Record<string, { id: string; title: string; members: { id: string; identity: string }[] }>
  learning?: Record<string, import('./learning').Learning>
  callAccounts?: Record<string, string>
}

export function initialData(): GeniData {
  return { format: 1, enabled: true, proactive: false, reserve: 10, phones: [], policies: [],
    dismissed: [], activity: [], jobs: [], runs: [], reused: 0, skills: [], events: [],
    links: {}, chats: {}, receipts: [] }
}

export interface Persistence {
  read(): Promise<GeniData | null>
  write(data: GeniData): Promise<void>
}

export function privateGeniStorage(key: string): Persistence {
  if (!/^[a-f0-9]{24,32}$/.test(key)) throw new Error('Invalid workspace.')
  const file = 'geni-' + key + '.bin'
  return { read: () => readSecret<GeniData>(file, true), write: data => writeSecret(file, data) }
}

const FILE = 'geni.bin'
const encrypted: Persistence = {
  read: () => readSecret<GeniData>(FILE, true),
  write: data => writeSecret(FILE, data)
}

export const recordActivity = (state: GeniData, at: number, label: string, detail: string,
  link: Pick<GeniActivity, 'session' | 'run' | 'event'> = {}) => {
  state.activity.unshift({ id: newId(), at, label, detail, ...link })
}
export function remember(state: GeniData, thread: string, ...messages: GeniMessage[]): void {
  const rows = state.chats[thread] ?? []
  state.chats[thread] = rows.concat(messages).slice(-60)
}

function bound(s: GeniData) {
  s.activity = s.activity.slice(0, 150)
  s.dismissed = [...new Set(s.dismissed)].slice(-300)
  s.receipts = s.receipts.slice(-800)
  // Periodic calendar polls have their own status on the source. They
  // must not evict Inbox reports or saved worker results from history.
  const removed: string[] = []
  let ordinary = 0
  s.runs = s.runs.filter(run => {
    const active = ['sending', 'working', 'waiting'].includes(run.status)
    const keep = run.rpc?.method === 'calendar.list' ? active || run.status === 'unknown' && !run.seen :
      ordinary++ < 100 || active
    if (!keep && run.kind === 'inbox' && run.session) removed.push(digest(run.session))
    return keep
  })
  if (removed.length) s.inboxSessions = [...new Set([...(s.inboxSessions ?? []), ...removed])]
  s.jobs = s.jobs.filter((j, i) => i < 100 || !j.finished)
  const threads = Object.keys(s.chats).sort((a, b) => (s.chats[b].at(-1)?.at ?? 0) - (s.chats[a].at(-1)?.at ?? 0))
  // Keep each private brief. Bound older history across meetings cumulatively.
  let left = 1_000_000
  for (const id of threads) {
    const rows = s.chats[id]
    const keep: GeniMessage[] = []
    for (let i = rows.length - 1; i >= 0 && (left > 0 || keep.length < 2); i--) {
      keep.unshift(rows[i])
      left -= JSON.stringify(rows[i]).length
    }
    s.chats[id] = keep
  }
}

/** Serialize only short local commits. Never hold this lock while a worker,
 * calendar or model is responding. No in-memory success ahead of the disk. */
export class GeniStore {
  private state = initialData()
  private tail: Promise<void> = Promise.resolve()
  private open = false
  constructor(private readonly changed: () => void, private readonly storage: Persistence = encrypted) {}

  async load(): Promise<void> {
    const data = await this.storage.read()
    if (data) {
      if (data.format !== 1 || !Array.isArray(data.receipts) || !Array.isArray(data.jobs) || !Array.isArray(data.runs))
        throw new Error('Geni data needs a compatible version of Togle.')
      this.state = data
    }
    this.open = true
  }

  get data(): Readonly<GeniData> { return this.state }

  update<T>(change: (state: GeniData) => T): Promise<T> {
    const write = this.tail.then(async () => {
      if (!this.open) throw new Error('Geni’s encrypted storage is unavailable.')
      const next = structuredClone(this.state)
      const result = change(next)
      bound(next)
      await this.storage.write(next)
      this.state = next
      this.changed()
      return result
    })
    this.tail = write.then(() => {}, () => {})
    return write
  }

  async flush(): Promise<void> { await this.tail }
}
