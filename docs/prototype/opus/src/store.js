// One state for both screens. The phone and the desktop read the same lists, so
// an answer on one leaves the other as well.
import { useSyncExternalStore } from 'react'
import { DAYS, DEVICES, EVENTS, LENGTHS, LOG, NOW, PEOPLE, PLAN, QUEUE, SESSIONS, SSH, STEPS, THREADS, TODAY, TODOS, clock, plural } from './data'

// The shell after a few minutes of work, for every step but the first launch.
const SEED = [
  { prompt: [['b', '~/code/storefront'], ['d', ' main']], text: 'git pull' }, ['Updating 52e8d17..9b1f0c3'], [' src/cart/summary.ts | 4 ', ['g', '++'], ['r', '--']]
]
const READY = ['agents', 'look', 'inbox', 'calendar', 'server']
const copy = value => structuredClone(value)
const shell = (id, host = 'laptop') => ({ id, host, cwd: 'storefront', lines: [], past: [], ahead: [], busy: false, hint: null })

function begin(keep = {}) {
  return {
    mode: 'design', frames: 'desktop', theme: 'dark', ...keep,
    step: 'start',
    setup: {
      kind: 'found', stage: 'offer', ready: [], google: false,
      on: Object.fromEntries(PLAN.map(row => [row.id, true])),
      picks: { look: 0, checks: 0, send: 0, brief: 0, where: 0 }
    },
    desk: { view: 'session', id: 'shell', tab: 'terminal', panes: ['shell'], geni: true, bar: false },
    phone: { tab: 'today', page: null, paired: false, listening: false },
    devices: copy(DEVICES), away: {}, sessions: copy(SESSIONS), shells: { shell: shell('shell') },
    queue: copy(QUEUE), open: 'push', todos: copy(TODOS), threads: copy(THREADS), thread: 'maya', filter: 'all', fyi: false,
    events: copy(EVENTS), event: 'design', hidden: [], find: null,
    log: copy(LOG), briefs: [], turns: [], toasts: [], testing: false, paused: false, access: 'answer', font: 13,
    rules: { mail: 1, calendar: 1, agents: 1 }, nina: 'ask'
  }
}

let state = begin()
let epoch = 0
let serial = 0
const listeners = new Set()
const subscribe = fn => { listeners.add(fn); return () => listeners.delete(fn) }

export const get = () => state
export const useStore = () => useSyncExternalStore(subscribe, get)
export function put(change) {
  state = { ...state, ...(typeof change === 'function' ? change(state) : change) }
  for (const fn of listeners) fn()
}
/** Reset cancels everything that was still going to happen. */
export function later(ms, fn) {
  const mine = epoch
  setTimeout(() => { if (mine === epoch) fn() }, ms)
}
const within = (key, id, change) => put(s => ({ [key]: { ...s[key], [id]: { ...s[key][id], ...(typeof change === 'function' ? change(s[key][id]) : change) } } }))
export const patchSession = (id, change) => within('sessions', id, change)
export const patchShell = (id, change) => within('shells', id, change)
export const patchThread = (id, change) => within('threads', id, change)
export const desk = change => put(s => ({ desk: { ...s.desk, ...change } }))
export const phone = change => put(s => ({ phone: { ...s.phone, ...change } }))

// ---- What the screens count ----
export const waiting = s => s.queue.filter(item => !item.done)
export const isReady = (s, key) => s.setup.on[key] && (s.setup.stage === 'done' || s.setup.ready.includes(key))
export const eventsOn = (s, day) => s.events.filter(e => e.day === day && !s.hidden.includes(e.account)).sort((a, b) => a.start - b.start)
export const nextEvent = s => s.events.filter(e => e.day === 2 && e.start > NOW).sort((a, b) => a.start - b.start)[0]
export const sessionsOn = (s, device) => Object.values(s.sessions).filter(x => x.device === device)
export const inGroup = (s, group) => Object.values(s.threads).filter(t => t.group === group && (s.filter === 'all' || t.account === s.filter))

// ---- Messages at the edge of the screen ----
export function toast(text, extra = {}) {
  const id = ++serial
  put(s => ({ toasts: [...s.toasts.slice(-2), { id, text, ...extra }] }))
  later(extra.undo ? 9000 : 6000, () => dropToast(id))
}
export const dropToast = id => put(s => ({ toasts: s.toasts.filter(t => t.id !== id) }))
export const note = (text, why, extra = {}) => put(s => ({ log: [{ id: 'log' + ++serial, at: 'Now', text, why, ...extra }, ...s.log] }))

// ---- Moving around ----
const STEP_OF = { today: 'today', inbox: 'inbox', calendar: 'calendar', session: 'terminal', device: 'devices', devices: 'devices', settings: null }
export function openView(view, id, extra = {}) {
  put(s => {
    const next = { ...s.desk, view, id: id ?? null, bar: false, ...extra }
    if (view === 'session') {
      next.tab = extra.tab ?? 'terminal'
      next.panes = id === 'exports' && s.sessions.exports.device === 'laptop' ? ['exports', 'shell', 'dev'] : [id]
      next.back = null
    }
    const step = s.setup.stage === 'done' ? STEP_OF[view] ?? s.step : s.step
    return {
      desk: next, step,
      ...(view === 'inbox' && id ? { thread: id } : {}),
      ...(view === 'calendar' && id ? { event: id } : {})
    }
  })
}
export const openPhone = (tab, page = null) => phone({ tab, page })
/** Open the same thing on the screen that asked. */
export function follow(where, view, id, extra) {
  if (where !== 'phone') return openView(view, id, extra)
  if (view === 'session') return openPhone('devices', { kind: 'session', id, tab: extra?.tab })
  if (view === 'inbox') return openPhone('inbox', id ? { kind: 'thread', id } : null)
  if (view === 'calendar') return openPhone('calendar', id ? { kind: 'event', id } : null)
  if (view === 'device') return openPhone('devices', { kind: 'device', id })
  return openPhone(view === 'settings' ? 'devices' : view)
}
export function reset() {
  epoch++
  const { mode, frames, theme } = state
  state = begin({ mode, frames, theme })
  put({})
}
export function walk(id) {
  if (id === 'start') return reset()
  if (state.setup.stage !== 'done') {
    setSetup({ on: begin().setup.on })
    finishSetup(true)
  }
  const places = {
    today: [['today'], 'today'], inbox: [['inbox', 'maya'], 'inbox'], calendar: [['calendar', 'design'], 'calendar'],
    terminal: [['session', 'exports'], 'devices', { kind: 'session', id: 'exports' }], devices: [['devices'], 'devices'], phone: [['today'], 'today']
  }
  const [view, tab, page = null] = places[id]
  if (!state.shells.shell.lines.length) patchShell('shell', { lines: SEED })
  openView(...view)
  put(s => ({ step: id, desk: { ...s.desk, geni: false }, phone: { ...s.phone, tab, page, paired: true }, frames: id === 'phone' && s.frames === 'desktop' ? 'both' : s.frames }))
}
export const stepAfter = id => STEPS[STEPS.findIndex(s => s.id === id) + 1]

// ---- First launch ----
export const setSetup = change => put(s => ({ setup: { ...s.setup, ...change } }))
// What each part of the plan brings in. A part that is left out can be added later.
const FAR = ['mac', 'server']
const onFar = item => FAR.includes(SESSIONS[item.session]?.device)
const PART = {
  server: { queue: onFar, bring: s => ({ devices: { ...s.devices, laptop: { ...s.devices.laptop, schedules: s.devices.laptop.schedules.filter(j => j.id !== 'geni') }, mac: copy(DEVICES.mac), server: copy(DEVICES.server) }, away: {}, sessions: { ...s.sessions, translations: copy(SESSIONS.translations), release: copy(SESSIONS.release) } }) },
  inbox: { queue: item => item.kind === 'reply', bring: () => ({}) },
  // Work comes in at once. Personal still needs its Google sign-in, and the overlap comes with it.
  calendar: { queue: item => item.kind === 'overlap', bring: () => ({ events: copy(EVENTS.filter(e => e.account === 'work')) }), signIn: true }
}
function leaveOut(id) {
  if (id === 'server') for (const far of FAR) removeDevice(far)
  if (id === 'calendar') put({ events: [] })
  if (PART[id]) put(s => ({ queue: s.queue.filter(q => !PART[id].queue(q)), log: s.log.filter(row => row.part !== id) }))
  put(s => ({ open: s.queue[0]?.id ?? null }))
}
export function addPart(id) {
  const { queue, bring, signIn: first } = PART[id]
  put(s => ({ ...bring(s), queue: [...s.queue.filter(q => !queue(q)), ...(first ? [] : copy(QUEUE.filter(queue)))], setup: { ...s.setup, google: s.setup.google && !first, on: { ...s.setup.on, [id]: true } } }))
  put(s => ({ open: s.open ?? s.queue[0]?.id ?? null, desk: { ...s.desk, geni: s.desk.geni || !!first } }))
}
export function runSetup() {
  setSetup({ stage: 'running' })
  let wait = 0
  for (const row of PLAN.filter(row => state.setup.on[row.id])) {
    wait += 750
    later(wait, () => put(s => ({ setup: { ...s.setup, ready: [...s.setup.ready, row.id] } })))
  }
  later(wait + 500, () => state.setup.on.calendar ? setSetup({ stage: 'google' }) : finishSetup())
}
export function signIn() {
  setSetup({ stage: 'browser' })
  later(1500, () => {
    // Coming back to this after "Later" brings in what was missing.
    if (!state.events.some(e => e.account === 'personal')) put(s => ({ events: [...s.events, ...EVENTS.filter(e => e.account === 'personal')], queue: [...s.queue, { ...QUEUE.find(q => q.id === 'overlap') }] }))
    finishSetup()
  })
}
/** Without the Personal calendar there is nothing to compare, so the overlap can't show up yet. */
export function signInLater() {
  put(s => ({ queue: s.queue.filter(q => q.id !== 'overlap'), events: s.events.filter(e => e.account !== 'personal') }))
  finishSetup(false, false)
}
export function finishSetup(quiet, google = true) {
  put(s => ({ setup: { ...s.setup, stage: 'done', google, ready: READY }, phone: { ...s.phone, paired: quiet ? true : s.phone.paired } }))
  for (const row of PLAN) if (!state.setup.on[row.id]) leaveOut(row.id)
}
/** Opens the plan again from any place that needs it. */
export function offerSetup() {
  if (state.setup.stage === 'skipped') setSetup({ stage: 'offer' })
  desk({ geni: true, bar: false })
}
export function skipSetup() {
  setSetup({ stage: 'skipped' })
  desk({ geni: false })
}

// ---- The list of what needs you ----
const moveOn = (s, id) => {
  const left = s.queue.filter(q => !q.done && q.id !== id)
  return s.open === id ? left[0]?.id ?? null : s.open
}
function settle(id, text) {
  put(s => ({ queue: s.queue.map(q => q.id === id ? { ...q, done: text } : q), open: moveOn(s, id) }))
  later(1700, () => put(s => ({ queue: s.queue.filter(q => q.id !== id || !q.done) })))
}
function bringBack(item, at) {
  put(s => s.queue.some(q => q.id === item.id && !q.done) ? {} : { queue: s.queue.filter(q => q.id !== item.id).toSpliced(at, 0, { ...item, done: undefined }), open: item.id })
}
export function answer(id, choice) {
  const { queue, sessions } = state
  const item = queue.find(q => q.id === id)
  if (!item || item.done) return
  if (id === 'push') {
    const went = {
      safe: ['Claude Code is pulling Leo’s commits first.', 'Pulling Leo’s commits, then pushing'],
      deny: ['Told Claude Code to leave the branch alone.', 'Skipping the push, writing the notes'],
      allow: ['Overwritten once. Leo’s 2 commits are gone from GitHub.', 'Building the image']
    }[choice]
    patchSession('release', { state: 'working', stopped: undefined, line: went[1], log: [...sessions.release.log.slice(0, -1), ['tool', choice === 'allow' ? 'Bash(git push --force origin release)' : choice === 'safe' ? 'Bash(git pull --rebase origin release)' : 'Skipped the push', choice === 'deny' ? undefined : 'Done']] })
    note(went[0], 'You decided.')
    return settle(id, went[0])
  }
  if (id === 'migrate') {
    const went = {
      allow: ['Allowed. Codex is running the migration.', 'Running the API tests'],
      always: ['Allowed. Togle won’t ask again about local migrations in api-server.', 'Running the API tests'],
      deny: ['Told Codex to continue without the migration.', 'Looking for another way to test']
    }[choice]
    patchSession('status', { state: 'working', stopped: undefined, line: went[1], log: [...sessions.status.log.slice(0, -1), choice === 'deny' ? ['you', 'Don’t run the migration.'] : ['tool', 'Ran npm run migrate', '014_order_status applied']] })
    note(went[0], choice === 'always' ? 'You made a rule. Change it in Settings.' : 'You decided.')
    return settle(id, went[0])
  }
  if (item.kind === 'review') {
    const session = sessions[item.session]
    patchSession(item.session, { state: 'done', line: 'Merged into main' })
    note(`Merged “${session.title}”`, 'You decided.')
    return settle(id, 'Merged into main.')
  }
  if (id === 'overlap') {
    if (choice === 'ask') {
      settle(id, 'Asked Leo for 4:30 PM.')
      later(5000, () => {
        put(s => ({ events: s.events.map(e => e.id === 'release-sync' ? { ...e, start: 990, fresh: true } : e) }))
        note('Moved Release sync to 4:30 PM', 'Leo accepted the time you suggested.', { open: 'release-sync' })
        toast('Leo accepted. Release sync is at 4:30 PM.')
      })
    } else settle(id, 'Kept both. Geni won’t bring it up again.')
  }
}

// ---- Tests finish on the laptop, and everything that waited for them moves ----
function finishTests() {
  if (state.testing || state.sessions.exports.tests.pass === 48) return
  put({ testing: true })
  later(6500, () => {
    patchSession('exports', { tests: { pass: 48, total: 48 }, state: 'review', ended: NOW, line: 'All 48 tests pass' })
    const held = Object.values(state.threads).filter(t => t.when === 'tests')
    for (const thread of held) deliver(thread.id, thread.held)
    put(s => ({ queue: [...s.queue, { id: 'exports', kind: 'review', session: 'exports' }], open: s.open ?? 'exports' }))
    const names = held.map(t => t.from).sort()
    toast(`Tests passed. ${names.join(' and ')} ${names.length === 1 ? 'has' : 'have'} your answer.`, { view: ['inbox', 'maya'] })
    note(`Sent your ${names.length === 1 ? 'reply' : 'replies'} to ${names.join(' and ')}`, 'You approved the text and asked to wait for the tests.', { open: 'thread' })
  })
}
function deliver(id, text) {
  patchThread(id, t => ({ group: 'them', when: undefined, held: undefined, sent: true, due: undefined, gist: 'You answered. Nothing open on your side.', messages: [...t.messages, { from: 'You', at: 'Now', via: t.via, text }] }))
}
export function send(id, how, text) {
  const thread = state.threads[id]
  const at = state.queue.findIndex(q => q.id === id)
  const item = state.queue[at]
  if (how === 'now') {
    deliver(id, text)
    if (item) settle(id, `Sent to ${thread.from} from ${thread.account === 'work' ? 'Work' : 'Personal'}.`)
    toast(`Sent to ${thread.from} from ${thread.account === 'work' ? 'Work' : 'Personal'}.`, { undo: () => {
      put(s => ({ threads: { ...s.threads, [id]: thread } }))
      if (item) bringBack(item, at)
    } })
  } else {
    const words = { tests: 'when the tests pass', review: 'after the 10:00 review', tomorrow: 'tomorrow at 9:00 AM' }[how]
    patchThread(id, { group: 'geni', when: how, held: text, gist: `You approved the reply. It goes out ${words}.` })
    if (item) settle(id, `Geni sends it ${words}.`)
    if (how === 'tests') finishTests()
  }
}
export function unhold(id) {
  const thread = state.threads[id]
  patchThread(id, { group: 'you', when: undefined, held: undefined, gist: THREADS[id].group === 'you' ? THREADS[id].gist : 'Wants the test result before the final sign-off.', drafts: thread.drafts ?? { now: thread.held } })
  if (!state.queue.some(q => q.id === id)) bringBack({ id, kind: 'reply', thread: id }, state.queue.length)
}
export function moveThread(id, group) {
  const before = state.threads[id]
  const name = { you: 'Your turn', fyi: 'Worth knowing' }[group]
  patchThread(id, { group })
  const at = state.queue.findIndex(q => q.id === id)
  const item = state.queue[at]
  if (group === 'fyi' && item) put(s => ({ queue: s.queue.filter(q => q.id !== id), open: moveOn(s, id) }))
  if (group === 'you' && !item) bringBack({ id, kind: 'reply', thread: id }, state.queue.length)
  toast(`Moved to ${name}. ${group === 'you' ? `Geni will do the same with mail from ${before.from}.` : `New mail from ${before.from} still comes to you.`}`, { undo: () => {
    put(s => ({ threads: { ...s.threads, [id]: before } }))
    if (item) bringBack(item, at)
    else put(s => ({ queue: s.queue.filter(q => q.id !== id) }))
  } })
}

// ---- Finding a time ----
/** The free times for the person and length on screen. A time that got booked in the meantime drops out. */
export const slotsOf = s => PEOPLE[s.find.who].slots
  .map((x, id) => ({ ...x, id, len: s.find.length }))
  .filter(x => !(s.keepFree && x.day === 4 && x.start >= 900))
  .filter(x => !s.events.some(e => e.id !== s.find.move && e.day === x.day && e.start < x.start + x.len && x.start < e.start + e.len))
export const slotOf = s => slotsOf(s).find(x => x.id === s.find.pick) ?? slotsOf(s)[0]
/** What the other person reads. It follows the choices until someone edits it. */
export function messageOf(s) {
  const { who, length, note: own } = s.find
  const { note: usual, about } = PEOPLE[who]
  return own ?? usual ?? `Hi ${who}, do you have ${LENGTHS.find(([n]) => n === length)[1]} to ${about}? I’m free at these times:\n\n${slotsOf(s).map(x => `${x.day === TODAY ? 'Today' : DAYS[x.day].long}, ${clock(x.start)}`).join('\n')}`
}
export function findTime(who = 'Maya', where = 'desktop', { move, length = 30 } = {}) {
  put({ find: { who, length, pick: 0, move } })
  if (where === 'phone') openPhone('calendar', { kind: 'find' })
  else openView('calendar', null, { geni: false })
}
export const setFind = change => put(s => ({ find: change && { ...s.find, ...change } }))
/** Books the time and gives back the meeting, so the phone can show it. */
export function invite() {
  const { find, event: before } = state
  const person = PEOPLE[find.who]
  if (!person.calendar) return offer()
  const slot = slotOf(state)
  if (find.move) {
    put({ find: null })
    moveEvent(find.move, slot.day, slot.start)
    return find.move
  }
  const id = 'call' + ++serial
  put(s => ({
    find: null, event: id,
    events: [...s.events, { id, day: slot.day, start: slot.start, len: slot.len, title: find.title?.trim() || person.title, account: person.account, with: [find.who], fresh: true }]
  }))
  toast(`Invite sent to ${find.who} from Work.`, { undo: () => put(s => ({ events: s.events.filter(e => e.id !== id), event: before })) })
  note(`Invited ${find.who} for ${clock(slot.start)}`, 'You picked the time.', { open: id })
  return id
}
/** Someone outside gets the free times by mail and picks one. */
function offer() {
  const { who } = state.find
  const id = who.toLowerCase()
  const { messages } = state.threads[id]
  patchThread(id, { messages: [...messages, { from: 'You', at: 'Now', via: 'email', text: messageOf(state) }] })
  put({ find: null })
  toast(`${who} has your free times. Sent from Personal.`, { view: ['inbox', id], undo: () => patchThread(id, { messages }) })
  note(`Sent ${who} your free times`, 'You approved the text.')
}
export function moveEvent(id, day, start) {
  const before = state.events.find(e => e.id === id)
  put(s => ({ events: s.events.map(e => e.id === id ? { ...e, day, start, fresh: true } : e) }))
  toast(`Moved ${before.title} to ${day === 2 ? '' : DAYS[day].long + ', '}${clock(start)}. Guests get an update.`, { undo: () => put(s => ({ events: s.events.map(e => e.id === id ? before : e) })) })
}
export const toggleAccount = id => put(s => ({ hidden: s.hidden.includes(id) ? s.hidden.filter(x => x !== id) : [...s.hidden, id] }))

// ---- Agents and devices ----
export function startSession({ title, device, project = 'storefront', agent = 'claude', line = 'Reading the project', todo, open, state: mark = 'working', log }) {
  const id = 'new' + ++serial
  put(s => ({
    sessions: { ...s.sessions, [id]: { id, device, project, branch: 'main', agent, account: 'Work', title, state: mark, since: NOW, line, diff: [], log: log ?? [['you', title], ['say', 'I’m reading the project first.']], fresh: true } },
    todos: todo ? s.todos.filter(t => t.id !== todo) : s.todos
  }))
  if (open) openView('session', id)
  return id
}
export function carryOn(ids, device) {
  const list = ids.map(id => state.sessions[id])
  for (const id of ids) patchSession(id, { moving: device })
  later(1800, () => {
    for (const id of ids) patchSession(id, { moving: undefined, device, fresh: true })
    // The panes beside it belong to the computer it left.
    if (ids.includes(state.desk.id)) desk({ panes: [state.desk.id], back: null })
    const what = list.length === 1 ? `“${list[0].title}”` : plural(list.length, 'session')
    const name = state.devices[device].name
    toast(`${what} now ${list.length === 1 ? 'runs' : 'run'} on ${name}.`, { undo: () => { for (const x of list) if (state.devices[x.device]) patchSession(x.id, { device: x.device }) } })
    note(`Continued ${what} on ${name}`, 'You asked. Togle pushed the branch first and stopped the session on the other computer.')
  })
}
/** Computers that can be added: the ones that were removed, then the rest of the SSH settings. */
export const addable = s => [...Object.values(s.away).map(a => ({ id: a.device.id, name: a.device.name })), ...SSH.map(name => ({ id: name, name }))].filter(x => !s.devices[x.id])
export function addDevice(id) {
  if (state.devices[id]) return
  const kept = state.away[id]
  put(s => ({
    away: Object.fromEntries(Object.entries(s.away).filter(([key]) => key !== id)),
    setup: { ...s.setup, on: { ...s.setup.on, server: true } },
    devices: { ...s.devices, [id]: { ...(kept?.device ?? { id, name: id, icon: 'server', kind: 'server', os: 'Linux', plans: [], schedules: [] }), note: 'Connecting' } }
  }))
  later(1600, () => {
    // Removed again before the host was in place.
    if (!state.devices[id]) return kept && put(s => ({ away: { ...s.away, [id]: kept } }))
    within('devices', id, { note: DEVICES[id]?.note ?? 'Always on' })
    if (kept) put(s => ({ sessions: { ...s.sessions, ...Object.fromEntries(kept.sessions.map(x => [x.id, x])) }, queue: [...kept.queue, ...s.queue], open: s.open ?? kept.queue[0]?.id ?? null }))
    if (kept?.device.schedules.some(j => j.geni)) within('devices', 'laptop', d => ({ schedules: d.schedules.filter(j => j.id !== 'geni') }))
  })
}
export function newShell(host) {
  const id = 'shell' + (Object.keys(state.shells).length + 1)
  put(s => ({ shells: { ...s.shells, [id]: shell(id, host) } }))
  return id
}
/** The agents there keep running. Everything that pointed at them leaves this app. */
export function removeDevice(id) {
  if (!state.devices[id]) return
  // Work that was moved there comes back to this laptop.
  for (const x of sessionsOn(state, id)) if (SESSIONS[x.id]?.device === 'laptop') patchSession(x.id, { device: 'laptop' })
  put(s => {
    const { [id]: device, ...devices } = s.devices
    const sessions = sessionsOn(s, id)
    const theirs = q => sessions.some(x => x.id === q.session)
    const queue = s.queue.filter(q => !theirs(q))
    return {
      // Geni's own checks go on from this computer.
      devices: { ...devices, laptop: { ...devices.laptop, schedules: [...devices.laptop.schedules, ...device.schedules.filter(j => j.geni)] } },
      sessions: Object.fromEntries(Object.entries(s.sessions).filter(([, x]) => x.device !== id)),
      away: { ...s.away, [id]: { device, sessions, queue: s.queue.filter(q => theirs(q) && !q.done) } },
      queue, open: queue.some(q => q.id === s.open) ? s.open : queue[0]?.id ?? null
    }
  })
}
export const setSchedule = (device, id, on) => within('devices', device, d => ({ schedules: d.schedules.map(x => x.id === id ? { ...x, on } : x) }))
export const addSchedule = (device, schedule) => within('devices', device, d => ({ schedules: [...d.schedules, schedule] }))
