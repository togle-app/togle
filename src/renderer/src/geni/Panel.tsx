import { Team } from './Team'
import { Spaces, SpaceForm } from './Spaces'
import { Memory } from './Memory'
import { GoalEditor } from './Goal'
import { Checks, Models } from './ChatActions'
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { type GeniMessage, type GeniProposal, type GeniTodo, GENI_TEXT_LIMIT } from '@shared/geni'
import { otherNotices, shortcutItems, type GeniPage } from '@shared/geni-client'
import { ASSISTANT_ROLE, assistantName, workModel } from '@shared/geni-presence'
import { progressRows } from '@shared/geni-logic'
import { proposalLabel } from '@shared/geni-review'
import { places } from '@shared/geni-navigation'
import { Icon } from '../Icon'
import { Markdown } from '../Markdown'
import { useGeni } from './desktop'
import { Copy, GeniMark, Heading, Links, ToolButton } from './Common'
import { Activity, AgentHome, AnswerTogether, DecisionReview, Decisions, Insight, LatestUpdates, SessionDetail, Sessions } from './Agents'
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
  const readOnly = !!view?.paused
  const report = !readOnly && progressRows(row, view!.sessions)
  const [all, expand] = useState(false)
  const review = (p: GeniProposal) => {
    if (p.kind === 'open') {
      if (view!.sessions.some(s => s.id === p.id)) openTask(p.id)
      else client.error('That session is no longer available.')
    } else client.review(p, row.epoch)
  }
  return <article className={'g-message' + (mine ? ' mine' : '')}>
    {!mine && <div className="g-line"><b>{row.author || 'Geni'}</b>
      {row.work && <small className="g-grow" title={row.work.connection}>{workModel(row.work)}</small>}<Copy value={row.text} /></div>}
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
      {!readOnly && !!row.sources?.length && <Links ids={row.sources} />}
    </>}
    {!readOnly && row.place && <button className="link" onClick={() => client.show(row.place!)}>
      Open {places[row.place]} <Icon name="geniExternal" size={13} /></button>}
    {!readOnly && (!row.goalId || row.goalId === view?.goal?.id) && !!row.proposals?.length &&
      <div className="g-actions">{row.proposals.map((p, i) => {
        const target = row.goalId && p.kind === 'session' && view?.sessions.find(s => s.id === p.decision.id)
        return <button key={i} onClick={() => review(p)}>{target ? 'Review · ' + target.title : proposalLabel(p)}<Icon name="chevron" size={12} /></button>
      })}</div>}
  </article>
}

function Conversation() {
  const { state } = useGeni()
  if (!state.messages.length && !state.pending) return null
  return <div className="g-thread" aria-label="Conversation">
    {state.messages.map(m => <ChatRow key={m.id} row={m} />)}
    {state.pending && <>
      <article className="g-message mine"><p className="g-body">{state.pending.text}</p></article>
      {state.pending.answer && <article className="g-message"><div role="status" className="g-body g-response">
        <Markdown text={state.pending.answer} streaming />
      </div></article>}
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
  const placeholder = image ? 'Ask about this screenshot…' : state.mode === 'agents' ? 'Ask ' + assistantName(state.view) + ' or type / for skills' :
    live ? 'Ask about the discussion…' : after ? 'Ask about decisions and next steps…' : state.event ? 'Prepare for this meeting…' : 'Ask ' + assistantName(state.view) + ' or type / for skills'
  useLayoutEffect(() => {
    const area = field.current
    if (area && open) {
      area.style.height = '0px'
      area.style.height = Math.min(118, Math.max(30, area.scrollHeight)) + 'px'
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
    <div className="g-compose-line">
      <ToolButton icon="slash" title="Skills" pressed={!!menu} onClick={() => {
        hide(!!menu); force(!menu); choose(0); field.current?.focus()
      }} />
      <textarea ref={field} rows={1} aria-label={'Ask ' + assistantName(state.view) + ' a question'} placeholder={placeholder}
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
      {live && !image && <ToolButton icon="camera" title="Attach a screenshot" onClick={() => setDialog('capture')} />}
      {state.pending ? <ToolButton icon="stop" title="Stop answer" onClick={client.stop} /> :
        <button className="g-send" aria-label={'Send to ' + assistantName(state.view)} disabled={!text.trim()} onClick={() => submit()}><Icon name="arrowUp" /></button>}
    </div>
    {(live || after) && <small className="g-private">Private · Only you</small>}
  </div>
}

function Offline() {
  const { status, state, view, client, settings, setOpen } = useGeni()
  const unavailable = !view || state.offline
  if (unavailable) return <div className="g-welcome">
    <h3>{state.offline ? 'Can’t reach ' + assistantName(view) : 'Connecting…'}</h3>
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
  const name = assistantName(view)
  if (status === 'paused') {
    const meeting = state.mode === 'meeting'
    const current = meeting && view.events.find(e => e.id === state.event)
    const saved = view.events.filter(e => e.hasChat)
    return <>
      {state.live && <p className="g-sub">Notes continue. Replies and screen monitoring are paused. Choose a screen again after you resume.</p>}
      {!meeting && view.goal && <p className="g-sub">Goal on hold · {view.goal.title}</p>}
      <div className="g-line"><b>Chat history</b><small>Read only</small></div>
      {meeting && !state.live && !state.after && !!saved.length && <select aria-label="Meeting chat"
        value={current ? current.id : ''} onChange={e => client.meeting(e.target.value || undefined)}>
        <option value="">General meeting chat</option>
        {saved.map(e => <option key={e.id} value={e.id}>{e.title}</option>)}
      </select>}
      {!state.messages.length && <p className="g-sub">{meeting && (state.live || state.after)
        ? 'Private call messages are not saved in chat history.' : 'No saved messages in this conversation.'}</p>}
      <Conversation />
      <button className="link" onClick={() => setOpen(false)}>Continue in Togle <Icon name="arrowRight" /></button>
    </>
  }
  return <div className="g-welcome">
    <GeniMark state={status} />
    <h3>{!view.enabled ? name + ' is off' : 'Connect your AI'}</h3>
    <p>{!view.enabled ? 'Turn on ' + name + ' to follow agents and prepare for meetings.' :
      'Sign in with ChatGPT or choose an API connection to get help with your agents and meetings.'}</p>
    <button className="primary" disabled={state.busy} onClick={() => {
      if (!view.enabled) void client.change({ op: 'enable', enabled: true })
      else settings('ai')
    }}>{!view.enabled ? 'Turn on ' + name : 'Open AI settings'}</button>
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
    case 'team': return view.team && status === 'online' ? <Team role={page.role} initialProfile={page.profile} /> : <Offline />
    case 'models': return <Models />
    case 'checks': return view.checks ? <Checks initial={page.frequency} /> : missing
    case 'goal': return status === 'online' ? <GoalEditor initial={page.initial} /> : <Offline />
    case 'space': return view.setup ? <SpaceForm id={page.id} /> : missing
    case 'memory': return <Memory initial={page.initial} edit={page.edit} />
    case 'settings': return <Preferences />
    case 'skills': return <Skills />
    case 'skill': {
      const skill = view.skills.find(s => s.id === page.id)
      return page.id && !skill ? missing : <SkillForm skill={skill} initial={page.name} draft={page.instructions} />
    }
    case 'updates': return status === 'online' ? <LatestUpdates /> : <Offline />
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
  const { open, state, client, status, view, setOpen, auto, now } = useGeni()
  const current = view?.spaces?.find(s => s.current)
  const elsewhere = state.live ? 0 : otherNotices(view)
  const top = client.page
  const home = top.page === 'home'
  const inSettings = state.stack.some(p => p.page === 'settings')
  const display = state.offline ? 'offline' : status
  const name = assistantName(view)
  const paused = view?.paused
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
    if (home && paused && latest && (lastThread.current !== thread || following.current)) box.scrollTop = box.scrollHeight
    if (home && !paused && (pending || lastAnswer.current) && following.current) {
      const answer = box.querySelector('.g-thread > .g-message:last-child')
      const top = answer && answer.getBoundingClientRect().top - box.getBoundingClientRect().top + box.scrollTop
      // Start long reports at the waiting sessions, with the question still visible.
      box.scrollTop = !pending && top ? Math.max(0, top - 65) : box.scrollHeight
    }
    lastThread.current = thread
    lastAnswer.current = pending?.id || ''
  }, [thread, top, latest, pending, open, home, paused])
  useEffect(() => { if (pending) following.current = true }, [pending?.id])
  const working = display === 'online' && (!!now?.active.length || !!pending)
  const activity = now && (home || working && top.page !== 'activity') && view?.enabled && !view.setup?.locked && !view.setup?.unreadable &&
    <div className="g-status-line" data-busy={working}>
      <button type="button" className="g-now" aria-label="Activity" title={now.headline + ' · ' + now.caption + ' · View activity and models'}
        onClick={() => client.push({ page: 'activity' })}>
        {paused ? <i className="g-pause-mark"><Icon name="geniPause" size={14} /></i> : <i className="g-now-dot" />}
        <span className="g-grow" role="status"><b>{pending && !now.active.length ? 'Waiting for a response…' : now.headline}</b>
          <small>{pending && !now.active.length ? now.context : now.caption}</small></span>
        Activity<Icon name="chevron" size={12} />
      </button>
    </div>
  return <aside className="g-panel" aria-label={'Ask ' + name} hidden={!open} id="geni-panel" onKeyDown={e => {
    if (e.key !== 'Escape' || e.defaultPrevented || e.nativeEvent.isComposing) return
    e.preventDefault()
    if (home) setOpen(false)
    else client.back()
  }}>
    <header className="g-head">
      <GeniMark state={display} />
      <div className="g-identity g-grow">
        <b title={name + ' · ' + ASSISTANT_ROLE}>Ask {name}</b>
        {now && view ? <small title={[...new Set([view.host, now.connection, now.model])].filter(Boolean).join(' · ')}>
          <span className="g-host">{view.host}</span> · {display === 'online' && view.connection.chatModel !== undefined ?
            <button className="link g-model" aria-label="Choose chat model" onClick={() => client.show('models')}>
              <span>{now.model || now.connection}</span><Icon name="chevron" size={11} />
            </button> : now.model || now.connection}</small> :
          <small>{state.offline ? 'Offline' : 'Connecting…'}</small>}
      </div>
      {view?.enabled && !view.setup?.locked && !view.setup?.unreadable &&
        <button className="g-pause" data-paused={paused} disabled={state.offline} aria-label={(paused ? 'Resume ' : 'Pause ') + name}
          onClick={() => void client.change({ op: 'pause', paused: !paused }, undefined, true)}>
          <Icon name={paused ? 'play' : 'geniPause'} size={15} /><span>{paused ? 'Resume' : 'Pause'}</span>
        </button>}
      <ToolButton title="Geni settings" icon="wrench" pressed={inSettings} onClick={client.settings} disabled={!view} />
      <ToolButton title={'Close ' + name} icon="close" onClick={() => setOpen(false)} />
    </header>
    {current && home && <div className="g-space-line">
      <button className="g-space-name" title={'Switch workspace · ' + current.name}
        onClick={() => client.push({ page: 'spaces' })}><span>{current.name}</span>
        {elsewhere > 0 && <b className="g-count" aria-label={elsewhere + ' to review in other workspaces'}>{elsewhere > 9 ? '9+' : elsewhere}</b>}
        <Icon name="chevron" size={12} /></button>
    </div>}
    {display !== 'offline' && <div className="g-modes g-segments" role="group" aria-label="Geni mode">
      <button aria-pressed={state.mode === 'agents'} onClick={() => client.mode('agents')}><Icon name="geniList" size={16} />Manage agents</button>
      <button aria-pressed={state.mode === 'meeting'} onClick={() => client.mode('meeting')}><Icon name="geniWave" size={16} />Meeting help
        {!!state.live && <span className="g-dot" />}</button>
    </div>}
    {activity}
    {open && home && display === 'online' && auto && state.live && state.mode === 'meeting' && <SuggestedReply />}
    <div className="g-scroll" ref={scroller} onScroll={e => {
      const el = e.currentTarget
      following.current = el.scrollHeight - el.clientHeight - el.scrollTop < 64
    }}>
      {!home && top.page !== 'settings' && <button className="link g-back" onClick={client.back}><Icon name="back" />Back</button>}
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
    {(home || top.page === 'updates') && display === 'online' && <Composer key={thread} />}
  </aside>
}
