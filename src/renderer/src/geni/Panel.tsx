import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { type GeniMessage, type GeniProposal, GENI_TEXT_LIMIT } from '@shared/geni'
import { shortcutItems } from '@shared/geni-client'
import { assistantName, workModel } from '@shared/geni-presence'
import { progressRows } from '@shared/geni-logic'
import { proposalLabel } from '@shared/geni-review'
import { places } from '@shared/geni-navigation'
import { calendarLabel, clock } from '@shared/calendar'
import { meetingSources, sourceCount, type MeetingSource } from '@shared/meeting-sources'
import { SourcesSheet } from '../MeetingSources'
import { Sheet } from '../Calendar'
import { serviceReport } from '@shared/geni-team'
import { Icon } from '../Icon'
import { greeting } from '@shared/work'
import { useAccounts, useKeyConnectionsRead } from '../Accounts'
import { Markdown } from '../Markdown'
import { useGeni } from './desktop'
import { Copy, GeniMark, Links, ToolButton } from './Common'
import { SuggestedReply } from './Live'

function ChatRow({ row }: { row: GeniMessage }) {
  const { client, openTask, view, state, nav } = useGeni()
  const mine = row.role === 'user'
  const readOnly = !!view?.paused
  const service = !readOnly && serviceReport(row.serviceRun, view!)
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
      <small className="g-grow" title={row.work?.connection}>{row.work && row.work.kind !== 'local' && workModel(row.work)}</small><Copy value={row.text} /></div>}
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
    {!readOnly && row.checked && state.live && state.mode === 'meeting' && <div className="g-actions">
      {state.acceptedChecks?.includes(row.id) && client.callSources()?.some(t => t.id === row.checked?.id && t.version === row.checked.version)
        ? <small>Included in Geni’s answers</small>
        : <button type="button" className="small" disabled={!!state.pending} onClick={() => client.includeAnswer(row)}>Use with Geni</button>}
    </div>}
    {service && <p className="g-body" aria-live="polite">{service}</p>}
    {!readOnly && row.calendar && view && <div className="chat-agenda">
      {row.calendar.items?.map(id => {
        const event = view.events.find(e => e.id === id)
        return event && <button className="chat-event" key={id} onClick={() => client.openCalendar({mode:'meeting',event:id})}>
          <time>{event.start && clock(event.start,view.zone)}</time>
          <span><b>{event.title}</b><small>{calendarLabel(event.calendar,view)}</small></span><Icon name="chevron" size={12}/>
        </button>
      })}
      <button type="button" className="link" onClick={() => client.openCalendar(row.calendar!.route)}>{row.calendar.label}</button>
    </div>}
    {!readOnly && row.confirmSchedule && state.messages.at(-1)?.id === row.id && !state.pending &&
      <div className="g-actions">
        <button type="button" className="primary small" onClick={() => void client.answerSchedule(row,true)}>{row.confirmSchedule}</button>
        <button type="button" className="small" onClick={() => void client.answerSchedule(row,false)}>Cancel</button>
      </div>}
    {!readOnly && row.serviceRun && (() => {
      const run = view?.runs.find(r => r.id === row.serviceRun)
      const member = view?.team?.find(m => m.id === run?.teamId)
      if (!member || !run || run.stale) return null
      return <button type="button" className="link" onClick={() => {
        client.home()
        nav.follow({page:'inbox',member:member.id,thread:run.findings?.find(f => f.thread)?.thread})
      }}>Chat with {member.role} agent</button>
    })()}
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

/** This question goes to one agent. Keep it separate from the private draft,
 * screenshots and transcript, even if the user opens and cancels the picker. */
function MeetingActions({live}: {live:boolean}) {
  const { view, client, state, open } = useGeni()
  const [sheet,setSheet] = useState<'sources' | 'check'>()
  const [recipient,pick] = useState<MeetingSource>()
  const [text,type] = useState('')
  const event = view?.events.find(e => e.id === state.event)
  const count = client.callSources()?.length ?? 0
  const busy = !!state.pending
  const close = () => {setSheet(undefined); pick(undefined); type('')}
  useEffect(() => {if (!open) close()},[open])
  const current = recipient && view && meetingSources(view,event).find(s =>
    s.id === recipient.id && s.version === recipient.version && s.canAsk)
  const submit = () => {
    if (!live || !current || busy || !text.trim()) return
    const request = client.ask(text, {checkAgent:{id:current.id,version:current.version}})
    close()
    void request
  }
  return <div className="g-meeting-actions">
    <button type="button" disabled={busy} onClick={()=>setSheet('sources')}>
      <Icon name="paperclip" size={13}/>{count ? sourceCount(count) : 'Add sources'}</button>
    {live && <button type="button" disabled={busy} onClick={()=>setSheet('check')}>Check with an agent</button>}
    {sheet && <SourcesSheet live row={event} done={close} close={close} checkWith={sheet==='check' ? item => {
      setSheet(undefined); pick(item)
    } : undefined}/>}
    {live && recipient && <Sheet className="agent-question" title={'Ask '+recipient.title} close={close}>
      <form onSubmit={e=>{e.preventDefault();submit()}}>
        <small>{recipient.detail}</small>
        <textarea autoFocus rows={4} aria-label="Question for agent" maxLength={2000} value={text}
          placeholder="What do you want to check?" onChange={e=>type(e.target.value)}/>
        <p>Only this question goes to the agent. It will appear in that agent’s chat.</p>
        {!current && <p role="alert">The agent changed or is busy. Choose an available agent again.</p>}
        <footer><button type="button" onClick={close}>Cancel</button>
          <button type="submit" className="primary" disabled={!current || busy || !text.trim()}>Send question</button></footer>
      </form>
    </Sheet>}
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
  useEffect(() => {
    if (open) field.current?.focus({preventScroll:true})
  },[open])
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
    {(live || after) && <MeetingActions live={live} />}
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

/** A missing AI connection is a local chat message. Never ask the model, or
 * treat an unfinished or failed connection check as an empty account list. */
function ConnectAI() {
  const {open,client,view,nav} = useGeni()
  const accounts = useAccounts()
  const keys = useKeyConnectionsRead()
  const ready = accounts.read && keys.read
  const failed = !!(accounts.error || keys.error)
  const expired = !!view?.connection.expired
  const usable = accounts.accounts.some(a => a.signedIn) || keys.connections.some(c => c.hasKey || c.kind === 'local')
  const active = accounts.accounts.find(a => a.id === view?.setup?.source) || accounts.accounts.find(a => a.id === 'chatgpt-default')
  const signing = active?.pending || active?.signingIn
  const button = useRef<HTMLButtonElement>(null)
  const label = !ready ? '' : failed ? 'Try again' : nav.guided ? '' : expired ? 'Reconnect ChatGPT' :
    signing ? 'Finish signing in' : usable || view?.setup?.locked ? 'Review connections' : 'Set up AI'
  useEffect(() => {
    if (open && label) button.current?.focus({preventScroll:true})
  },[open,label])
  return <article className="g-message g-start">
    <b>{assistantName(view)}</b>
    <p className="g-body" role="status">{!ready ? 'Checking your AI connections…' :
      failed ? 'I couldn’t check your AI connections. Try again to see which accounts are available.' :
      signing ? 'Finish signing in with ChatGPT in your browser.' :
      nav.guided ? active?.error && !expired ? 'I couldn’t verify the connection. Try again in Accounts or choose another option.' :
        'Choose ChatGPT or an API key in Accounts. I’ll bring you back here when you’re connected.' :
      expired ? 'Your ChatGPT sign-in expired. Sign in again to continue our conversation.' :
      view?.setup?.locked ? 'Reconnect the original AI account for this workspace.' :
      usable ? 'Choose a working AI connection for this workspace in Accounts.' :
      'To get started, connect your ChatGPT account or add an API key.'}</p>
    {label && <div className="g-actions">
      <button type="button" className="primary" ref={button} onClick={() => {
        if (failed) { accounts.refresh(); keys.refresh(); void client.refresh(); return }
        nav.connectAI(usable || !!view?.setup?.locked)
      }}>{label}<Icon name="arrowRight" size={15}/></button>
      {view?.setup?.locked && <button type="button" onClick={() => client.push({page:'spaces'})}>Geni workspaces</button>}
    </div>}
  </article>
}

function Offline() {
  const { status, state, view, client, setOpen } = useGeni()
  const unavailable = !view || state.offline
  if (unavailable) return <div className="g-welcome">
    <h3>{state.offline ? 'Can’t reach ' + assistantName(view) : 'Connecting…'}</h3>
    {state.offline && <button onClick={() => void client.refresh()}>Try again</button>}
  </div>
  if (view.setup?.unreadable) return <div className="g-message">
    <b>Workspace unavailable</b>
    <p className="g-body">Togle couldn’t read this workspace. Check your system keychain and try again.</p>
    <div className="g-actions">
      <button onClick={() => void client.refresh()}>Try again</button>
      {(view.spaces?.length ?? 0) > 1 && <button onClick={() => client.push({ page: 'spaces' })}>Geni workspaces</button>}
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
      <p>{name} is paused</p>
      <button className="link" onClick={() => client.mode(meeting ? 'agents' : 'meeting')}>{meeting ? 'General history' : 'Meeting history'}</button>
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
  if (!view.enabled) return <article className="g-message">
    <b>{name} is off</b><p className="g-body">Turn on {name} to follow agents and prepare for meetings.</p>
    <button className="primary" disabled={state.busy} onClick={() => void client.change({op:'enable',enabled:true})}>Turn on {name}</button>
  </article>
  return <ConnectAI/>
}

export function Panel() {
  const { open, state, client, status, view, setOpen, auto, now, nav } = useGeni()
  const name = assistantName(view)
  const display = state.offline ? 'offline' : status
  const scroller = useRef<HTMLDivElement>(null)
  const following = useRef(true)
  const thread = state.mode === 'agents' ? 'agents' : 'meeting/' + (state.live ?? state.after ?? state.event ?? '')
  const last = state.messages.at(-1)
  const report = view?.runs.find(r => r.id === last?.serviceRun)
  useLayoutEffect(() => { following.current = true }, [thread, open, state.pending?.id])
  useLayoutEffect(() => {
    const box = scroller.current
    if (box && open && following.current) box.scrollTop = box.scrollHeight
  }, [thread, last?.id, state.pending, report?.status, open])
  const current = view?.spaces?.find(s => s.current)
  const context = state.mode === 'meeting' ? state.live ? 'Live meeting' : state.after ? 'Meeting notes' : 'Meetings' : current?.name
  return <aside className="g-panel" aria-label={'Ask ' + name} hidden={!open} id="geni-panel" onKeyDown={e => {
    if (!nav.guided && e.key === 'Escape' && !e.defaultPrevented && !e.nativeEvent.isComposing) { e.preventDefault(); setOpen(false) }
  }}>
    <header className="g-head">
      <GeniMark state={display} />
      <div className="g-identity g-grow">
        <b>Ask {name}</b>
        <small>{[context,view?.host,now?.model].filter(Boolean).join(' · ')}</small>
      </div>
      {state.mode === 'meeting' && <button className="link" onClick={() => client.mode('agents')}>General chat</button>}
      <ToolButton title={'Close ' + name} icon="close" onClick={() => setOpen(false)} />
    </header>
    <div className="g-scroll" ref={scroller} onScroll={e => {
      const el = e.currentTarget
      following.current = el.scrollHeight - el.clientHeight - el.scrollTop < 64
    }}>
      {view?.note && <p className="g-note">{view.note}</p>}
      {display !== 'online' ? <Offline /> : <>
        {state.mode === 'meeting' && state.live && !state.messages.length && !state.pending && <div className="g-actions">
          <button onClick={() => void client.run('/reply')}>What should I say?</button>
          <button onClick={() => void client.run('/recap')}>Catch me up</button>
        </div>}
        {!state.messages.length && !state.pending && !state.live && <p className="g-chat-greeting">{state.mode === 'meeting'
          ? 'What would you like to know about this meeting?'
          : greeting(view)}</p>}
        <Conversation />
        {state.pending && !state.pending.answer && <small role="status">{now?.active.length ? [now.headline,now.caption].join(' · ') : 'Working…'}</small>}
        {open && auto && state.live && state.mode === 'meeting' && <SuggestedReply />}
      </>}
    </div>
    {(state.error || state.notice) && <div className="g-flash g-line" role={state.error ? 'alert' : 'status'} data-error={!!state.error}>
      <span className="g-grow">{state.error || state.notice}</span>
      <ToolButton title="Dismiss notice" icon="close" onClick={() => client.error()} />
    </div>}
    {display === 'online' && <Composer key={thread} />}
    {display === 'paused' && <button aria-label={'Resume ' + name} onClick={() => void client.change({op:'pause',paused:false})}>Resume {name}</button>}
  </aside>
}
