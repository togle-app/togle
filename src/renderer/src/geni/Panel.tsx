import { Spaces, SpaceForm } from './Spaces'
import { Memory } from './Memory'
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { type GeniMessage, type GeniProposal, type GeniTodo, GENI_TEXT_LIMIT } from '@shared/geni'
import { otherNotices, shortcutItems, type GeniPage } from '@shared/geni-client'
import { progressRows } from '@shared/geni-logic'
import { proposalLabel } from '@shared/geni-review'
import { Icon } from '../Icon'
import { Markdown } from '../Markdown'
import { useGeni } from './desktop'
import { Copy, GeniMark, Heading, Links, ToolButton } from './Common'
import { Activity, AgentHome, AnswerTogether, DecisionReview, Decisions, Insight, SessionDetail, Sessions } from './Agents'
import { AgentCalls, Delegate, Profiles, Report, Usage, WorkerForm, Workers } from './Work'
import { Preferences, SkillForm, Skills } from './Preferences'
import { Calendars, EventForm, MeetingHome, Sources } from './Meetings'
import { FollowUpHome, LiveHome, Recordings, MeetingSources, SuggestedReply } from './Live'
import { NativeReview } from './Native'

function TodoReview({ change, epoch }: { change: GeniTodo; epoch: string }) {
  const { client, state, view, nav, setOpen } = useGeni()
  const [text, setText] = useState('text' in change ? change.text.replace(/\s+/g, ' ').slice(0, 1000) : '')
  const label = change.action === 'add' ? 'Add to-do' : change.action === 'edit' ? 'Edit to-do' : change.action === 'remove' ?
    'Remove to-do' : change.action === 'done' ? change.done ? 'Mark done' : 'Mark incomplete' : change.task ? 'Link session' : 'Unlink session'
  const current = 'ref' in change ? view!.todos.find(t => t.line === change.ref.line && t.text === change.ref.text) : undefined
  const stale = 'ref' in change && !current || epoch !== view!.epoch
  const apply = async () => {
    if (await client.change({ op: 'todo', change: 'text' in change ? { ...change, text: text.trim() } : change }, epoch)) client.home()
  }
  return <><Heading>{label}</Heading>
    {'ref' in change && <p>{change.ref.text}</p>}
    {change.action === 'link' && change.task && <Links ids={[change.task]} />}
    {'text' in change && <label>To-do<input value={text} maxLength={1000} onChange={e => setText(e.target.value)} /></label>}
    {stale || !view!.connection.tools ? <button onClick={() => { setOpen(false); nav.openTodo() }}>Open To-do</button> :
      <button className={'primary' + (change.action === 'remove' ? ' stop' : '')}
        disabled={state.busy || 'text' in change && !text.trim()} onClick={() => void apply()}>{label}</button>}
  </>
}

function ChatRow({ row }: { row: GeniMessage }) {
  const { client, openTask, view } = useGeni()
  const mine = row.role === 'user'
  const report = progressRows(row, view!.sessions)
  const [all, expand] = useState(false)
  const review = (p: GeniProposal) => {
    if (p.kind === 'open') {
      if (view!.sessions.some(s => s.id === p.id)) openTask(p.id)
      else client.error('That session is no longer available.')
    } else client.review(p, row.epoch)
  }
  return <article className={'g-message' + (mine ? ' mine' : '')}>
    {!mine && <div className="g-line"><b>Geni</b><Copy value={row.text} /></div>}
    {report ? <div className="g-progress">
      {report.rows.slice(0, all ? undefined : 4).map(({ session, detail, evidence }) =>
        <button key={session.id} aria-label={'Open session ' + session.title} title={detail} onClick={() => openTask(session.id)}>
          <span><b><i className="g-dot" data-state={session.online ? session.state : 'offline'} />{session.title}</b>
            <small>{detail}</small>
            {!!evidence && <span>{evidence}</span>}</span>
          <Icon name="corner" size={14} />
        </button>)}
      {report.rows.length > 4 && <button className="link" onClick={() => expand(!all)}>
        {all ? 'Show fewer' : 'Show ' + (report.rows.length - 4) + ' more'}</button>}
      {report.more && <div className="g-line"><small>{report.more}</small>
        <button className="link" onClick={() => client.showMatches(row)}>View all matches</button></div>}
    </div> : <>
      {mine ? <p className="g-body">{row.text}</p> : <div className="g-body g-response"><Markdown text={row.text} /></div>}
      {!!row.sources?.length && <Links ids={row.sources} />}
    </>}
    {!!row.proposals?.length && <div className="g-actions">{row.proposals.map((p, i) =>
      <button key={i} onClick={() => review(p)}>{proposalLabel(p)}<Icon name="chevron" size={12} /></button>)}</div>}
  </article>
}

function Conversation() {
  const { state } = useGeni()
  if (!state.messages.length && !state.pending) return null
  return <div className="g-thread" aria-label="Conversation">
    {state.messages.map(m => <ChatRow key={m.id} row={m} />)}
    {state.pending && <>
      <article className="g-message mine"><p className="g-body">{state.pending.text}</p></article>
      <article className="g-message"><div role="status" className="g-body g-response">{state.pending.answer ? <Markdown text={state.pending.answer} streaming /> : 'Reading context…'}</div></article>
    </>}
  </div>
}

function Composer() {
  const { state, open, client, attached, discard, setDialog } = useGeni()
  const field = useRef<HTMLTextAreaElement>(null)
  const [index, choose] = useState(0)
  const [forced, force] = useState(false)
  const [hidden, hide] = useState(false)
  const text = state.draft
  const live = state.mode === 'meeting' && !!state.live
  const after = state.mode === 'meeting' && !!state.after
  const image = live && attached ? attached.id : undefined
  const menu = !hidden && (forced || /^\/[^\s/]*$/.test(text)) && !state.pending
  const list = menu ? shortcutItems(state, text.startsWith('/') ? text : '') : []
  const active = Math.min(index, list.length - 1)
  const placeholder = image ? 'Ask about this screenshot…' : state.mode === 'agents' ? 'What needs your attention?' :
    live ? 'Ask about the discussion…' : after ? 'Ask about decisions and next steps…' : state.event ? 'Prepare for this meeting…' : 'Plan a meeting…'
  useLayoutEffect(() => {
    const area = field.current
    if (area && open) {
      area.style.height = '0px'
      area.style.height = Math.min(118, Math.max(38, area.scrollHeight)) + 'px'
    }
  }, [text, open])
  useEffect(() => {
    if (menu) document.getElementById('g-option-' + active)?.scrollIntoView({ block: 'nearest' })
  }, [active, menu])
  function submit(value = text) {
    hide(false)
    force(false)
    choose(0)
    if (!value.trim() || state.pending) return
    const request = client.run(value, image ? { image } : {})
    if (request && image) void request.then(reply => { if (reply) discard() })
    field.current?.focus()
  }
  function select(i: number) {
    if (!list[i]) return
    submit('/' + list[i].key)
  }
  return <div className="g-composer" onBlur={e => {
    if (!e.currentTarget.contains(e.relatedTarget)) { force(false); hide(true) }
  }}>
    {menu && <div className="g-menu" role="listbox" id="geni-skills" aria-label="Skills">
      {list.map((item, i) => <button id={'g-option-' + i} key={item.key} role="option" aria-selected={i === active}
        onMouseDown={e => e.preventDefault()} onClick={() => select(i)}>
        <b>/{item.key}</b><span>{item.name}</span><small>{item.description}</small></button>)}
      {!list.length && <button role="option" aria-selected={false} onClick={() => {
        client.setDraft('')
        client.push({ page: 'skill', name: text.slice(1) })
      }}>Create a skill for {text}</button>}
    </div>}
    {image && attached && <div className="g-attached g-line">
      <img src={attached.preview} alt="Screenshot ready to attach" /><b className="g-grow">{attached.screen}</b>
      <ToolButton icon="close" title="Remove screenshot" onClick={discard} />
    </div>}
    <textarea ref={field} rows={1} aria-label="Ask Geni a question" placeholder={placeholder}
      aria-controls={menu ? 'geni-skills' : undefined} aria-activedescendant={menu && active >= 0 ? 'g-option-' + active : undefined}
      value={text} maxLength={GENI_TEXT_LIMIT} onChange={e => {
        client.setDraft(e.target.value)
        choose(0); force(false); hide(false)
      }} onKeyDown={e => {
        if (e.nativeEvent.isComposing) return
        if (menu && e.key === 'Escape') { e.preventDefault(); hide(true); force(false); return }
        if (menu && list.length && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) {
          e.preventDefault()
          choose((active + (e.key === 'ArrowUp' ? -1 : 1) + list.length) % list.length)
        } else if (e.key === 'Enter' && !e.shiftKey) {
          e.preventDefault()
          if (menu && list.length) select(active)
          else submit()
        }
      }} />
    <div className="g-line">
      <ToolButton icon="slash" title="Skills" pressed={!!menu} onClick={() => {
        hide(!!menu); force(!menu); choose(0); field.current?.focus()
      }} />
      {live && !image && <ToolButton icon="camera" title="Attach a screenshot" onClick={() => setDialog('capture')} />}
      <small className="g-grow">{live || after ? 'Private · Only you' : state.view?.host}</small>
      {state.pending ? <ToolButton icon="stop" title="Stop answer" onClick={client.stop} /> :
        <button className="g-send" aria-label="Send to Geni" disabled={!text.trim()} onClick={() => submit()}><Icon name="arrowUp" /></button>}
    </div>
  </div>
}

function Offline() {
  const { status, state, view, client, settings } = useGeni()
  const unavailable = !view || state.offline
  if (unavailable) return <div className="g-welcome">
    <h3>{state.offline ? 'Can’t reach Geni' : 'Connecting…'}</h3>
    {state.offline && <button onClick={() => void client.refresh()}>Try again</button>}
  </div>
  if (view.setup?.locked || view.setup?.unreadable) return <div className="g-welcome">
    <GeniMark state="offline" />
    <h3>{view.setup.unreadable ? 'Workspace unavailable' : 'Reconnect this workspace'}</h3>
    <div className="g-actions">
      {!view.setup.unreadable && <button className="primary" onClick={() => settings('connections')}>Open AI settings</button>}
      {(!view.setup.unreadable || (view.spaces?.length ?? 0) > 1) &&
        <button onClick={() => client.push({ page: 'spaces' })}>Geni workspaces</button>}
    </div>
  </div>
  const paused = status === 'paused'
  return <div className="g-welcome">
    <GeniMark state={status} />
    <h3>{!view.enabled ? 'Geni is off' : paused ? 'Geni is paused' : 'Connect your AI'}</h3>
    <p>{paused ? 'Monitoring and scheduled calls are on hold. Your agents keep working. Missed calls won’t run on resume.' :
      !view.enabled ? 'Turn on Geni to follow agents and prepare for meetings.' :
      'Sign in with ChatGPT or choose an API connection to get help with your agents and meetings.'}</p>
    <button className="primary" disabled={state.busy} onClick={() => {
      if (!view.enabled) void client.change({ op: 'enable', enabled: true })
      else if (paused) void client.change({ op: 'pause', paused: false })
      else settings('ai')
    }}>{!view.enabled ? 'Turn on Geni' : paused ? 'Resume Geni' : 'Open AI settings'}</button>
  </div>
}

function Page({ page }: { page: GeniPage }) {
  const { view, state, status } = useGeni()
  if (!view || state.offline) return <Offline />
  const missing = <p className="g-sub">This item is no longer available. Go back to see the latest changes.</p>
  switch (page.page) {
    case 'home':
      if (status !== 'online') return <Offline />
      return <>
        {state.mode === 'agents' ? <AgentHome /> : state.live ? <LiveHome /> : state.after ? <FollowUpHome /> : <MeetingHome />}
        <Conversation />
      </>
    case 'spaces': return <Spaces />
    case 'space': return view.setup ? <SpaceForm id={page.id} /> : missing
    case 'memory': return <Memory initial={page.initial} edit={page.edit} />
    case 'settings': return <Preferences />
    case 'skills': return <Skills />
    case 'skill': {
      const skill = view.skills.find(s => s.id === page.id)
      return page.id && !skill ? missing : <SkillForm skill={skill} initial={page.name} draft={page.instructions} />
    }
    case 'sessions': return <Sessions />
    case 'pick': return <Sessions action={page.action} ids={page.ids} />
    case 'session': {
      const item = view.sessions.find(s => s.id === page.id)
      return item ? <SessionDetail session={item} /> : missing
    }
    case 'review': {
      const p = page.proposal
      if (p.kind === 'session') return <DecisionReview decision={p.decision} epoch={page.epoch} />
      if (p.kind === 'todo') return <TodoReview change={p.change} epoch={page.epoch} />
      if (p.kind === 'native') return <NativeReview proposal={p} epoch={page.epoch} />
      if (p.kind === 'open') return <Links ids={[p.id]} />
      return missing
    }
    case 'decisions': return <Decisions />
    case 'answers': return <AnswerTogether ids={page.ids} />
    case 'activity': return <Activity />
    case 'insight': {
      const item = view.insights.find(i => i.id === page.id)
      return item ? <Insight item={item} full /> : missing
    }
    case 'usage': return <Usage />
    case 'profiles': return <Profiles />
    case 'workers': return <Workers />
    case 'worker': {
      const item = view.workers.find(w => w.id === page.id)
      return item ? <WorkerForm worker={item} /> : missing
    }
    case 'delegate': return <Delegate initial={page.call} edit={page.edit} />
    case 'calls': return <AgentCalls />
    case 'report': {
      const run = view.runs.find(r => r.id === page.id)
      return run ? <Report run={run} /> : missing
    }
    case 'event': {
      const event = view.events.find(e => e.id === page.id)
      return page.id && !event ? missing : <EventForm initial={page.draft} event={event} />
    }
    case 'sources': {
      const event = view.events.find(e => e.id === page.id)
      return event ? <Sources event={event} /> : missing
    }
    case 'call-sources': return page.call === (state.live ?? state.after) ? <MeetingSources hint={page.hint} /> : missing
    case 'recordings': return <Recordings play={page.play} />
    case 'calendars': return <Calendars />
  }
}

export function Panel() {
  const { open, state, client, status, view, setOpen, auto } = useGeni()
  const current = view?.spaces?.find(s => s.current)
  const elsewhere = state.live ? 0 : otherNotices(view)
  const top = client.page
  const home = top.page === 'home'
  const inSettings = state.stack.some(p => p.page === 'settings')
  const display = state.offline ? 'offline' : status
  const pending = state.pending
  const scroller = useRef<HTMLDivElement>(null)
  const following = useRef(true)
  const lastThread = useRef('')
  const lastAnswer = useRef('')
  const thread = state.mode === 'agents' ? 'agents' : 'meeting/' + (state.live ?? state.after ?? state.event ?? '')
  const latest = state.messages.at(-1)?.id
  useLayoutEffect(() => {
    const box = scroller.current
    if (!box || !open) return
    if (lastThread.current !== thread || !home) { box.scrollTop = 0; following.current = true }
    if (home && (pending || lastAnswer.current) && following.current) {
      const answer = box.querySelector('.g-thread > .g-message:last-child')
      const top = answer && answer.getBoundingClientRect().top - box.getBoundingClientRect().top + box.scrollTop
      // Start long reports at the waiting sessions, with the question still visible.
      box.scrollTop = !pending && top ? Math.max(0, top - 65) : box.scrollHeight
    }
    lastThread.current = thread
    lastAnswer.current = pending?.id || ''
  }, [thread, top, latest, pending, open, home])
  useEffect(() => { if (pending) following.current = true }, [pending?.id])
  return <aside className="g-panel" aria-label="Ask Geni" hidden={!open} id="geni-panel" onKeyDown={e => {
    if (e.key !== 'Escape' || e.defaultPrevented || e.nativeEvent.isComposing) return
    e.preventDefault()
    if (home) setOpen(false)
    else client.back()
  }}>
    <header className="g-head">
      {!home && <ToolButton title="Back" icon="back" onClick={client.back} />}
      <GeniMark state={display} /><span className="g-grow"><b>Geni</b><small>{display === 'paused' ? 'Paused' :
        display === 'online' ? 'Online' : 'Offline'}</small></span>
      {current && <button className="g-space-name" title={'Switch workspace · ' + current.name}
        onClick={() => client.push({ page: 'spaces' })}><span>{current.name}</span>
        {elsewhere > 0 && <b className="g-count" aria-label={elsewhere + ' to review in other workspaces'}>{elsewhere > 9 ? '9+' : elsewhere}</b>}
        <Icon name="chevron" size={12} /></button>}
      {view?.enabled && !view.setup?.locked && !view.setup?.unreadable && <ToolButton icon={view.paused ? 'play' : 'pause'} title={view.paused ? 'Resume Geni' : 'Pause Geni'}
        onClick={() => void client.change({ op: 'pause', paused: !view.paused })} />}
      <ToolButton title="Geni settings" icon="wrench" pressed={inSettings} onClick={client.settings} disabled={!view} />
      <ToolButton title="Close Geni" icon="close" onClick={() => setOpen(false)} />
    </header>
    {home && <div className="g-modes g-segments" role="group" aria-label="Geni mode">
      <button aria-pressed={state.mode === 'agents'} onClick={() => client.mode('agents')}><Icon name="agents" />Manage agents</button>
      <button aria-pressed={state.mode === 'meeting'} onClick={() => client.mode('meeting')}><Icon name="mic" />Meeting help
        {!!state.live && <span className="g-dot" />}</button>
    </div>}
    {open && home && display === 'online' && auto && state.live && state.mode === 'meeting' && <SuggestedReply />}
    <div className="g-scroll" ref={scroller} onScroll={e => {
      const el = e.currentTarget
      following.current = el.scrollHeight - el.clientHeight - el.scrollTop < 64
    }}>
      {view?.note && <p className="g-note">{view.note}</p>}
      {state.stack.map((page, i) => {
        const shown = i === state.stack.length - 1
        if (!shown && !['event', 'delegate', 'worker', 'skill', 'calendars'].includes(page.page)) return null
        return <div key={i + '/' + page.page + ('id' in page ? page.id ?? '' : '')} className="g-page" hidden={!shown}><Page page={page} /></div>
      })}
    </div>
    {(state.error || state.notice) && <div className="g-flash g-line" role={state.error ? 'alert' : 'status'} data-error={!!state.error}>
      <span className="g-grow">{state.error || state.notice}</span>
      <ToolButton title="Dismiss notice" icon="close" onClick={() => client.error()} />
    </div>}
    {home && display === 'online' && <Composer key={thread} />}
  </aside>
}
