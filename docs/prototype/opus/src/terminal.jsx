// A session is a terminal. Chat and Changes are two more ways to look at the same one.
import { useEffect, useRef, useState } from 'react'
import { APPROVALS, NOW, ago, plural } from './data'
import { Agent, Icon, Mark, agentName, stateWord } from './icons'
import { Btn, Diff, IconBtn, Segmented } from './parts'
import { answer, carryOn, desk, get, later, newShell, openView, patchSession, patchShell, put, useStore } from './store'
import { enter, ghost, hostOf, promptOf, stop } from './shell'
import { ask } from './geni'

const Seg = ({ part }) => typeof part === 'string' ? part : <span className={'t-' + part[0]}>{part[1]}</span>
function Line({ line }) {
  if (line.prompt) return <div className="t-line"><span className="t-prompt">{line.prompt.map((p, i) => <Seg key={i} part={p} />)} <b>❯</b> </span>{line.text}</div>
  return <div className="t-line">{line.map((p, i) => <Seg key={i} part={p} />)}{line.length === 1 && line[0] === '' && ' '}</div>
}

/** The interactive shell. The field sits on the prompt line, in the terminal's own type. */
export function Shell({ id, focus, hints = true }) {
  const { shells } = useStore()
  const shell = shells[id]
  const [text, setText] = useState('')
  const [at, setAt] = useState(null)
  const field = useRef(null)
  const scroll = useRef(null)
  const rest = shell.busy ? '' : ghost(shell, text)
  useEffect(() => { if (focus) field.current?.focus({ preventScroll: true }) }, [focus])
  useEffect(() => { if (scroll.current) scroll.current.scrollTop = scroll.current.scrollHeight }, [shell.lines.length, shell.ahead.length, shell.hint, shell.busy])
  const key = e => {
    if (e.key === 'Enter') { enter(id, text); setText(''); setAt(null) }
    else if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      if (!shell.past.length) return
      e.preventDefault()
      const next = e.key === 'ArrowUp' ? (at ?? shell.past.length) - 1 : (at ?? shell.past.length) + 1
      const safe = Math.max(0, next)
      setAt(safe >= shell.past.length ? null : safe)
      setText(shell.past[safe] ?? '')
    } else if ((e.key === 'Tab' || e.key === 'ArrowRight') && rest && e.target.selectionStart === text.length) { e.preventDefault(); setText(text + rest) }
    else if (e.ctrlKey && e.key === 'c' && !String(getSelection())) { e.preventDefault(); stop(id); setText('') }
    else if (e.ctrlKey && e.key === 'l') { e.preventDefault(); patchShell(id, { lines: [] }) }
  }
  return (
    <div className="term" ref={scroll} onClick={() => { if (!String(getSelection())) field.current?.focus({ preventScroll: true }) }}>
      {shell.lines.map((line, i) => <Line key={i} line={line} />)}
      {shell.ahead.map((line, i) => <div key={i} className="t-line t-d">{line}</div>)}
      <div className="t-line t-input">
        {!shell.busy && <span className="t-prompt">{promptOf(shell).map((p, i) => <Seg key={i} part={p} />)} <b>❯</b> </span>}
        <span className="t-field"><input ref={field} value={text} onChange={e => { setText(e.target.value); setAt(null) }} onKeyDown={key} placeholder={shell.lines.length ? '' : 'Type a command, or ? to ask Geni'} aria-label="Terminal" spellCheck={false} autoComplete="off" autoCapitalize="off" />{rest && <i aria-hidden="true"><span>{text}</span>{rest}</i>}</span>
      </div>
      {hints && shell.hint && (
        <div className="t-hint"><Icon name="spark" size={14} /><span>{shell.hint.text}</span>
          <button type="button" onClick={() => enter(id, shell.hint.run)}>{shell.hint.label ?? 'Run it'}</button>
          {shell.hint.kind === 'port' && <button type="button" className="plain" onClick={() => ask('Why did that fail?')}>Ask Geni</button>}
        </div>
      )}
    </div>
  )
}

/** What an agent wrote, in the shape its own terminal gives it. */
export function AgentLog({ session }) {
  const [dot, elbow, caret] = session.agent === 'codex' ? ['•', '└', '›'] : ['●', '⎿', '>']
  return session.log.map((row, i) => {
    const [kind, text, extra] = row
    if (kind === 'you') return <div className="t-you" key={i}><span>{caret}</span>{text}</div>
    if (kind === 'say') return <div className="t-step" key={i}><span>{dot}</span><p>{text}</p></div>
    if (kind === 'diff') return <Diff key={i} lines={text} />
    if (kind === 'tests') return <div className="t-step tool" key={i}><span>{dot}</span><p>{text}<em>{elbow} {session.tests.pass === session.tests.total ? <b className="t-g">{session.tests.total} passed</b> : <><b className="t-g">{session.tests.pass} passed</b>, 1 running</>}</em></p></div>
    if (kind === 'ask') return <div className="t-step ask" key={i}><span>{dot}</span><p><b>{text}</b><em>{elbow} {extra} {session.state === 'waiting' && <b className="t-y">Waiting for your answer.</b>}</em></p></div>
    return <div className="t-step tool" key={i}><span>{dot}</span><p>{text}{extra && <em>{elbow} {extra}</em>}</p></div>
  })
}
export function tell(id, text) {
  if (!text.trim()) return
  // The first message names the session.
  const first = get().sessions[id].state === 'idle'
  patchSession(id, s => ({ log: [...s.log, ['you', text]], ...(first ? { state: 'working', title: text, line: 'Reading the project' } : {}) }))
  later(900, () => patchSession(id, s => ({ log: [...s.log, ['say', first ? 'On it. I’ll read the project first.' : s.state === 'waiting' ? 'Got it. I still need an answer about the command above.' : 'Got it. I’ll take that into account.']] })))
}
/** The approval, answered where it appears. The same choices as in Today. */
export function AskHere({ session }) {
  const { queue } = useStore()
  const [sure, setSure] = useState(false)
  const item = queue.find(q => q.kind === 'approval' && q.session === session.id && !q.done)
  if (!item) return null
  const it = APPROVALS[item.id]
  return (
    <div className="ask-here">
      <p>{it.risk && <Icon name="warning" size={15} />}{it.means}</p>
      <div className="actions">{sure
        ? <><Btn onClick={() => setSure(false)}>Go back</Btn><Btn kind="danger solid" onClick={() => answer(item.id, 'allow')}>{it.choices.find(c => c.sure).sure}</Btn></>
        : it.choices.map(c => <Btn key={c.id} kind={c.main ? 'primary' : c.danger ? 'danger' : ''} title={c.hint} onClick={() => c.sure ? setSure(true) : answer(item.id, c.id)}>{c.label}</Btn>)}</div>
    </div>
  )
}
export function AgentTerminal({ session, focus }) {
  const [text, setText] = useState('')
  const scroll = useRef(null)
  const field = useRef(null)
  useEffect(() => { if (scroll.current) scroll.current.scrollTop = scroll.current.scrollHeight }, [session.log.length, session.state])
  useEffect(() => { if (focus) field.current?.focus({ preventScroll: true }) }, [focus])
  return <>
    <div className="term agent-term" data-agent={session.agent} ref={scroll}>
      <AgentLog session={session} />
      {session.state === 'working' && <div className="t-busy"><Mark kind="working" />{session.line} {session.since < NOW && <span>({ago(NOW - session.since)})</span>}</div>}
    </div>
    <AskHere session={session} />
    <form className="t-reply" onSubmit={e => { e.preventDefault(); tell(session.id, text); setText('') }}>
      <span>{session.agent === 'codex' ? '›' : '>'}</span>
      <input ref={field} value={text} onChange={e => setText(e.target.value)} placeholder={`Message ${agentName(session.agent)}`} aria-label={`Message ${agentName(session.agent)}`} spellCheck={false} />
    </form>
  </>
}

function Pane({ id, only, focus }) {
  const s = useStore()
  const session = s.sessions[id]
  const shell = s.shells[id]
  const [title, icon] = session ? [agentName(session.agent), <Mark kind={session.state} />] : id === 'dev' ? ['npm run dev', <span className="live" />] : [`Terminal${shell && hostOf(shell) ? ` on ${hostOf(shell)}` : ''}`, <Icon name="terminal" size={14} />]
  const close = () => desk({ panes: s.desk.panes.filter(p => p !== id) })
  return (
    <section className="pane" data-waiting={session?.state === 'waiting' || undefined} data-lead={!!session || undefined} aria-label={title}>
      <header hidden={only && !!session && !s.desk.back}>
        {icon}<b>{title}</b>
        {session?.state === 'waiting' && <span className="needs">Needs you</span>}
        {id === 'dev' && <span className="pane-note">localhost:3000</span>}
        <span className="grow" />
        {!only && <IconBtn name="maximize" size={13} label="Fill the window" onClick={() => desk({ panes: [id], back: s.desk.panes })} />}
        {only && s.desk.back && <IconBtn name="split" size={14} label="Show all panes" onClick={() => desk({ panes: s.desk.back, back: null })} />}
        {!only && !session && <IconBtn name="close" size={14} label="Close pane" onClick={close} />}
      </header>
      {session ? <AgentTerminal session={session} focus={focus} /> : id === 'dev' ? <Dev /> : <Shell id={id} focus={focus} />}
    </section>
  )
}
const Dev = () => (
  <div className="term">
    {[[['d', '> vite']], [['g', '✓'], ' storefront is ready at ', ['c', 'http://localhost:3000']], [['d', '8:52:10'], ' GET /checkout ', ['g', '200'], ' 38 ms'], [['d', '9:03:44'], ' GET /exports ', ['g', '200'], ' 41 ms'], [['d', '9:03:51'], ' GET /exports/today.csv ', ['g', '200'], ' 212 ms']].map((line, i) => <Line key={i} line={line} />)}
  </div>
)

export function Changes({ session, where = 'desktop' }) {
  const s = useStore()
  const files = session.diff
  const item = s.queue.find(q => q.kind === 'review' && q.session === session.id && !q.done)
  const add = files.reduce((n, f) => n + f.add, 0)
  const cut = files.reduce((n, f) => n + f.cut, 0)
  if (!files.length) return <div className="empty"><p>{session.id === 'release' ? 'This session runs commands. It hasn’t changed any files.' : 'No files changed yet.'}</p></div>
  return (
    <div className="changes">
      <div className="changes-bar">
        <span>{plural(files.length, 'file')}, <b className="add">+{add}</b> <b className="cut">−{cut}</b></span>
        {session.tests && <span className="tests"><Mark kind={session.tests.pass === session.tests.total ? 'done' : 'working'} />{session.tests.pass} of {session.tests.total} tests pass</span>}
        <span className="grow" />
        {session.state === 'done' ? <span className="good"><Icon name="check" size={15} />Merged into main</span> : item ? <>
          <Btn onClick={() => where === 'phone' ? put(s => ({ phone: { ...s.phone, page: { kind: 'session', id: session.id } } })) : desk({ tab: 'chat' })}>Ask for a change</Btn>
          <Btn kind="primary" onClick={() => answer(item.id, 'merge')}>Merge</Btn>
        </> : session.state === 'waiting' ? <span className="fine">Answer the question first</span> : <span className="fine">Merge opens when the agent is done</span>}
      </div>
      {files.map(file => <section key={file.file} className="file"><header><code>{file.file}</code><small><b className="add">+{file.add}</b> <b className="cut">−{file.cut}</b></small></header><Diff lines={file.lines} />{file.more && <p className="more-lines">{file.more} more changed lines</p>}</section>)}
    </div>
  )
}

export function Chat({ session }) {
  const [text, setText] = useState('')
  const end = useRef(null)
  const steps = session.log.filter(r => r[0] === 'tool' || r[0] === 'diff' || r[0] === 'tests').length
  const [open, setOpen] = useState(false)
  useEffect(() => { end.current?.scrollIntoView({ block: 'nearest' }) }, [session.log.length])
  return (
    <div className="chat">
      <div className="chat-scroll">
        {session.log.map((row, i) => row[0] === 'you' ? <p className="bubble mine" key={i}>{row[1]}</p>
          : row[0] === 'say' ? <p className="bubble" key={i}>{row[1]}</p>
          : open && row[0] !== 'diff' ? <p className="step" key={i}><code>{row[1]}</code></p> : null)}
        {!!steps && <button type="button" className="steps" aria-expanded={open} onClick={() => setOpen(!open)}><Icon name={open ? 'down' : 'chevron'} size={14} />{open ? 'Hide the steps' : plural(steps, 'step')}</button>}
        {session.state === 'working' && <p className="now"><Mark kind="working" />{session.line}</p>}
        <AskHere session={session} />
        <div ref={end} />
      </div>
      <form className="ask-field" onSubmit={e => { e.preventDefault(); tell(session.id, text); setText('') }}>
        <input value={text} onChange={e => setText(e.target.value)} placeholder={`Message ${agentName(session.agent)}`} aria-label={`Message ${agentName(session.agent)}`} />
        <button type="submit" aria-label="Send" disabled={!text.trim()}><Icon name="send" size={16} /></button>
      </form>
    </div>
  )
}

function CarryOn({ session }) {
  const { devices } = useStore()
  const [open, setOpen] = useState(false)
  const box = useRef(null)
  useEffect(() => {
    if (!open) return
    const away = e => { if (!box.current?.contains(e.target)) setOpen(false) }
    addEventListener('pointerdown', away)
    return () => removeEventListener('pointerdown', away)
  }, [open])
  if (session.moving) return <span className="fine moving"><Mark kind="working" />Moving to {devices[session.moving].name}</span>
  return (
    <span className="menu-box" ref={box}>
      <Btn icon="move" aria-expanded={open} onClick={() => setOpen(!open)}>Continue on…</Btn>
      {open && (
        <div className="menu">
          <p>Togle pushes the branch, starts {agentName(session.agent)} there with a summary, and stops it here.</p>
          {Object.values(devices).filter(d => d.id !== session.device).map(d => <button type="button" key={d.id} onClick={() => { carryOn([session.id], d.id); setOpen(false) }}><Icon name={d.icon} /><span><b>{d.name}</b><small>{d.kind === 'server' ? 'Keeps going when this laptop sleeps' : d.here ? 'This computer' : 'Online'}</small></span></button>)}
        </div>
      )}
    </span>
  )
}

export function SessionView() {
  const s = useStore()
  const { id, tab, panes } = s.desk
  const session = s.sessions[id]
  // The new pane opens on the computer the session runs on.
  const split = () => desk({ panes: [...panes, session.device === 'laptop' && !panes.includes('shell') ? 'shell' : newShell(session.device)], tab: 'terminal' })
  return (
    <div className="session">
      {session && (
        <header className="session-head">
          <div>
            <h1>{session.title}</h1>
            <p><Mark kind={session.state} /><span className={session.state === 'waiting' ? 'wait' : ''}>{stateWord(session.state)}</span><i>·</i><Agent id={session.agent} />{agentName(session.agent)}<i>·</i><button type="button" className="link" onClick={() => openView('device', session.device)}>{s.devices[session.device].name}</button><i>·</i><code>{session.branch}</code></p>
          </div>
          <Segmented label="View" value={tab} onChange={value => desk({ tab: value })} options={[['terminal', 'Terminal'], ['chat', 'Chat'], ['changes', session.diff.length ? `Changes ${session.diff.length}` : 'Changes']]} />
          <CarryOn session={session} />
          <IconBtn name="split" label="Split the terminal" onClick={split} />
        </header>
      )}
      {tab === 'terminal' && <div className="panes" data-count={Math.min(panes.length, 4)} style={{ '--term-size': s.font + 'px', '--extra': panes.length - 1 }}>{panes.map((p, i) => <Pane key={p} id={p} only={panes.length === 1} focus={s.sessions[p] ? false : i === panes.length - 1 || panes.length === 1 || p === 'shell'} />)}</div>}
      {tab === 'chat' && session && <Chat session={session} />}
      {tab === 'changes' && session && <Changes session={session} />}
    </div>
  )
}
