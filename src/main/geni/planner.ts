import { meetingData, type EvidenceGrant } from './meeting-sources'
import { learnMeeting } from './learning'
import type { CalendarSource, GeniCalendar, GeniCalendarInfo, GeniCommand, GeniEvent, GeniEventDraft, GeniOwnerCommand, GeniResult } from '@shared/geni'
import { GENI_CALENDARS, isAgentCalendar } from '@shared/geni'
import type { CalendarLink, GeniData, GeniStore } from './store'
import { recordActivity } from './store'
import { newId, type Check } from './workspace'
import { requireThat } from './validation'

export type CalendarSetup = Extract<GeniOwnerCommand, { op: 'calendar' }>
export type RemoteEvent = { draft: GeniEventDraft; link: CalendarLink; readOnly: boolean }
export type CalendarPage = { events: RemoteEvent[]; from: number; to: number; complete: boolean }
export interface CalendarService {
  load(): Promise<void>
  status(): GeniCalendarInfo[]
  binding?(id: GeniCalendar): string | undefined
  connect(options: CalendarSetup, check: Check): Promise<void>
  disconnect(calendar: GeniCalendar): Promise<void>
  cancel(calendar: GeniCalendar): void
  list(calendar: GeniCalendar, check: Check): Promise<CalendarPage>
  save(calendar: GeniCalendar, draft: GeniEventDraft, link: CalendarLink | undefined, id: string, check: Check): Promise<RemoteEvent>
  remove(link: CalendarLink, check: Check): Promise<void>
  dispose(): void
}

function detached(event: GeniEvent): void {
  event.guests = []
  event.calendar = 'local'
  delete event.start
  delete event.readOnly
  event.cancelled = true
  ++event.version
}

export function detachOrDrop(data: GeniData, event: GeniEvent): void {
  delete data.links[event.id]
  const account = data.agentCalendars?.find(c => c.id === event.calendar)?.account
  if (event.prepared || event.sources.length || Object.values(data.meetings ?? {}).some(state => state.events[event.id]) || Object.keys(data.chats).some(k => k === event.id || k.endsWith('/' + event.id)) || event.call) {
    if (account) (data.detachedOwners ??= {})[event.id] = account
    detached(event)
  } else data.events.splice(data.events.indexOf(event), 1)
}

export function importEvents(data: GeniData, calendar: CalendarSource, page: CalendarPage): void {
  const existing = new Map(Object.entries(data.links).filter(([, link]) => link.calendar === calendar).map(([id, link]) => [link.remote, id]))
  const occurrences = new Map(Object.entries(data.links).filter(([, link]) =>
    link.calendar === calendar && link.occurrence).map(([id, link]) => [link.occurrence, id]))
  const seen = new Set<string>()
  for (const remote of page.events) {
    const id = remote.link.occurrence && occurrences.get(remote.link.occurrence) || existing.get(remote.link.remote) || newId()
    const unique = remote.link.occurrence ?? remote.link.remote
    if (seen.has(unique)) continue
    seen.add(unique)
    const old = data.links[id]
    if (old) existing.delete(old.remote)
    const current = data.events.find(row => row.id === id)
    if (current) {
      if (old?.revision === remote.link.revision && old.remote === remote.link.remote) {
        data.links[id] = remote.link
        continue
      }
      Object.assign(current, remote.draft, { readOnly: remote.readOnly, version: current.version + 1 })
    } else data.events.push({ ...remote.draft, id, sources: [], version: 1, readOnly: remote.readOnly })
    data.links[id] = remote.link
  }
  // Only reconcile disappearances after a complete, successful collection.
  // A truncated page, account error or short sync range cannot delete prep.
  for (const id of existing.values()) {
    const event = data.events.find(row => row.id === id)
    if (!event?.start) continue
    const expired = event.start + event.minutes * 60_000 < page.from
    if (expired && !isAgentCalendar(calendar) || page.complete && (expired || event.start >= page.from && event.start < page.to)) detachOrDrop(data, event)
  }
}

type Planning = Extract<GeniCommand, { op: 'save-event' | 'cancel-event' | 'sources' | 'sync' }> | CalendarSetup
export class Planner {
  private busy = false
  constructor(private readonly store: GeniStore, readonly service: CalendarService, private readonly now: () => number) {}

  info(): GeniCalendarInfo[] { return this.service.status() }

  private async sync(calendar: GeniCalendar, check: Check): Promise<GeniResult> {
    const page = await this.service.list(calendar, check)
    return this.store.update(data => {
      check()
      importEvents(data, calendar, page)
      return { message: GENI_CALENDARS[calendar] + ' updated.' }
    })
  }

  async change(c: Planning, check: Check, requestId: string, account?: string, grant?: EvidenceGrant): Promise<GeniResult> {
    if (c.op === 'calendar' && c.action === 'cancel') {
      this.service.cancel(c.calendar)
      return { message: 'Calendar sign-in cancelled.' }
    }
    requireThat(!this.busy, 'Wait for the current calendar change to finish.')
    this.busy = true
    try {
      check()
      if (c.op === 'sync') {
        requireThat(!isAgentCalendar(c.calendar), 'Refresh this calendar through its agent.')
        return await this.sync(c.calendar, check)
      }
      if (c.op === 'calendar') {
        if (c.action === 'connect') {
          await this.service.connect(c, check)
          return await this.sync(c.calendar, check)
        }
        await this.service.disconnect(c.calendar)
        return await this.store.update(data => {
          for (const row of [...data.events]) if (row.calendar === c.calendar) detachOrDrop(data, row)
          for (const state of Object.values(data.meetings ?? {})) if (state.grants) delete state.grants[c.calendar]
          return { message: 'Disconnected. Your private preparation is still in Togle.' }
        })
      }
      const existing = c.id && this.store.data.events.find(e => e.id === c.id)
      if (c.id) requireThat(existing && existing.version === c.version, 'This meeting changed. Open the latest version.')
      const id = c.id ?? newId()
      if (c.op === 'sources') return await this.store.update(data => {
        check()
        const event = data.events.find(e => e.id === id)
        requireThat(event && event.version === c.version, 'The meeting changed. Review the selected sessions.')
        if (account && grant) {
          const settings = meetingData(data, account)
          const record = settings.events[id] ??= {}
          record.selection = grant
        }
        event.sources = c.ids
        if (account) learnMeeting(data, account, event, this.now(), 'sources')
        ++event.version
        return { message: 'Meeting sources updated.', id }
      })
      const link = this.store.data.links[id]
      requireThat((!existing || !existing.readOnly && !isAgentCalendar(existing.calendar)) && !isAgentCalendar(link?.calendar), 'Change this event in its original calendar.')
      if (existing && existing.calendar !== 'local') requireThat(link, 'Refresh the calendar before making changes.')
      const guests = existing && existing.guests.length || c.op === 'save-event' && c.draft.guests.length
      requireThat(!guests || c.notifyGuests === true, 'Confirm the calendar guest notifications first.')
      if (c.op === 'cancel-event') {
        requireThat(existing, 'This meeting no longer exists.')
        if (link) await this.service.remove(link, check)
        return await this.store.update(data => {
          const event = data.events.find(e => e.id === id)
          requireThat(event?.version === c.version, 'Refresh your meetings before continuing.')
          if (!link) check()
          delete data.links[id]
          if (event.start || event.call || event.prepared || event.sources.length || Object.values(data.meetings ?? {}).some(state => state.events[id]) || Object.keys(data.chats).some(k => k === id || k.endsWith('/' + id))) detached(event)
          else data.events.splice(data.events.indexOf(event), 1)
          recordActivity(data, this.now(), 'Cancelled meeting', event.title)
          return { message: 'Meeting cancelled.', id }
        })
      }
      const { calendar, title, minutes, start, guests: addresses } = c.draft
      requireThat(!isAgentCalendar(calendar), 'Agent calendars are read only.')
      requireThat(!link || calendar === link.calendar, 'Cancel the existing calendar event before moving it.')
      requireThat(!start || start + minutes * 60_000 > this.now(), 'Choose a future time.')
      requireThat(existing || this.store.data.events.filter(e => e.calendar === 'local' && !e.start).length < 100,
        'Remove an unused preparation first.')
      // Explicit whitelist. Geni answers, linked agents, notes and screenshots
      // are never calendar event fields, even for an event with no guests.
      const draft = { title: title.trim(), calendar, minutes, start, guests: addresses }
      const result = calendar !== 'local' ? await this.service.save(calendar, draft, link, requestId, check) : undefined
      return await this.store.update(data => {
        if (!result) check()
        const row = data.events.find(e => e.id === id)
        requireThat(!c.id || row && row.version === c.version, 'The meeting changed. Refresh the calendar.')
        const event: GeniEvent = { ...(row ?? { sources: [] }), ...(result?.draft ?? draft), id,
          version: (row?.version ?? 0) + 1, cancelled: undefined, readOnly: result?.readOnly }
        if (result) data.links[id] = result.link
        if (row) data.events[data.events.indexOf(row)] = event
        else data.events.unshift(event)
        if (account) learnMeeting(data, account, event, this.now(), 'duration')
        const label = row ? 'Meeting updated' : event.start ? 'Meeting scheduled' : 'Private preparation created'
        recordActivity(data, this.now(), label, event.title, { event: id })
        return { message: label, id }
      })
    } finally { this.busy = false }
  }
}
