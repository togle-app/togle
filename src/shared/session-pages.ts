import type { DeviceTasks, RemoteTask } from './reach'
import { isTaskList, taskReportTime } from './task-summaries'

export interface SessionCatalog { id: string; more: boolean }
export interface SessionPosition { key: string; updatedAt: number }
export interface SessionPageQuery { kind: 'session-page'; catalog: string; after?: SessionPosition }
export interface SessionPage { kind: 'session-page'; catalog: string; tasks: RemoteTask[]; next?: SessionPosition }

export const SESSION_PAGE_SIZE = 30
const record = (value: unknown): value is Record<string, unknown> => !!value && typeof value === 'object'
const catalogId = (value: unknown): value is string => typeof value === 'string' && /^[A-Za-z0-9_-]{43}$/.test(value)

function position(value: unknown): value is SessionPosition {
  return record(value) && typeof value.key === 'string' && !!value.key.length && value.key.length <= 600 && taskReportTime(value.updatedAt)
}

export function sessionOrder(a: SessionPosition, b: SessionPosition): number {
  return b.updatedAt - a.updatedAt || (a.key < b.key ? -1 : a.key > b.key ? 1 : 0)
}

export function isSessionCatalog(value: unknown): value is SessionCatalog {
  return record(value) && catalogId(value.id) && typeof value.more === 'boolean'
}

export function isSessionPageQuery(value: unknown): value is SessionPageQuery {
  return record(value) && value.kind === 'session-page' && catalogId(value.catalog) &&
    (value.after === undefined || position(value.after))
}

export function isSessionPage(value: unknown, query: SessionPageQuery): value is SessionPage {
  if (!record(value) || value.kind !== 'session-page' || value.catalog !== query.catalog ||
      !isTaskList(value.tasks) || value.tasks.length > SESSION_PAGE_SIZE) return false
  const tasks = value.tasks
  if (tasks.some((task, index) => {
    const previous = index ? tasks[index - 1] : query.after
    return !position(task) || (previous && sessionOrder(previous, task) >= 0)
  })) return false
  const last = tasks.at(-1)
  return value.next === undefined || (!!last && position(value.next) && sessionOrder(last, value.next) === 0)
}

/** Retain pages separately from the live snapshot so task deltas still apply to its original rows. */
export class SessionPages {
  private readonly saved = new Map<string, { id: string; tasks: RemoteTask[]; next?: SessionPosition }>()

  private current(host: DeviceTasks | undefined) {
    const page = host && this.saved.get(host.device)
    if (page?.id === host?.sessionCatalog?.id) return page
    if (host) this.saved.delete(host.device)
  }

  query(host: DeviceTasks | undefined): SessionPageQuery | undefined {
    if (!host?.sessionCatalog?.more) return
    const loaded = this.current(host)
    if (loaded && !loaded.next) return
    return { kind: 'session-page', catalog: host.sessionCatalog.id, ...(loaded?.next ? { after: loaded.next } : {}) }
  }

  append(host: DeviceTasks, page: SessionPage): void {
    if (host.sessionCatalog?.id !== page.catalog) return
    const tasks = new Map((this.current(host)?.tasks ?? []).map(task => [task.key, task]))
    for (const task of page.tasks) tasks.set(task.key, task)
    this.saved.set(host.device, { id: page.catalog, tasks: [...tasks.values()].sort(sessionOrder), next: page.next })
  }

  view(host: DeviceTasks): DeviceTasks {
    const page = this.current(host)
    if (!page || !host.sessionCatalog) return host
    const live = new Set(host.tasks.map(task => task.key))
    return { ...host, tasks: [...host.tasks, ...page.tasks.filter(task => !live.has(task.key))],
      sessionCatalog: { ...host.sessionCatalog, more: host.sessionCatalog.more && !!page.next } }
  }

  clear(): void { this.saved.clear() }
}
