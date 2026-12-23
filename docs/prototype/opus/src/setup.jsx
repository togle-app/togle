// First launch. The terminal already works. Geni offers one plan and one button.
import { useState } from 'react'
import { FOUND, PLAN, REACH, heading, plural } from './data'
import { Agent, Icon } from './icons'
import { Btn, Pick } from './parts'
import { later, openPhone, openView, patchShell, reset, runSetup, setSetup, signIn, signInLater, skipSetup, useStore, waiting } from './store'
import { Code } from './pair'
import { runAhead } from './shell'

function Found() {
  return (
    <ul className="found" aria-label="Found on this computer">
      {FOUND.map(item => <li key={item.name}>{item.icon === 'claude' || item.icon === 'codex' ? <Agent id={item.icon} size={15} /> : <Icon name={item.icon} size={15} />}{item.name}</li>)}
    </ul>
  )
}

function Row({ row, setup }) {
  const on = setup.on[row.id]
  const ready = setup.ready.includes(row.id)
  const offer = setup.stage === 'offer'
  const google = row.id === 'calendar' && (setup.stage === 'google' || setup.stage === 'browser')
  const next = setup.stage === 'running' && !ready && PLAN.find(r => setup.on[r.id] && !setup.ready.includes(r.id))?.id === row.id
  if (!on && !offer) return null
  return (
    <li className="plan-row" data-off={!on || undefined} data-ready={ready && !google || undefined}>
      <span className="plan-mark">
        {ready && !google ? <Icon name="check" size={15} /> : next ? <span className="mark" data-mark="working"><svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="7" strokeDasharray=".1 3.565" /></svg></span> : <Icon name={row.icon} size={16} />}
      </span>
      <div>
        <h4>{row.title}</h4>
        {ready && !google ? <p>{row.done}</p> : (
          <p>{row.parts.map((part, i, all) => typeof part === 'string'
            // The full stop or comma stays on the line of the word before it.
            ? <span key={i}>{i ? part.replace(/^[.,]/, '') : part}</span>
            : <span key={i} className="keep"><Pick options={part.options} value={setup.picks[part.pick]} disabled={!offer} onChange={v => setSetup({ picks: { ...setup.picks, [part.pick]: v } })} />{all[i + 1]?.match(/^[.,]/)?.[0]}</span>)}</p>
        )}
        {google && (
          <div className="plan-google">
            {setup.stage === 'google'
              ? <><p>Personal needs your OK on Google’s own page.</p><div className="actions"><Btn kind="primary" icon="external" onClick={signIn}>Sign in with Google</Btn><Btn kind="quiet" onClick={signInLater}>Later</Btn></div></>
              : <p>Google’s page is open in your browser. Togle never sees your password.</p>}
          </div>
        )}
      </div>
      {offer && row.id !== 'agents' && <input type="checkbox" checked={on} aria-label={`Set up ${row.title}`} onChange={e => setSetup({ on: { ...setup.on, [row.id]: e.target.checked } })} />}
    </li>
  )
}

/** Someone chose “Later” for the Personal sign-in. */
export function MissingCalendar() {
  const { setup } = useStore()
  if (!setup.on.calendar || setup.google) return null
  const busy = setup.stage === 'browser'
  return <div className="pair-row"><Icon name="calendar" size={20} /><div><h4>Personal calendar is missing</h4><p>{busy ? 'Google’s page is open in your browser.' : 'Without it I can’t see when Work and Personal overlap.'}</p></div><Btn disabled={busy} onClick={signIn}>{busy ? 'Waiting' : 'Sign in'}</Btn></div>
}

function Done({ where }) {
  const s = useStore()
  const n = waiting(s).length
  const stopped = waiting(s).filter(q => q.kind === 'approval').length
  return (
    <div className="setup">
      <h2>{heading(n)}</h2>
      <p>{[s.setup.on.inbox && 'Your mail is sorted.', s.setup.on.calendar && (s.setup.google ? 'Your calendars are together.' : 'Your Work calendar is in.'), stopped > 0 && `${plural(stopped, 'agent has', 'agents have')} stopped to ask you something.`].filter(Boolean).join(' ')}</p>
      <div className="actions"><Btn kind="primary" onClick={() => where === 'phone' ? openPhone('today') : openView('today', null, { geni: false })}>Open Today</Btn><Btn kind="quiet" icon="undo" onClick={reset}>Undo setup</Btn></div>
      <MissingCalendar />
      {!s.phone.paired && (
        <div className="pair-row">
          <Code size={92} />
          <div><h4>Take it with you</h4><p>Point your phone’s camera here. It gets the same list, and you can answer there too.</p></div>
        </div>
      )}
      <ol className="plan done">{PLAN.filter(row => s.setup.on[row.id]).map(row => <Row key={row.id} row={row} setup={{ ...s.setup, ready: PLAN.map(r => r.id) }} />)}</ol>
    </div>
  )
}

const REQUEST = `Hi, I’d like to use Togle with my work mail and calendar. Microsoft asks for an admin to approve it.

Togle needs permission to read both. It can’t send, change or delete anything. It keeps a copy on my computer, and my Claude Code work account reads that copy to write drafts.

You can approve it under Enterprise applications, Admin consent requests.`

function Blocked() {
  const [text, setText] = useState(REQUEST)
  const [sent, setSent] = useState(false)
  return (
    <div className="setup">
      <h2>Your company has to approve Outlook</h2>
      <p>Microsoft stopped the sign-in. An admin decides which apps can read work mail and calendars. I wrote the request for you.</p>
      {sent ? <p className="good"><Icon name="check" size={15} />Request copied. I’ll try again when you tell me it’s approved.</p> : <>
        <textarea rows={9} value={text} aria-label="Request for your admin" onChange={e => setText(e.target.value)} />
        <div className="actions"><Btn kind="primary" icon="copy" onClick={() => setSent(true)}>Copy the request</Btn></div>
      </>}
      <div className="pair-row">
        <Code size={92} />
        <div><h4>Use your phone’s calendar until then</h4><p>If work events already show on your phone, Togle can read them there. Nothing changes in Outlook.</p></div>
      </div>
      <Btn kind="quiet" onClick={() => setSetup({ kind: 'found' })}>Set up everything else</Btn>
    </div>
  )
}

function Nothing() {
  const [done, setDone] = useState(null)
  const connect = id => {
    setDone(id)
    if (id === 'microsoft') later(900, () => setSetup({ kind: 'blocked' }))
    if (id === 'agent') {
      patchShell('shell', s => ({ busy: true, lines: [...s.lines, [['d', 'Installing Claude Code']]] }))
      later(1400, () => { patchShell('shell', s => ({ busy: false, lines: [...s.lines, [['g', '✓'], ' Installed. Type claude to sign in.']] })); runAhead('shell') })
    }
  }
  const rows = [
    ['google', 'email', 'Google', 'Mail and calendar in one sign-in.', 'Connect', 'Google’s page would open in your browser here. This sample stops at that point.'],
    ['microsoft', 'email', 'Microsoft', 'Mail and calendar. Your company may need to approve it.', 'Connect', 'Asking Microsoft…'],
    ['agent', 'bot', 'Claude Code', 'Installs in this terminal. Codex works too.', 'Install', 'Installing in the terminal on the left.'],
    ['phone', 'phone', 'Your phone', 'Reads the calendars you already have there.', 'Pair', 'Point your phone’s camera at this code.']
  ]
  return (
    <div className="setup">
      <h2>Your terminal is ready</h2>
      <p>I found no mail, calendar or agent sign-ins on this computer. Connect what you want to see here, in any order.</p>
      <ul className="connects">
        {rows.map(([id, icon, name, text, verb, after]) => (
          <li key={id}><Icon name={icon} /><div><h4>{name}</h4><p>{done === id ? after : text}</p>{done === id && id === 'phone' && <Code size={92} />}</div><Btn onClick={() => connect(id)} disabled={done === id}>{verb}</Btn></li>
        ))}
      </ul>
      <Btn kind="quiet" onClick={skipSetup}>Only use the terminal</Btn>
    </div>
  )
}

export function Setup({ where = 'desktop' }) {
  const s = useStore()
  const setup = s.setup.stage === 'skipped' ? { ...s.setup, stage: 'offer' } : s.setup
  const [how, setHow] = useState(false)
  if (setup.stage === 'done') return <Done where={where} />
  if (setup.kind === 'none') return <Nothing />
  if (setup.kind === 'blocked') return <Blocked />
  const count = PLAN.filter(row => setup.on[row.id]).length
  return (
    <div className="setup">
      {setup.stage === 'offer' ? <>
        <h2>I can set up the rest</h2>
        <p>I found these on this computer. I read names and settings, and left mail, code and passwords closed.</p>
        <Found />
      </> : <>
        <h2>{setup.stage === 'running' ? 'Setting up' : 'One sign-in left'}</h2>
        <p>{setup.stage === 'running' ? 'You can keep typing in the terminal.' : 'Everything else is ready.'}</p>
      </>}
      <ol className="plan">{PLAN.map(row => <Row key={row.id} row={row} setup={setup} />)}</ol>
      {setup.stage === 'offer' && how && <dl className="reach">{REACH.map(([what, by]) => <div key={what}><dt>{what}</dt><dd>{by}</dd></div>)}</dl>}
      {setup.stage === 'offer' && (
        <div className="setup-go">
          <Btn kind="primary big" disabled={!count} onClick={runSetup}>{count === PLAN.length ? 'Set up' : `Set up these ${count}`}</Btn>
          <Btn kind="quiet" onClick={skipSetup}>Only use the terminal</Btn>
          <p className="fine">You can change or undo all of it in Settings. <button type="button" className="link" aria-expanded={how} onClick={() => setHow(!how)}>How I reach your accounts</button></p>
        </div>
      )}
    </div>
  )
}
