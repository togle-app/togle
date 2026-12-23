/** Desktop OAuth clients. The loopback handler receives only an authorization
 * code. Only this main-process module can read the encrypted refresh token. */
import { createHash, randomBytes } from 'node:crypto'
import { createServer } from 'node:http'
import { shell } from 'electron'
import { isAgentCalendar, type GeniCalendar, type GeniCalendarInfo, type GeniEventDraft } from '@shared/geni'
import { readSecret, writeSecret } from '../storage'
import type { CalendarLink } from './store'
import type { CalendarService, CalendarPage, CalendarSetup, RemoteEvent } from './planner'
import type { Check } from './workspace'
import { requireThat } from './validation'

const endpoints = {
  google: {
    authorize: 'https://accounts.google.com/o/oauth2/v2/auth',
    token: 'https://oauth2.googleapis.com/token',
    scope: 'openid email https://www.googleapis.com/auth/calendar.events',
    profile: 'https://openidconnect.googleapis.com/v1/userinfo',
    events: 'https://www.googleapis.com/calendar/v3/calendars/primary/events',
    callback: '127.0.0.1'
  },
  outlook: {
    authorize: 'https://login.microsoftonline.com/common/oauth2/v2.0/authorize',
    token: 'https://login.microsoftonline.com/common/oauth2/v2.0/token',
    scope: 'offline_access https://graph.microsoft.com/Calendars.ReadWrite https://graph.microsoft.com/User.Read',
    profile: 'https://graph.microsoft.com/v1.0/me?$select=id,mail,userPrincipalName',
    events: 'https://graph.microsoft.com/v1.0/me/events',
    callback: 'localhost'
  }
}
const googleFields = 'id,etag,summary,start,end,attendees(email,self),attendeesOmitted,status,organizer(self),recurringEventId,originalStartTime,recurrence,htmlLink'
const outlookFields = 'id,changeKey,subject,start,end,attendees,isCancelled,isAllDay,isOrganizer,type,seriesMasterId,originalStart,webLink'
const day = 86_400_000
type Config = { clientId: string; clientSecret?: string }
type Authorization = { code: string; verifier: string; redirect: string }
type Saved = Config & { refreshToken: string; subject?: string; label?: string; binding?: string }
type Token = { access: string; until: number }
type Setup = {
  namespace?: string
  fetch?: typeof fetch
  open?: (url: string) => Promise<void>
  config?: (id: GeniCalendar) => Config
  now?: () => number
  authorize?: typeof authorizeCalendar
}
type Json = Record<string, unknown>
const record = (value: unknown): Json => value && typeof value === 'object' && !Array.isArray(value) ? value as Json : {}
const str = (value: unknown) => typeof value === 'string' ? value : ''
const safeError = (error: unknown) => error instanceof CalendarError ? error.message : 'Couldn’t reach the calendar. Check your connection and try again.'
class CalendarError extends Error {}
const noop = () => {}

function configured(calendar: GeniCalendar): Config {
  const clientId = process.env[calendar === 'google' ? 'TOGLE_GOOGLE_CALENDAR_CLIENT_ID' : 'TOGLE_OUTLOOK_CALENDAR_CLIENT_ID']?.trim()
  return { clientId: clientId || '', clientSecret: calendar === 'google' ? process.env.TOGLE_GOOGLE_CALENDAR_CLIENT_SECRET?.trim() : undefined }
}

export async function authorizeCalendar(id: GeniCalendar, clientId: string, open: (url: string) => Promise<void>,
  signal: AbortSignal): Promise<Authorization> {
  const verifier = randomBytes(48).toString('base64url')
  const state = randomBytes(32).toString('base64url')
  const endpoint = endpoints[id]
  const server = createServer()
  server.requestTimeout = server.headersTimeout = 10_000
  const cancelled = () => new CalendarError('Calendar sign-in was cancelled.')
  try {
    await new Promise<void>((resolve, reject) => {
      server.once('error', reject)
      server.listen(0, '127.0.0.1', resolve)
    })
    if (signal.aborted) throw cancelled()
    const address = server.address()
    if (!address || typeof address === 'string') throw new CalendarError('Couldn’t start the calendar sign-in window.')
    const host = endpoint.callback + ':' + address.port
    const redirect = 'http://' + host
    const url = new URL(endpoint.authorize)
    url.search = new URLSearchParams({
      client_id: clientId, response_type: 'code', scope: endpoint.scope, state, redirect_uri: redirect,
      code_challenge: createHash('sha256').update(verifier).digest('base64url'), code_challenge_method: 'S256',
      ...(id === 'google' ? { access_type: 'offline', prompt: 'consent' } : { response_mode: 'query', prompt: 'select_account' })
    }).toString()
    const code = await new Promise<string>((resolve, reject) => {
      const timer = setTimeout(() => reject(new CalendarError('Calendar sign-in timed out. Try again.')), 180_000)
      const abort = () => reject(cancelled())
      signal.addEventListener('abort', abort, { once: true })
      server.on('close', () => { clearTimeout(timer); signal.removeEventListener('abort', abort) })
      server.on('request', (req, res) => {
        res.setHeader('Content-Type', 'text/plain; charset=utf-8')
        res.setHeader('Cache-Control', 'no-store')
        res.setHeader('Referrer-Policy', 'no-referrer')
        res.setHeader('Connection', 'close')
        const params = new URLSearchParams(req.url?.split('?')[1] ?? '')
        if (req.method !== 'GET' || !req.url?.startsWith('/?') || req.headers.host !== host || params.get('state') !== state) {
          res.writeHead(400).end('Use the sign-in link opened by Togle.')
          return
        }
        const code = params.get('code')
        if (!code || params.has('error')) {
          res.writeHead(400).end('Sign-in was not completed. You can return to Togle.')
          return reject(cancelled())
        }
        res.end('Return to Togle to finish connecting your calendar.')
        resolve(code)
      })
      void open(url.href).catch(reject)
    })
    return { code, verifier, redirect }
  } finally {
    server.close()
    server.closeIdleConnections()
  }
}

function time(provider: GeniCalendar, value: unknown): number {
  const object = record(value)
  const dateTime = str(object.dateTime)
  if (!dateTime && object.date) return new Date(str(object.date) + 'T00:00:00').getTime()
  if (provider === 'outlook' && !/(?:Z|[+-]\d\d:\d\d)$/i.test(dateTime)) {
    if (object.timeZone && object.timeZone !== 'UTC') return NaN
    return Date.parse(dateTime + 'Z')
  }
  return Date.parse(dateTime)
}

export function calendarEvent(calendar: GeniCalendar, value: unknown): RemoteEvent | undefined {
  const row = record(value)
  const google = calendar === 'google'
  const remote = str(row.id)
  const revision = str(google ? row.etag : row['@odata.etag'] || row.changeKey)
  if (!remote || remote.length > 1200 || !revision || /[\r\n]/.test(revision) || row.status === 'cancelled' || row.isCancelled) return
  const start = time(calendar, row.start)
  const end = time(calendar, row.end)
  const minutes = Math.round((end - start) / 60_000)
  if (!Number.isFinite(start) || !Number.isFinite(minutes) || minutes <= 0) return
  const title = str(google ? row.summary : row.subject).trim().replace(/\s+/g, ' ').slice(0, 160) || 'Untitled meeting'
  const attendees = (Array.isArray(row.attendees) ? row.attendees : []).map(record).filter(person => !person.self)
  const guests = attendees.map(person => str(google ? person.email : record(person.emailAddress).address)).filter(Boolean)
  // Recurrence exceptions can get new provider IDs when moved. Original start
  // plus the parent series identifies this occurrence even when its time changes.
  const series = str(google ? row.recurringEventId : row.seriesMasterId)
  const original = google ? time(calendar, row.originalStartTime) : Date.parse(str(row.originalStart))
  const occurrence = series && Number.isFinite(original) ?
    createHash('sha256').update(JSON.stringify([calendar, series, original])).digest('hex') : undefined
  const readOnly = google ? !record(row.organizer).self || !!(row.recurrence || row.recurringEventId || row.attendeesOmitted ||
    record(row.start).date) : !row.isOrganizer || row.type !== 'singleInstance' || !!row.isAllDay
  return {
    draft: { title, start, minutes, guests: guests.slice(0, 50), calendar },
    link: { calendar, remote, revision, ...(occurrence ? { occurrence } : {}) },
    readOnly: readOnly || guests.length !== attendees.length || guests.length > 50 || minutes > 1440 || minutes < 5
  }
}

/** Only scheduling metadata goes to the provider. Retain guest RSVP state by
 * omitting the attendees field entirely when the guest list didn't change. */
export function calendarPayload(d: GeniEventDraft, id: string, existing?: RemoteEvent): Json {
  const start = new Date(d.start!).toISOString()
  const end = new Date(d.start! + d.minutes * 60_000).toISOString()
  const changed = existing ? [...existing.draft.guests].sort().join() !== [...d.guests].sort().join() : d.guests.length > 0
  if (d.calendar === 'google') return {
    ...(!existing ? { id: 'geni' + id } : {}),
    summary: d.title, start: { dateTime: start }, end: { dateTime: end },
    ...(changed ? { attendees: d.guests.map(email => ({ email })) } : {})
  }
  const utc = (iso: string) => ({ dateTime: iso.slice(0, -1), timeZone: 'UTC' })
  return {
    ...(!existing ? { transactionId: id } : {}),
    subject: d.title, start: utc(start), end: utc(end),
    ...(changed ? { attendees: d.guests.map(address => ({ emailAddress: { address }, type: 'required' })) } : {})
  }
}

export class DesktopCalendars implements CalendarService {
  private readonly fetch: typeof fetch
  private readonly open: (url: string) => Promise<void>
  private readonly config: (id: GeniCalendar) => Config
  private readonly now: () => number
  private readonly authorize: typeof authorizeCalendar
  private readonly saved = new Map<GeniCalendar, Saved>()
  private readonly bearer = new Map<GeniCalendar, Token>()
  private readonly connecting = new Map<GeniCalendar, AbortController>()
  private readonly syncedAt = new Map<GeniCalendar, number>()
  private readonly error = new Map<GeniCalendar, string>()
  private readonly closed = new AbortController()

  private readonly file: (id: GeniCalendar) => string
  constructor(options: Setup = {}) {
    if (options.namespace && !/^[a-f0-9]{24,32}$/.test(options.namespace)) throw new Error('Invalid calendar workspace.')
    this.file = id => 'geni-calendar-' + (options.namespace ? options.namespace + '-' : '') + id + '.bin'
    this.fetch = options.fetch || globalThis.fetch
    this.open = options.open || (url => shell.openExternal(url))
    this.now = options.now || Date.now
    this.config = options.config || configured
    this.authorize = options.authorize || authorizeCalendar
  }

  async load(): Promise<void> {
    for (const id of ['google', 'outlook'] as const) {
      try {
        const saved = await readSecret<Saved>(this.file(id), true)
        if (saved?.refreshToken && saved.clientId) this.saved.set(id, saved)
      } catch { this.error.set(id, 'Couldn’t unlock this calendar. Reconnect to continue.') }
    }
  }

  /** A separate grant on each connect. Exposed only to this workspace's host. */
  binding(id: GeniCalendar): string | undefined {
    const saved = this.saved.get(id)
    if (saved?.subject && !this.error.has(id)) return saved.binding
  }

  status(): GeniCalendarInfo[] {
    return (['google', 'outlook'] as const).map(id => ({
      id, connected: this.saved.has(id), configured: !!this.config(id).clientId,
      account: this.saved.get(id)?.label, verified: !!this.binding(id),
      syncedAt: this.syncedAt.get(id), error: this.error.get(id)
    }))
  }

  async connect(options: CalendarSetup, check: Check): Promise<void> {
    const id = options.calendar
    requireThat(!this.connecting.has(id) && !this.saved.has(id), 'Disconnect the current calendar before connecting another.')
    const config = this.config(id)
    const clientId = options.clientId?.trim() || config.clientId
    const clientSecret = id === 'google' ? (options.clientSecret?.trim() || (clientId === config.clientId ? config.clientSecret : undefined)) : undefined
    requireThat(clientId && (id === 'google' ? /^[a-zA-Z0-9_-]+\.apps\.googleusercontent\.com$/.test(clientId) :
      /^[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}$/i.test(clientId)), 'Enter the desktop app’s registered client ID.')
    const controller = new AbortController()
    this.connecting.set(id, controller)
    try {
      const auth = await this.authorize(id, clientId, this.open, controller.signal)
      check()
      await this.exchange(id, { clientId, clientSecret }, auth, () => {
        check()
        if (controller.signal.aborted) throw new CalendarError('Sign-in cancelled.')
      })
      this.error.delete(id)
    } catch (error) {
      throw new Error(safeError(error))
    } finally {
      this.connecting.delete(id)
    }
  }

  cancel(id: GeniCalendar): void { this.connecting.get(id)?.abort() }

  async disconnect(id: GeniCalendar): Promise<void> {
    this.cancel(id)
    await writeSecret(this.file(id), null)
    this.saved.delete(id)
    this.bearer.delete(id)
    this.syncedAt.delete(id)
    this.error.delete(id)
  }

  private async exchange(id: GeniCalendar, config: Config, auth?: Authorization, check: Check = noop): Promise<string> {
    const endpoint = endpoints[id]
    const current = this.saved.get(id)
    const form = new URLSearchParams({
      client_id: config.clientId,
      ...(config.clientSecret ? { client_secret: config.clientSecret } : {}),
      ...(auth ? { grant_type: 'authorization_code', code: auth.code, code_verifier: auth.verifier, redirect_uri: auth.redirect } :
        { grant_type: 'refresh_token', refresh_token: current!.refreshToken }),
      ...(id === 'outlook' ? { scope: auth || current?.binding ? endpoint.scope : 'offline_access https://graph.microsoft.com/Calendars.ReadWrite' } : {})
    })
    check()
    const response = await this.fetch(endpoint.token, {
      method: 'POST', body: form, redirect: 'error',
      signal: AbortSignal.any([this.closed.signal, AbortSignal.timeout(20_000)])
    })
    if (!response.ok) throw new CalendarError(auth ?
      'Calendar sign-in failed. Check the desktop app registration and requested permissions.' :
      'The calendar could not refresh access. Disconnect and sign in again.')
    const data = record(await response.json())
    const access = str(data.access_token)
    const refreshToken = str(data.refresh_token) || current?.refreshToken
    if (!access || !refreshToken) throw new CalendarError('The calendar didn’t grant ongoing access. Sign in again.')
    check()
    const saved: Saved = { ...config, refreshToken }
    // A legacy calendar can still sync. Agent sources stay locked until the
    // owner signs in again with the identity scope.
    if (auth || current?.binding) {
      const identity = await this.fetch(new URL(endpoint.profile), {
        method: 'GET', headers: { Authorization: 'Bearer ' + access }, redirect: 'error',
        signal: AbortSignal.any([this.closed.signal, AbortSignal.timeout(20_000)])
      })
      const profile = identity.ok ? record(await identity.json()) : {}
      const subject = str(id === 'google' ? profile.sub : profile.id).trim()
      if (!subject || subject.length > 512) throw new CalendarError('Couldn’t verify the calendar account. Sign in again.')
      saved.subject = createHash('sha256').update(JSON.stringify([id, config.clientId, subject])).digest('hex')
      if (!auth && current?.subject !== saved.subject) throw new CalendarError('Calendar account changed. Disconnect it and sign in again.')
      const label = str(id === 'google' ? profile.email_verified === true && profile.email : profile.mail || profile.userPrincipalName)
      saved.label = /^[^\s@]+@[^\s@]+$/.test(label) && label.length <= 254 ? label : undefined
      saved.binding = auth ? randomBytes(16).toString('hex') : current?.binding
      check()
    }
    if (current?.refreshToken !== refreshToken || auth || current.label !== saved.label) await writeSecret(this.file(id), saved)
    this.saved.set(id, saved)
    this.bearer.set(id, { access, until: this.now() + 1000 * (Number(data.expires_in) || 3600) })
    return access
  }

  private async request(id: GeniCalendar, url: URL, check: Check, method = 'GET', data?: Json, revision?: string): Promise<Json> {
    const config = this.saved.get(id)
    if (!config) throw new CalendarError('Connect the calendar on this desktop first.')
    const root = new URL(endpoints[id].events)
    if (url.origin !== root.origin || url.username || url.password || !(url.pathname === root.pathname ||
      url.pathname.startsWith(root.pathname + '/') || id === 'outlook' && /^\/v1\.0\/me\/(?:calendar\/)?calendarView$/i.test(url.pathname)))
      throw new CalendarError('The calendar returned an invalid page.')
    for (let attempt = 0; attempt < 2; attempt++) {
      check()
      const cached = this.bearer.get(id)
      const access = !attempt && cached && cached.until > this.now() + 60_000 ? cached.access :
        await this.exchange(id, config, undefined, check)
      check()
      const response = await this.fetch(url, {
        method, redirect: 'error', headers: {
          Authorization: 'Bearer ' + access, Accept: 'application/json',
          ...(data ? { 'Content-Type': 'application/json' } : {}),
          ...(id === 'outlook' ? { Prefer: 'outlook.timezone="UTC"' } : {}),
          ...(revision ? { 'If-Match': revision } : {})
        },
        body: data ? JSON.stringify(data) : undefined,
        signal: AbortSignal.any([this.closed.signal, AbortSignal.timeout(25_000)])
      })
      if (response.status === 401 && attempt === 0) continue
      if ([404, 409, 412].includes(response.status)) throw new CalendarError('The event changed in your calendar. Refresh and review it again.')
      if (response.status === 403) throw new CalendarError('Allow access to this calendar and check the app’s calendar permissions.')
      if (!response.ok) throw new CalendarError('The calendar didn’t confirm this request. Refresh your calendar before retrying.')
      return response.status === 204 || method === 'DELETE' ? {} : record(await response.json())
    }
    throw new CalendarError('Reconnect this calendar.')
  }

  async list(id: GeniCalendar, check: Check): Promise<CalendarPage> {
    const now = this.now()
    const from = now - day
    const to = now + day * 60
    const google = id === 'google'
    const start = new Date(from).toISOString()
    const end = new Date(to).toISOString()
    let url = new URL(google ? endpoints.google.events : 'https://graph.microsoft.com/v1.0/me/calendar/calendarView')
    url.search = new URLSearchParams(google ? {
      timeMin: start, timeMax: end, singleEvents: 'true', orderBy: 'startTime', maxResults: '150',
      fields: 'nextPageToken,items(' + googleFields + ')'
    } : { startDateTime: start, endDateTime: end, '$top': '150', '$select': outlookFields }).toString()
    const events: RemoteEvent[] = []
    let complete = false
    try {
      for (let page = 0; page < 5; page++) {
        const payload = await this.request(id, url, check)
        const rows = google ? payload.items ?? [] : payload.value
        if (!Array.isArray(rows)) throw new CalendarError('Couldn’t read the calendar. Refresh to try again.')
        for (const row of rows) {
          const event = calendarEvent(id, row)
          if (event) events.push(event)
        }
        const next = str(google ? payload.nextPageToken : payload['@odata.nextLink'])
        if (!next) { complete = true; break }
        if (google) url.searchParams.set('pageToken', next)
        else url = new URL(next)
      }
      this.syncedAt.set(id, now)
      this.error.delete(id)
      return { events, from, to, complete }
    } catch (error) {
      this.error.set(id, safeError(error))
      throw new Error(safeError(error))
    }
  }

  private async latest(link: CalendarLink, check: Check): Promise<RemoteEvent> {
    if (isAgentCalendar(link.calendar)) throw new CalendarError('Agent calendars are read only.')
    const url = new URL(endpoints[link.calendar].events + '/' + encodeURIComponent(link.remote))
    if (link.calendar === 'google') url.searchParams.set('fields', googleFields)
    else url.searchParams.set('$select', outlookFields)
    const event = calendarEvent(link.calendar, await this.request(link.calendar, url, check))
    if (!event || event.readOnly || event.link.revision !== link.revision || event.link.remote !== link.remote)
      throw new CalendarError('The meeting changed in its original calendar. Refresh and review it again.')
    return event
  }

  async save(calendar: GeniCalendar, draft: GeniEventDraft, link: CalendarLink | undefined, id: string, check: Check): Promise<RemoteEvent> {
    const url = new URL(endpoints[calendar].events + (link ? '/' + encodeURIComponent(link.remote) : ''))
    try {
      const previous = link && await this.latest(link, check)
      const data = calendarPayload(draft, id, previous)
      if (calendar === 'google') {
        url.searchParams.set('fields', googleFields)
        url.searchParams.set('sendUpdates', draft.guests.length || previous?.draft.guests.length ? 'all' : 'none')
      }
      const response = await this.request(calendar, url, check, link ? 'PATCH' : 'POST', data, link?.revision)
      const saved = calendarEvent(calendar, response)
      if (!saved) throw new CalendarError('Check your calendar before trying again. The response was incomplete.')
      return saved
    } catch (error) {
      throw new Error(error instanceof CalendarError ? error.message : 'Couldn’t confirm the change. Refresh the calendar before retrying.')
    }
  }

  async remove(link: CalendarLink, check: Check): Promise<void> {
    try {
      if (isAgentCalendar(link.calendar)) throw new CalendarError('Agent calendars are read only.')
      const current = await this.latest(link, check)
      const url = new URL(endpoints[link.calendar].events + '/' + encodeURIComponent(link.remote))
      if (link.calendar === 'google') url.searchParams.set('sendUpdates', current.draft.guests.length ? 'all' : 'none')
      await this.request(link.calendar, url, check, 'DELETE', undefined, link.revision)
    } catch (error) {
      throw new Error(error instanceof CalendarError ? error.message : 'Couldn’t confirm cancellation. Check the calendar before retrying.')
    }
  }

  dispose(): void {
    this.closed.abort()
    for (const controller of this.connecting.values()) controller.abort()
    this.bearer.clear()
    this.saved.clear()
  }
}
