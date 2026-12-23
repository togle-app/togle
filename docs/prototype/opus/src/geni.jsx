// Geni: a button and a field in the title bar, answers in one panel. The phone shows the same answers.
import { useEffect, useMemo, useRef, useState } from 'react'
import { DAYS, PEOPLE, clock, plural } from './data'
import { Agent, Geni, Icon, Mark } from './icons'
import { Account, Avatar, Btn, IconBtn, Segmented } from './parts'
import { LOOKING, interpret, suggestions } from './ask'
import { Code } from './pair'
import { Composer } from './composer'
import { QueueBody, describe } from './queue'
import { MissingCalendar, Setup } from './setup'
import { enter } from './shell'
import { addable, addDevice, addPart, addSchedule, carryOn, desk, findTime, follow, get, isReady, later, note, offerSetup, openView, phone, put, send, sessionsOn, startSession, toast, useStore, waiting } from './store'

let serial = 0
// What a request needs. Before setup, or without that part, Geni says what is missing.
const NEEDS = { owed: 'inbox', reply: 'inbox', mute: 'inbox', slots: 'calendar', brief: 'calendar', overlap: 'calendar', free: 'calendar', overnight: 'server', run: 'server' }
const EARLY = ['setup', 'outlook', 'look', 'help', 'theme', 'font', 'why', 'port', 'unknown']
function wishOf(text) {
  const { kind, text: t } = interpret(text)
  const s = get()
  if (s.setup.stage !== 'done' && !EARLY.includes(kind)) return { kind: 'setup', t }
  if (s.setup.stage === 'done' && NEEDS[kind] && !(NEEDS[kind] === 'server' ? s.devices.server : isReady(s, NEEDS[kind]))) return { kind: 'missing', t, part: NEEDS[kind] }
  return { kind, t }
}
export function ask(text, where = 'desktop') {
  const clean = text.trim()
  if (!clean) return
  const id = ++serial
  const before = get().turns.length
  const { kind: wish, t, part } = wishOf(clean)
  put(s => ({ turns: [...s.turns, { id, text: clean, kind: null, looking: LOOKING[wish] ?? 'Thinking' }] }))
  // Some answers already have a place. Geni opens it instead of describing it.
  if (PLACES[wish]) {
    put(s => ({ turns: s.turns.map(turn => turn.id === id ? { ...turn, kind: wish } : turn) }))
    desk({ bar: false, ...(where === 'desktop' ? { geni: false } : {}) })
    return PLACES[wish](where, clean)
  }
  if (where === 'phone') phone({ tab: 'geni', page: null })
  else desk({ geni: true, bar: false })
  later(before ? 650 : 850, () => {
    const effect = act(wish, t, where) ?? {}
    put(s => ({ turns: s.turns.map(turn => turn.id === id ? { ...turn, kind: wish, part, ...effect } : turn) }))
  })
}
let before = null
/** Opens Geni with the cursor in its field and nothing asked yet. */
export function openGeni() {
  const here = document.activeElement
  before = here?.closest('.main') ? here : null
  offerSetup()
  requestAnimationFrame(() => document.querySelector('.geni .ask-field input')?.focus({ preventScroll: true }))
}
/** Closes Geni. The cursor goes back to where it was, or to the terminal on screen. */
export function closeGeni() {
  desk({ geni: false })
  if (document.activeElement?.closest('.main')) return
  const field = before?.isConnected ? before : document.querySelector('.main .t-field input')
  field?.focus({ preventScroll: true })
}
export const toggleGeni = () => get().desk.geni ? closeGeni() : openGeni()
/** The orb turns while Geni works. The dot says that the setup waits for a sign-in. */
export function GeniButton() {
  const { desk: { geni: open }, setup: { stage }, turns } = useStore()
  return (
    <button type="button" className="geni-open" aria-expanded={open} title={`${open ? 'Close' : 'Open'} Geni (Ctrl Shift G)`} onMouseDown={e => e.preventDefault()} onClick={toggleGeni}>
      <Geni size={20} busy={stage === 'running' || turns.some(t => !t.kind)} /><b>Geni</b>{stage === 'google' && !open && <Mark kind="waiting" />}
    </button>
  )
}
const PLACES = {
  slots: (where, text) => findTime(Object.keys(PEOPLE).find(name => text.toLowerCase().includes(name.toLowerCase())), where,
    { length: /hour|\b60\b/i.test(text) ? 60 : Number(text.match(/\b(15|45)\b/)?.[0] ?? 30) }),
  needs: where => follow(where, 'today'),
  brief: where => { put({ find: null }); follow(where, 'calendar', 'design') },
  overlap: where => { put({ find: null }); follow(where, 'calendar', 'release-sync') }
}
/** Requests that only change something small happen at once and offer Undo. */
function act(kind, text, where) {
  const s = get()
  if (kind === 'theme') {
    const was = s.theme
    const to = text.includes('light') ? 'light' : 'dark'
    put({ theme: to })
    return { said: `Switched to ${to}.`, undo: () => put({ theme: was }) }
  }
  if (kind === 'font') {
    const was = s.font
    const to = Math.max(11, Math.min(18, was + (/small/.test(text) ? -1 : 2)))
    put({ font: to })
    return { said: `Terminal text is now ${to} px.`, undo: () => put({ font: was }) }
  }
  if (kind === 'pause') {
    put({ paused: true })
    return { said: 'Paused. I won’t check mail or write drafts. Your agents keep running.', undo: () => put({ paused: false }), undoLabel: 'Resume' }
  }
  if (kind === 'free') {
    put({ keepFree: true })
    note('Keeps Friday free after 3 PM', 'You asked. Geni won’t offer that time to anyone.')
    if (where === 'desktop' && s.desk.view !== 'calendar') openView('calendar', null, { geni: true })
    return { said: 'I’ll keep Fridays free after 3 PM. Nobody gets offered that time, and it shows as busy at work.', undo: () => put({ keepFree: false }) }
  }
}

function Said({ turn }) {
  const [undone, setUndone] = useState(false)
  return (
    <div className="card">
      <p>{undone ? turn.undoLabel === 'Resume' ? 'Running again.' : 'Changed back.' : turn.said}</p>
      {!undone && <div className="actions"><Btn icon={turn.undoLabel ? 'play' : 'undo'} onClick={() => { turn.undo(); setUndone(true) }}>{turn.undoLabel ?? 'Undo'}</Btn></div>}
    </div>
  )
}
const MISSING = {
  inbox: ['Your inbox isn’t set up yet. Claude Code and Codex already reach your mail, so it takes one click.', 'Set up the inbox'],
  calendar: ['Your calendar isn’t set up yet. Claude Code already reaches your Work calendar.', 'Set up the calendar'],
  server: ['That needs a computer that stays awake. Your SSH settings list build-server and Office Mac.', 'Add both']
}
function Missing({ s, turn }) {
  const [text, verb] = turn.part === 'server' && s.devices.mac ? ['That needs a computer that stays awake. Your SSH settings list build-server.', 'Add build-server'] : MISSING[turn.part]
  const there = turn.part === 'server' ? s.devices.server : isReady(s, turn.part)
  return <div className="card"><p>{there ? 'That’s set up now. Ask me again.' : text}</p>{!there && <div className="actions"><Btn kind="primary" onClick={() => addPart(turn.part)}>{verb}</Btn></div>}</div>
}
const NEVER_READ = [['Weekly deals', '14 unread'], ['Webinar invitations', '9 unread'], ['A travel site from 2024', '6 unread']]
function Newsletters() {
  const [done, setDone] = useState(false)
  if (done) return <div className="card"><p>I asked all 3 to stop. Until they do, their mail goes straight to Worth knowing.</p></div>
  return (
    <div className="card">
      <p>You haven’t opened anything from these 3 senders since October.</p>
      <ul className="card-list plain">{NEVER_READ.map(([name, count]) => <li key={name}><Icon name="email" /><span><b>{name}</b><small>{count}</small></span></li>)}</ul>
      <div className="actions"><Btn kind="primary" onClick={() => { setDone(true); note('Unsubscribed you from 3 newsletters', 'You asked, and you hadn’t opened them since October.') }}>Unsubscribe from all 3</Btn></div>
      <p className="fine">I use each sender’s own unsubscribe link. Your old mail stays.</p>
    </div>
  )
}
function Needs({ s, where }) {
  const items = waiting(s)
  if (!items.length) return <div className="card"><p>Nothing needs you right now.</p></div>
  return (
    <div className="card">
      <p>{plural(items.length, 'thing needs', 'things need')} you. {items[0].kind === 'approval' ? 'Start with the stopped agents.' : 'This is the order I’d take.'}</p>
      <ul className="card-list">{items.slice(0, 4).map(item => { const d = describe(item, s); return <li key={item.id}><button type="button" onClick={() => { put({ open: item.id }); follow(where, 'today') }}>{d.icon}<span><b>{d.title}</b><small>{d.when}</small></span></button></li> })}</ul>
      <div className="actions"><Btn kind="primary" onClick={() => follow(where, 'today')}>Open Today</Btn></div>
    </div>
  )
}
function Overnight({ s, where }) {
  const stopped = s.sessions.release?.state === 'waiting'
  return (
    <div className="card">
      <p>build-server worked through the night. {stopped ? 'One thing is left for you.' : 'Nothing is left for you.'}</p>
      <ul className="card-list plain">
        <li><Mark kind="done" /><span><b>Nightly tests passed</b><small>1,204 of 1,204, at 2:10 AM</small></span></li>
        <li><Mark kind="done" /><span><b>3 dependency updates</b><small>All minor. They wait in one pull request.</small></span></li>
        {s.sessions.release && <li><Mark kind={s.sessions.release.state} /><span><b>Release checklist</b><small>{s.sessions.release.line}</small></span></li>}
      </ul>
      {stopped && <div className="actions"><Btn kind="primary" onClick={() => { put({ open: 'push' }); follow(where, 'today') }}>Answer Claude Code</Btn></div>}
    </div>
  )
}
function Port({ s, where }) {
  const [done, setDone] = useState(null)
  return (
    <div className="card">
      <p>{done ?? 'Port 3000 is taken by the storefront server you started at 8:31 AM. It runs in the pane below.'}</p>
      {!done && <div className="actions">
        <Btn kind="primary" onClick={() => { setDone('Started on port 3001.'); enter('shell', 'PORT=3001 npm run dev'); if (where !== 'phone' && s.desk.view !== 'session') openView('session', 'exports', { geni: true }) }}>Use port 3001</Btn>
      </div>}
    </div>
  )
}
function Why({ s, where }) {
  // The last command that failed in the terminal on screen, then whatever else is stuck.
  const failed = (s.shells[s.desk.panes.find(p => s.shells[p]?.failed)] ?? s.shells.shell).failed
  if (failed?.port) return <Port s={s} where={where} />
  if (failed) return <div className="card"><p>There’s no command called <code>{failed.command.split(' ')[0]}</code> on this computer.{failed.fix ? <> You probably meant <code>{failed.fix}</code>.</> : ' Install it, or check the spelling.'}</p></div>
  if (s.sessions.release?.state === 'waiting') return (
    <div className="card">
      <p>GitHub rejected the push on build-server because the release branch has 2 commits from Leo that aren’t in the local copy.</p>
      <p>Pulling them first fixes it. Forcing the push would delete them.</p>
      <div className="actions"><Btn kind="primary" onClick={() => { put({ open: 'push' }); follow(where, 'today') }}>Answer Claude Code</Btn></div>
    </div>
  )
  return <div className="card"><p>Nothing has failed in the last hour, on any of your devices.</p></div>
}
function Owed({ s }) {
  const list = ['leo', 'harbor'].map(id => s.threads[id])
  const open = list.filter(t => !t.sent)
  return (
    <div className="card">
      <p>{open.length ? `${plural(open.length, 'person', 'people')} ${open.length === 1 ? 'owes' : 'owe'} you an answer.` : 'Both reminders are out.'}</p>
      <ul className="card-list plain">{list.map(t => <li key={t.id}><Avatar name={t.from} via={t.via} account={t.account} /><span><b>{t.from}</b><small>{t.sent ? 'Reminder sent' : t.subject}</small></span>{!t.sent && <Btn onClick={() => send(t.id, 'now', t.drafts.now)}>Remind</Btn>}</li>)}</ul>
      {open.length === 2 && <p className="fine">Each reminder is one short, friendly line. Open the conversation to read it first.</p>}
    </div>
  )
}
function Sleep({ s }) {
  const here = sessionsOn(s, 'laptop').filter(x => x.state !== 'done')
  const away = s.devices.server
  return (
    <div className="card">
      <p>{here.length ? `${plural(here.length, 'agent')} on this laptop ${here.length === 1 ? 'pauses' : 'pause'} when it sleeps.` : 'No agent runs on this laptop.'} {away ? 'Mail and calendar checks go on, because they run on build-server.' : 'Mail and calendar checks pause too. Add a server to keep them going.'}</p>
      {here.length > 0 && away && <>
        <ul className="card-list plain">{here.map(x => <li key={x.id}><Mark kind={x.state} /><span><b>{x.title}</b><small>{x.moving ? 'Moving to build-server' : x.line}</small></span><Btn disabled={!!x.moving} onClick={() => carryOn([x.id], 'server')}>Continue there</Btn></li>)}</ul>
        <p className="fine">Togle pushes the branch, starts the agent on build-server with a summary, then stops it here.</p>
      </>}
    </div>
  )
}
function Run({ where }) {
  const [id, setId] = useState(null)
  return (
    <div className="card">
      {id ? <p>Running. It’s in the sidebar under build-server, and I’ll tell you how it ends.</p> : <>
        <dl className="facts-list"><dt>Runs</dt><dd><code>npm test</code></dd><dt>On</dt><dd>build-server, which has the most free memory</dd><dt>Branch</dt><dd><code>exp-42-time-zones</code></dd></dl>
        <div className="actions"><Btn kind="primary" icon="play" onClick={() => setId(startSession({ title: 'Run the storefront tests', device: 'server', line: 'Running 1,252 tests', log: [['you', 'npm test'], ['tool', 'Checked out exp-42-time-zones'], ['tool', 'Running 1,252 tests']] }))}>Run</Btn>
          <Btn kind="quiet" onClick={() => follow(where, 'device', 'server')}>Look at build-server</Btn></div>
      </>}
    </div>
  )
}
function Routine({ s }) {
  const [on, setOn] = useState(false)
  const device = s.devices.server ? 'server' : 'laptop'
  return (
    <div className="card">
      {on ? <p>On. The first summary comes tomorrow at 8:00 AM.</p> : <>
        <dl className="facts-list"><dt>What</dt><dd>What ran overnight and what needs you</dd><dt>When</dt><dd>Weekdays at 8:00 AM</dd><dt>Where</dt><dd>{device === 'server' ? 'build-server, because this laptop sleeps at night' : 'This laptop, as soon as it wakes up'}</dd><dt>Uses</dt><dd><Agent id="codex" /> Codex, Work plan</dd></dl>
        <div className="actions"><Btn kind="primary" onClick={() => { setOn(true); addSchedule(device, { id: 'summary', title: 'Morning summary', when: 'Weekdays at 8 AM', next: 'First one tomorrow', geni: true, on: true, fresh: true }) }}>Turn on</Btn></div>
      </>}
    </div>
  )
}
function Devices({ s, where }) {
  const [list] = useState(() => addable(s))
  return (
    <div className="card">
      <p>{list.length ? 'These computers are in your SSH settings.' : 'Every computer in your SSH settings is here.'}</p>
      <ul className="card-list plain">{list.map(({ id, name }) => <li key={id}><Icon name="server" /><span><b>{name}</b><small>{s.devices[id] ? s.devices[id].note === 'Connecting' ? 'Installing Togle’s host' : 'Added' : 'Uses your existing key'}</small></span>{!s.devices[id] && <Btn onClick={() => addDevice(id)}>Add</Btn>}</li>)}</ul>
      <p className="fine">For a computer that isn’t listed, type its SSH name here. For a phone, <button type="button" className="link" onClick={() => ask('Pair my phone', where)}>show a code</button>.</p>
    </div>
  )
}
const LEVELS = [['see', 'See'], ['answer', 'Answer'], ['full', 'Full control']]
export const ACCESS_TEXT = {
  see: 'Reads your list, mail, calendar and sessions. Changes nothing.',
  answer: 'Also writes to agents, answers their questions, sends approved replies and books meetings. No typing in terminals.',
  full: 'Also types in terminals, starts agents and changes schedules.'
}
export function Access({ where }) {
  const { access } = useStore()
  // A phone can't raise its own level.
  if (where === 'phone') return <div className="access"><p><b>{LEVELS.find(([id]) => id === access)[1]}.</b> {ACCESS_TEXT[access]}</p><p className="fine">Change this in Togle on your computer, under Devices.</p></div>
  return <div className="access"><Segmented label="Phone access" options={LEVELS} value={access} onChange={value => put({ access: value })} /><p>{ACCESS_TEXT[access]}</p></div>
}
function Brief({ s, where }) {
  const event = s.events.find(e => e.id === 'design')
  return (
    <div className="card">
      <p>{event.title} starts at {clock(event.start)}. You have to decide if the CSV export ships on Friday.</p>
      <p>{s.sessions.exports.tests.pass} of 48 date checks pass, and Nina holds the window from 1 to 3 PM.</p>
      <div className="actions"><Btn kind="primary" onClick={() => follow(where, 'calendar', 'design')}>Open the brief</Btn></div>
    </div>
  )
}
function Log({ s, where }) {
  return <div className="card"><p>Everything I did today, and why.</p><History limit={4} s={s} where={where} /></div>
}
export function History({ s, limit = 9, where }) {
  const [undone, setUndone] = useState({})
  const [open, setOpen] = useState(null)
  return (
    <ul className="history">
      {s.log.slice(0, limit).map(row => (
        <li key={row.id}>
          <button type="button" aria-expanded={open === row.id} onClick={() => setOpen(open === row.id ? null : row.id)}><span>{undone[row.id] ?? row.text}</span><small>{row.at}</small><Icon name={open === row.id ? 'down' : 'chevron'} size={13} /></button>
          {open === row.id && <div><p>{row.why}</p><div className="actions">
            {row.undo && !undone[row.id] && <Btn onClick={() => setUndone({ ...undone, [row.id]: row.undo })}>Undo</Btn>}
            {row.open === 'thread' && <Btn onClick={() => follow(where, 'inbox', 'maya')}>Show</Btn>}
            {row.open && row.open !== 'thread' && <Btn onClick={() => follow(where, 'calendar', row.open)}>Show</Btn>}
          </div></div>}
        </li>
      ))}
    </ul>
  )
}
function Reply({ s, turn, where }) {
  const thread = s.threads[/sam/.test(turn.text.toLowerCase()) ? 'sam' : 'maya']
  if (thread.sent || thread.when) return <div className="card"><p>{thread.sent ? `You already answered ${thread.from}.` : thread.gist}</p></div>
  return <div className="card"><p>{thread.gist}</p><Composer thread={thread} where={where} compact /></div>
}
function Overlap({ s, where }) {
  const item = s.queue.find(q => q.id === 'overlap' && !q.done)
  return item ? <div className="card"><QueueBody item={item} where={where} /></div> : <div className="card"><p>That’s settled. Release sync is at {clock(s.events.find(e => e.id === 'release-sync').start)}.</p></div>
}

function Answer({ turn, where }) {
  const s = useStore()
  const props = { s, turn, where }
  if (turn.said) return <Said turn={turn} />
  switch (turn.kind) {
    case 'needs': return <Needs {...props} />
    case 'missing': return <Missing {...props} />
    case 'mute': return <Newsletters />
    case 'overnight': return <Overnight {...props} />
    case 'slots': return <div className="card"><p>I marked the free times on the calendar.</p><div className="actions"><Btn onClick={() => PLACES.slots(where, turn.text)}>Look again</Btn></div></div>
    case 'port': return <Port {...props} />
    case 'why': return <Why {...props} />
    case 'owed': return <Owed {...props} />
    case 'sleep': return <Sleep {...props} />
    case 'run': return <Run {...props} />
    case 'routine': return <Routine {...props} />
    case 'device': return <Devices {...props} />
    case 'access': return <div className="card"><p>One level covers everything the phone can do.</p><Access where={where} /></div>
    case 'pair': return <div className="card center"><Code size={150} /><p>{s.phone.paired ? 'Your phone is already paired. Scan this with another one.' : 'Point your phone’s camera at this code.'}</p></div>
    case 'brief': return <Brief {...props} />
    case 'log': return <Log {...props} />
    case 'reply': return <Reply {...props} />
    case 'overlap': return <Overlap {...props} />
    case 'look': return <div className="card"><p>I’ll keep your Windows Terminal theme, font and shortcuts. That’s part of Set up.</p></div>
    case 'setup': return s.setup.stage === 'done'
      ? <div className="card"><p>These accounts are connected. Ask me to change what I may do with any of them.</p><ul className="card-list plain"><li><Account id="work" bare /><span><b>Work</b><small>Mail, calendar, Slack, GitHub, Jira</small></span></li><li><Account id="personal" bare /><span><b>Personal</b><small>Mail, calendar</small></span></li></ul><div className="actions"><Btn onClick={() => follow(where, 'settings')}>Open Settings</Btn></div></div>
      : <div className="card"><p>Inbox and calendar are both in the plan above. Press Set up and I’ll do the rest.</p></div>
    case 'outlook': return <div className="card"><p>Outlook needs one sign-in at Microsoft. If your company has to approve Togle first, I’ll write the request to your admin.</p><div className="actions"><Btn icon="external" onClick={() => toast('In the app, Microsoft’s sign-in page opens in your browser.')}>Sign in with Microsoft</Btn></div></div>
    case 'help': return <div className="card"><p>I set up accounts and devices, sort mail, find meeting times, answer your agents’ questions with you, and change any setting you name.</p></div>
    default: return <div className="card"><p>This sample only knows a few requests, and that isn’t one of them. In the app I’d send it to Claude Code or Codex and show the result here.</p></div>
  }
}

function Turns({ where }) {
  const { turns } = useStore()
  const end = useRef(null)
  useEffect(() => { if (turns.length) end.current?.scrollIntoView({ block: 'nearest', behavior: 'smooth' }) }, [turns.length, turns.at(-1)?.kind])
  return <>
    {turns.map(turn => (
      <section className="turn" key={turn.id}>
        <p className="asked">{turn.text}</p>
        {turn.kind ? <Answer turn={turn} where={where} /> : <p className="looking"><Geni size={18} busy />{turn.looking}</p>}
      </section>
    ))}
    <div ref={end} />
  </>
}
export function Suggestions({ where, onPick = text => ask(text, where), list }) {
  const s = useStore()
  return <ul className="suggest">{(list ?? suggestions(s)).map(text => <li key={text}><button type="button" onClick={() => onPick(text)}>{text}</button></li>)}</ul>
}
export function AskField({ where, placeholder = 'Ask Geni', autoFocus }) {
  const [text, setText] = useState('')
  const go = e => { e.preventDefault(); ask(text, where); setText('') }
  return (
    <form className="ask-field" onSubmit={go}>
      <input value={text} onChange={e => setText(e.target.value)} placeholder={placeholder} aria-label="Ask Geni" autoFocus={autoFocus} />
      <button type="submit" aria-label="Ask" disabled={!text.trim()}><Icon name="send" size={16} /></button>
    </form>
  )
}
export function GeniBody({ where }) {
  const s = useStore()
  const first = s.step === 'start'
  const sees = ['your agents', isReady(s, 'inbox') && 'mail', isReady(s, 'calendar') && 'calendars'].filter(Boolean)
  return <>
    {first ? <Setup where={where} /> : where === 'desktop' && <MissingCalendar />}
    {!s.turns.length && !first && (
      <div className="hello">
        <Geni size={40} />
        <h2>What should I take care of?</h2>
        <p>I can see {new Intl.ListFormat('en-GB').format(sees)}. I ask before I send, book or delete anything.</p>
        <Suggestions where={where} />
      </div>
    )}
    <Turns where={where} />
  </>
}
export function GeniPanel() {
  const s = useStore()
  return (
    <aside className="geni" aria-label="Geni">
      <header>
        <Geni size={24} busy={s.setup.stage === 'running'} />
        <b>Geni</b>
        {s.paused && <span className="chip">Paused</span>}
        {!!s.turns.length && <IconBtn name="plus" label="New question" onClick={() => put({ turns: [] })} />}
        <IconBtn name="close" label="Close Geni" onClick={closeGeni} />
      </header>
      <div className="geni-scroll"><GeniBody where="desktop" /></div>
      <footer><AskField where="desktop" placeholder={s.turns.length ? 'Ask something else' : 'Ask Geni'} /></footer>
    </aside>
  )
}

// ---- The field in the title bar: jump to anything, or ask ----
function matches(s, text) {
  if (s.setup.stage !== 'done') return []
  const words = text.toLowerCase().split(/\s+/).filter(Boolean)
  const hit = value => words.every(w => value.toLowerCase().includes(w))
  const out = []
  for (const x of Object.values(s.sessions)) if (hit(`${x.title} ${x.project} ${x.ref ?? ''} ${s.devices[x.device]?.name}`)) out.push({ id: 's' + x.id, icon: <Mark kind={x.state} />, title: x.title, note: `${s.devices[x.device]?.name}, ${x.project}`, run: () => openView('session', x.id) })
  for (const x of Object.values(s.threads)) if (hit(`${x.from} ${x.subject}`)) out.push({ id: 't' + x.id, icon: <Icon name={x.via} />, title: `${x.from}: ${x.subject}`, note: 'Inbox', run: () => openView('inbox', x.id) })
  for (const x of s.events) if (hit(x.title)) out.push({ id: 'e' + x.id, icon: <Icon name="calendar" />, title: x.title, note: `${DAYS[x.day].short}, ${clock(x.start)}`, run: () => openView('calendar', x.id) })
  for (const x of Object.values(s.devices)) if (hit(x.name)) out.push({ id: 'd' + x.id, icon: <Icon name={x.icon} />, title: x.name, note: 'Device', run: () => openView('device', x.id) })
  for (const [view, name, icon] of [['today', 'Today', 'today'], ['inbox', 'Inbox', 'inbox'], ['calendar', 'Calendar', 'calendar'], ['devices', 'Devices', 'server'], ['settings', 'Settings', 'settings']]) if (hit(name)) out.push({ id: 'v' + view, icon: <Icon name={icon} />, title: name, note: 'Go to', run: () => openView(view) })
  return out.slice(0, 5)
}
export function AskBar() {
  const s = useStore()
  const [text, setText] = useState('')
  const [at, setAt] = useState(0)
  const input = useRef(null)
  const box = useRef(null)
  const open = s.desk.bar
  useEffect(() => { if (open) input.current?.focus() }, [open])
  useEffect(() => {
    if (!open) return
    const away = e => { if (!box.current?.contains(e.target)) desk({ bar: false }) }
    addEventListener('pointerdown', away)
    return () => removeEventListener('pointerdown', away)
  }, [open])
  const rows = useMemo(() => {
    if (!text.trim()) return suggestions(s).map(x => ({ id: x, icon: <Icon name="spark" />, title: x, run: () => ask(x) }))
    const found = matches(s, text)
    const askRow = { id: 'ask', icon: <Geni size={18} />, title: text, note: 'Ask Geni', run: () => ask(text) }
    // A sentence is a question. One or two words usually name something.
    return text.trim().split(/\s+/).length > 2 || !found.length ? [askRow, ...found] : [...found, askRow]
  }, [text, s])
  const pick = row => { row.run(); setText(''); setAt(0); desk({ bar: false }); input.current?.blur() }
  const key = e => {
    if (e.key === 'ArrowDown') { e.preventDefault(); setAt((at + 1) % rows.length) }
    if (e.key === 'ArrowUp') { e.preventDefault(); setAt((at + rows.length - 1) % rows.length) }
    if (e.key === 'Enter') { e.preventDefault(); pick(rows[Math.min(at, rows.length - 1)]) }
    if (e.key === 'Escape') { setText(''); desk({ bar: false }); input.current?.blur() }
  }
  return (
    <div className="askbar" ref={box} data-open={open || undefined}>
      <label className="askbar-field">
        <Geni size={18} />
        <input ref={input} value={text} placeholder="Ask Geni or jump to anything" aria-label="Ask Geni or jump to anything" role="combobox" aria-expanded={open} aria-controls="askbar-list"
          onFocus={() => !open && desk({ bar: true })} onChange={e => { setText(e.target.value); setAt(0) }} onKeyDown={key} />
        <kbd>Ctrl K</kbd>
      </label>
      {open && (
        <ul id="askbar-list" role="listbox">
          {rows.map((row, i) => (
            <li key={row.id} role="option" aria-selected={i === at}>
              <button type="button" tabIndex={-1} onMouseEnter={() => setAt(i)} onClick={() => pick(row)}>{row.icon}<span>{row.title}</span>{row.note && <small>{row.note}</small>}</button>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}
