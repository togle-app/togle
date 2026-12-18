import { test } from 'node:test'
import assert from 'node:assert/strict'
import { createHash, randomBytes } from 'node:crypto'
import { workDir } from './helpers.mjs'
workDir('geni-calendars')
const T = await import('./.build/togle.mjs')
const key = () => randomBytes(16).toString('hex')
const now = new Date('2026-12-15T11:00:00Z').getTime()
const google = { id: 'remote', summary: 'Review', etag: '"v1"', organizer: { self: true },
  start: { dateTime: '2026-12-15T13:30:00+01:00' }, end: { dateTime: '2026-12-15T14:00:00+01:00' }, attendees: [{ email: 'team@example.com' }] }
const outlook = { id: 'office', subject: 'Review', '@odata.etag': 'W/"v1"', isOrganizer: true, type: 'singleInstance',
  start: { dateTime: '2026-12-15T12:30:00.0000000', timeZone: 'UTC' }, end: { dateTime: '2026-12-15T13:00:00.0000000', timeZone: 'UTC' } }
const check = () => {}

test('desktop authorization uses an ephemeral loopback, matching state, and S256 proof', async () => {
  let challenge
  const response = await T.authorizeCalendar('google', 'desktop', async href => {
    const url = new URL(href)
    challenge = url.searchParams.get('code_challenge')
    assert.equal(url.searchParams.get('code_challenge_method'), 'S256')
    const redirect = new URL(url.searchParams.get('redirect_uri'))
    assert.equal(redirect.hostname, '127.0.0.1')
    redirect.searchParams.set('code', 'fixture')
    redirect.searchParams.set('state', 'wrong')
    assert.equal((await fetch(redirect)).status, 400)
    redirect.searchParams.set('state', url.searchParams.get('state'))
    assert.equal((await fetch(redirect)).status, 200)
  }, new AbortController().signal)
  assert.equal(response.code, 'fixture')
  assert.equal(createHash('sha256').update(response.verifier).digest('base64url'), challenge)
})

test('both providers parse UTC, distinguish organizer rights and omit all private fields on write', () => {
  const event = T.calendarEvent('google', google)
  const ms = T.calendarEvent('outlook', outlook)
  assert.equal(event.draft.start, ms.draft.start)
  assert.equal(ms.draft.minutes, 30)
  assert.equal(T.calendarEvent('google', { ...google, organizer: {} }).readOnly, true)
  assert.equal(T.calendarEvent('outlook', { ...outlook, type: 'occurrence' }).readOnly, true)
  assert.equal(T.calendarEvent('outlook', { ...outlook, isCancelled: true }), undefined)
  const payload = T.calendarPayload({ ...event.draft, notes: 'secret notes', sources: ['private'] }, key(), event)
  assert.deepEqual(Object.keys(payload).sort(), ['end', 'start', 'summary'])
  assert.match(T.calendarPayload(ms.draft, key()).transactionId, /^[0-9a-f]+$/)
})

for (const id of ['google', 'outlook']) test(id + ' sync, invitation review, stale remote revision and disconnect preserve private prep', async t => {
  const g = id === 'google'
  const requests = []
  let remote = g ? google : outlook
  const service = new T.DesktopCalendars({
    now: () => now,
    authorize: async () => ({ code: 'code', verifier: 'verifier', redirect: 'http://localhost' }),
    config: () => ({ clientId: g ? 'desktop.apps.googleusercontent.com' : '00000000-0000-4000-8000-000000000001' }),
    fetch: async (url, init) => {
      requests.push({ url: String(url), ...init })
      if (String(url).endsWith('/token')) return Response.json({ refresh_token: 'refresh', access_token: 'access', expires_in: 3600 })
      if (url.pathname === '/v1/userinfo') return Response.json({ sub: 'user1', email: 'work@example.test', email_verified: true })
      if (url.pathname === '/v1.0/me') return Response.json({ id: 'user1', mail: 'work@example.test' })
      if (init.method === 'GET' && (g ? url.searchParams.has('timeMin') : url.searchParams.has('startDateTime')))
        return Response.json(g ? { items: [remote] } : { value: [remote] })
      if (init.method === 'PATCH') {
        const body = JSON.parse(init.body)
        assert.ok(!body.sources && !body.notes && !body.description)
        assert.equal(init.headers['If-Match'], g ? google.etag : outlook['@odata.etag'])
        remote = { ...remote, ...(g ? { summary: body.summary, etag: '"v2"' } : { subject: body.subject, '@odata.etag': 'W/"v2"' }) }
      }
      return Response.json(remote)
    }
  })
  t.after(() => service.dispose())
  const store = new T.GeniStore(() => {}, { read: async () => null, write: async () => {} })
  await store.load()
  const planner = new T.Planner(store, service, () => now)
  const change = c => planner.change(c, check, key())
  await change({ op: 'calendar', action: 'connect', calendar: id })
  assert.match(service.binding(id), /^[a-f0-9]{32}$/)
  assert.equal(service.status().find(row => row.id === id).account, 'work@example.test')
  assert.equal(store.data.events.length, 1)
  const row = store.data.events[0]
  await change({ op: 'sources', id: row.id, version: 1, ids: ['session'] })
  const draft = { title: 'New date', start: row.start, minutes: row.minutes, calendar: id, guests: ['team@example.com'] }
  const update = { op: 'save-event', id: row.id, version: 2, draft }
  await assert.rejects(change(update), /guest/)
  await change({ ...update, notifyGuests: true })
  const event = store.data.events[0]
  assert.equal(event.title, 'New date')
  assert.deepEqual(event.sources, ['session'])
  assert.equal(requests.filter(r => r.method === 'PATCH').length, 1)
  remote = { ...remote, etag: '"v3"', '@odata.etag': 'W/"v3"' }
  await assert.rejects(change({ ...update, notifyGuests: true, version: 3 }), /changed/)
  assert.equal(requests.filter(r => r.method === 'PATCH').length, 1)
  await change({ op: 'calendar', action: 'disconnect', calendar: id })
  assert.equal(store.data.events[0].calendar, 'local')
  assert.deepEqual(store.data.events[0].sources, ['session'])
  assert.deepEqual(store.data.events[0].guests, [])
})

test('moving a single exception preserves its preparation and separates next week’s occurrence', () => {
  const data = T.initialData()
  const instance = (id, start, moved = start) => T.calendarEvent('google', {
    ...google, id, recurringEventId: 'series', etag: id, originalStartTime: {dateTime: start},
    start: {dateTime:moved}, end:{dateTime:new Date(Date.parse(moved) + 1800000).toISOString()}
  })
  const first = '2026-12-15T13:00Z', next = '2026-12-22T13:00Z'
  const page = events => T.importEvents(data,'google',{events, from:now-10000, to:now+15*86400000, complete:true})
  page([instance('first',first),instance('next',next)])
  const [left, right] = data.events
  data.chats['manager/' + left.id] = [{text:'old notes'}]
  page([instance('moved',first,'2026-12-15T15:30Z'),instance('next',next)])
  assert.deepEqual(data.events.map(e => e.id),[left.id,right.id])
  assert.equal(data.events[0].start, Date.parse('2026-12-15T15:30Z'))
  assert.equal(data.events[0].version,2)
  assert.equal(data.chats['manager/' + right.id],undefined)
  page([instance('next',next)])
  assert.equal(data.events[0].cancelled,true)
  assert.equal(data.events[0].calendar,'local')
  assert.equal(data.events[1].calendar,'google')
})

test('phone time inputs resolve in the desktop time zone, including spring gap and repeated local hour', () => {
  const { localFields, fromLocalFields } = T.geniLogic
  const zone = 'Europe/Berlin'
  assert.ok(Number.isNaN(fromLocalFields('2026-03-29', '02:30', zone)))
  const when = fromLocalFields('2026-10-25', '02:30', zone)
  assert.deepEqual(localFields(when, zone), { day: '2026-10-25', time: '02:30' })
})
