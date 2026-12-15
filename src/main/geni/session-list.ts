import { geniShort, type GeniSession } from '@shared/geni'
import { matchesSession } from '@shared/geni-logic'
import type { GeniFields } from '@shared/geni-operations'
import { requireThat } from './validation'
import type { SessionCatalog } from './workspace'

export type MoreSessions = {
  available(): SessionCatalog[]
  older(catalog: SessionCatalog): Promise<GeniSession[]>
}
type Scope = { allowed: GeniSession[]; catalog?: MoreSessions }
type ResultPage = { rows: GeniSession[]; offset: number }
type Older = { catalog: SessionCatalog; query: GeniFields }

export function sessionIndex(ctx: Scope, s: GeniSession) {
  return { id: 'S' + (ctx.allowed.indexOf(s) + 1), title: geniShort(s.title, 100),
    host: geniShort(s.host, 80), agent: geniShort(s.agent, 60), project: geniShort(s.project, 80),
    status: geniShort(s.status, 60), ...(s.requests.length ? { requests: s.requests.length } : {}),
    ...(s.yolo ? { yolo: s.yolo.enabled } : {}) }
}

const normalize = (s: unknown) => String(s ?? '').normalize('NFKC').toLowerCase().trim()
const onHost = (host: string, device: string, value: unknown) =>
  !value || normalize(value) === normalize(host) || device === value

function match(s: GeniSession, fields: GeniFields) {
  if (!onHost(s.host, s.device, fields.host)) return false
  const status = normalize(fields.status)
  if (status && status !== s.state && status !== normalize(s.status)) return false
  return matchesSession(s, String(fields.query ?? ''))
}

/** Local continuations are immutable for this turn. Reach continuations are
 * bound to the named computer and the exact catalog it advertised. Append
 * newly shared sessions so S1, S2 etc. never move during an answer. */
export function sessionList(scope: Scope) {
  const pages = new Map<string, ResultPage>()
  const remote = new Map<string, Older>()
  let sequence = 0
  return async (name: 'sessions.list' | 'sessions.page', fields: GeniFields, remaining: number) => {
    const cursor = String(fields.cursor)
    let older: { host: string; cursor: string }[] | undefined
    let page: ResultPage
    if (name === 'sessions.list' && fields.cursor) {
      const next = pages.get(cursor)
      requireThat(next && Object.keys(fields).length === 1)
      page = next
    } else {
      let query = fields
      let rows = scope.allowed
      if (name === 'sessions.page') {
        const previous = remote.get(cursor)
        requireThat(scope.catalog && previous && normalize(fields.host) === normalize(previous.catalog.host))
        remote.delete(cursor)
        const { catalog } = previous
        const known = new Set(scope.allowed.map(s => s.id))
        rows = (await scope.catalog.older(catalog)).filter(s => s.device === catalog.device && !known.has(s.id))
        scope.allowed.push(...rows)
        query = { ...previous.query, host: catalog.device }
      }
      page = { rows: rows.filter(s => match(s, query)), offset: 0 }
      const sources = (scope.catalog?.available() ?? []).filter(c => onHost(c.host, c.device, query.host))
      older = []
      for (const catalog of sources) {
        if (older.length >= 6) break
        const cursor = 'P' + ++sequence
        remote.set(cursor, { catalog, query })
        older.push({ host: catalog.host, cursor })
      }
    }
    // A complete page always fits within the response budget. In particular
    // continuation tokens must not be lost to generic tool-output clipping.
    const sessions = []
    const result = { matches: page.rows.length, older: older?.length ? older : undefined }
    let left = Math.min(4400, remaining - 100) - JSON.stringify(result).length
    let offset = page.offset
    while (offset < page.rows.length && sessions.length < 16) {
      const item = sessionIndex(scope, page.rows[offset])
      left -= JSON.stringify(item).length + 1
      if (left < 0) break
      sessions.push(item)
      offset++
    }
    if (left < 0 && !sessions.length) return { limitReached: true }
    let next: string | undefined
    if (offset < page.rows.length) {
      next = 'L' + ++sequence
      pages.set(next, { rows: page.rows, offset })
    }
    return { ...result, next, sessions }
  }
}
