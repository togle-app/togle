import { useState, useEffect, useRef, useSyncExternalStore } from 'react'
import { needsYou } from '@shared/runner'
import { teamRoles, teamSkills } from '@shared/geni-team'
import { ChatWith, openDiscussion } from './LinkedWork'
import { requestedChats, reviewForReport } from './fixtures/reviews.mjs'
import { accountReply, profileReply } from './fixtures/account-chat.js'
import { meetingForReport, stageOf } from './fixtures/meetings.mjs'
import { calendarIntent } from './fixtures/agenda'
import { CalendarActions } from './Calendar'
import { scheduleDraft } from './fixtures/schedule-chat'
import { NoticeList } from '@app/geni/NoticeList'
import { connected, describeDecision, pendingNotices } from './fixtures/geni.js'
import './chat.css'

const preview = window.parent.preview
const skills = [['/team','Set up a team'],['/schedule-agent','Schedule a job'],['/meetings','Prepare for a meeting']]
export function usePreview() {
  return useSyncExternalStore(preview.subscribe,preview.get)
}
function Icon({name}) {
  const path = {close:'M6 6l12 12M6 18 18 6', up:'M12 19V5M5 12l7-7 7 7', slash:'M15 4 9 20',right:'M4 12h16m-6-6 6 6-6 6'}[name]
  return <svg aria-hidden="true" viewBox="0 0 24 24"><path d={path}/></svg>
}

export function Chat(props) {
  const status = usePreview()
  // Each starting point has its own chat and unsent draft.
  return <Conversation key={status.accountCase || 'default'} status={status} {...props}/>
}
function Conversation({status, open, phone=false, close, navigate, mark, tasks, place}) {
  const [mac, switchHost] = useState(false)
  const [messages, remember] = useState([])
  const [draft, setDraft] = useState('')
  const [menu, setMenu] = useState(false)
  const log = useRef(null)
  const input = useRef(null)
  const {guided, pending, failed} = status
  const provider = mac?'chatgpt':status.connection
  const ready = connected(provider)
  const expired = provider==='expired'
  const model = provider==='api'?'API key':'ChatGPT'
  const matches = skills.filter(([key])=>!draft.startsWith('/') || key.startsWith(draft.toLowerCase()))
  function selectHost(other) {
    switchHost(other)
    remember([])
    setDraft('')
    setMenu(false)
  }
  useEffect(()=>{
    if (!open || !log.current) return
    log.current.scrollTop=log.current.scrollHeight
  },[messages,provider,guided,pending,open])
  useEffect(()=>{
    if (!ready) setMenu(false)
    if (!open || (guided && !phone)) return
    if (!phone && ready) input.current?.focus({preventScroll:true})
    else if (!phone) log.current?.querySelector('button')?.focus({preventScroll:true})
  },[open,ready,guided,phone])

  // Only the selected desktop's sample sessions can inform the opening.
  const accountDemo = status.accountCase && !mac
  const waiting = mac || accountDemo ? undefined : tasks?.filter(needsYou)
  const offerReview = place!=='meetings' && !!waiting?.length
  const notices=ready && offerReview ? pendingNotices(waiting) : []
  const version=JSON.stringify(notices.map(row=>row.id))
  useEffect(()=>{
    if (open && ready && waiting && place!=='meetings' && version!==JSON.stringify(status.readNotices ?? []))
      preview.readNotices(JSON.parse(version))
  },[open,ready,place,version])
  function notice() {
    if (provider==='offline') return ['I can’t reach Work laptop. Check the connection and try again.','Try again',preview.retry]
    if (ready) {
      if (accountDemo) return ['What can I help with first? I can check email or help you prepare for a meeting.',
        'Check my email',()=>send('Check my email')]
      if (place==='meetings') return ['I can check your calendar, find a time or help you prepare for a meeting.']
      if (offerReview) {
        if (waiting.length===1) return ['One session needs your input. Want to review it, or start with something else?']
        return [waiting.length+' sessions need your input. Want to review them, or start with something else?']
      }
      return ['What would you like help with first? I can help you start a task or catch up on missed messages.']
    }
    if (phone) return [expired ? 'Sign in again on Work laptop in Settings → Accounts. I’ll be ready here when you’re connected.' :
      'Open Ask Geni on Work laptop and choose Set up AI. You can also switch to Office Mac, which is already connected.',
      'Use Office Mac',()=>selectHost(true)]
    if (guided) return [pending?'Checking the connection…':failed?'I couldn’t verify the connection. Try again in Accounts or choose another option.':
      'Choose ChatGPT or an API key in Accounts. I’ll bring you back here when you’re connected.']
    return expired ? ['Your ChatGPT sign-in expired. Sign in again to continue our conversation.','Reconnect ChatGPT',preview.setup] :
      ['To get started, connect your ChatGPT account or add an API key.','Set up AI',preview.setup]
  }
  const [text,label,action]=notice()
  function send(value) {
    const question=value.trim()
    if (!question || !ready) return
    setMenu(false)
    setDraft('')
    // Scripted first replies for design review. Setup stops before any skill runs.
    const last=messages.at(-1)?.example
    const calendar=!mac && calendarIntent(question,status.work)
    if (calendar) {
      const response=calendar.response || (calendar.open.mode==='agenda'?'I opened your calendar.':
        calendar.open.mode==='calendars'?'I opened Calendars.':'Review the event in Meetings. Nothing has been sent.')
      remember([...messages,{question,response,example:{calendar},opening:!messages.length?text:undefined}])
      if (calendar.open) navigate('meetings',calendar.open)
      return
    }
    const destination=question.match(/^(?:show|open|list) (?:my |the )?(tasks|to-?do|agents|inbox|meetings|(?:jira )?exp-42)[.!?]?$/i)
    if (destination && !mac) {
      const target=destination[1].toLowerCase()
      const ticket=target.endsWith('exp-42')
      const page=ticket || target.startsWith('to')?'tasks':target
      const name=ticket?'EXP-42':page[0].toUpperCase()+page.slice(1)
      remember([...messages,{question,response:'I opened '+name+'.',opening:!messages.length?text:undefined}])
      navigate(page,ticket?'export':undefined)
      return
    }
    const chats=!mac && requestedChats(question,last?.report,status)
    if (chats) {
      const selected=chats.length===1 && chats[0]
      const response=selected?'Opening the '+selected.profile.name+' '+selected.role.replace('Email','email')+' conversation.':
        chats.length?'Which profile’s agent do you want to talk to?':'I can’t reach that agent on its original profile.'
      const turn={question,response,example:{chats:selected?[]:chats},opening:!messages.length ? text : undefined}
      remember([...messages,turn])
      if (selected) openDiscussion(selected,null,reviewForReport(last?.report)!==selected)
      return
    }
    const checking=(/^(check|read|review|what is|what’s|next)\b/i.test(question) ||
      /\b(?:prep(?:are)?|brief|ready for|need before)\b.*\b(?:meeting|call)\b|^\/meetings\b/i.test(question)) &&
      !/\b(every|daily|weekdays?|at \d+|set up|schedule)\b/i.test(question)
    const accounts=accountDemo?status.accounts:{Work:'Codex',Personal:'Codex'}
    const example=!mac && (profileReply(question,last,status) ||
      (accountDemo || last?.pending || checking) && accountReply(question,last,accounts,phone,status.work))
    if (example) {
      const {updated,shared,...result}=example
      if (shared!==undefined) preview.setLimit(shared)
      if (updated) preview.setSampleAccounts(updated)
      remember([...messages,{question,response:result.response,example:result,opening:!messages.length ? text : undefined}])
      return
    }
    let response, pendingService, schedule
    const previous=messages.at(-1)?.schedule
    const confirms=previous?.operation && (question===previous.button || /^(yes|confirm)[.!]?$/i.test(question))
    const review = offerReview && !messages.length && /^(yes|sure|review( them| it)?|show me)[.!]?$/i.test(question)
    const services = teamRoles.filter(role=>new RegExp('\\b'+role+'s?\\b','i').test(question))
    const profile = question.match(/\b(?:(?:work|personal) )?(?:codex|claude(?: code)?) profile\b/i)?.[0]
    const names = services.map(role=>teamSkills[role].name).join(' and ') || (profile && messages.at(-1)?.pendingService)
    const proposal=!names && scheduleDraft(question,status.jobs,previous,status)
    if (confirms) {
      try {
        preview.change(previous.operation)
        response=previous.button==='Remove'?'Removed from Scheduled.':'Saved in Tasks → Scheduled.'
        navigate('scheduled')
      } catch(error) { response=error.message }
    } else if (previous && /^(no|cancel)[.!]?$/i.test(question)) {
      response='Cancelled. Your schedules are unchanged.'
    } else if (proposal) {
      if (mac) response='Switch to Work laptop to change its schedules.'
      else {schedule=proposal; response=proposal.response}
    } else if (names && !/\b(?:show|open|list) (?:my )?scheduled jobs\b/i.test(question)) {
      if (phone) response='Open Ask Geni on your desktop to set up '+names+'.'
      else if (profile) {
        response='Let’s verify access to '+names+' on your '+profile+' and review one private report.'
        if (/every|daily|weekday|schedule/i.test(question)) response+=' We can choose a schedule after that.'
      } else {
        pendingService=names
        response='Which profile should handle '+names+'? I can help you use an existing work profile or create a separate one.'
      }
    } else if (review || /\b(waiting|blocked|needs? (?:me|my (?:input|attention)))\b/i.test(question)) {
      if (!waiting) response='I can’t see the sessions on this desktop.'
      else if (!waiting.length) response='No sessions are waiting for you.'
      else {
        const where=phone?'Agents on Work laptop':'Agents under Waiting'
        response=waiting.map(describeDecision).join('\n\n')+'\n\nReview '+(waiting.length===1?'it':'them')+' in '+where+'.'
        if (!phone) navigate('agents')
      }
    } else if (/\b(jobs?|schedules?|scheduled)\b/i.test(question)) {
      if (mac) response='Switch to Work laptop to see its schedules.'
      else {
        response='I opened Scheduled in Tasks.'
        navigate('scheduled')
      }
    } else if (/\bto-?do\b/i.test(question)) {
      response='I opened Tasks.'
      navigate('todo')
    } else if (/miss(?:ed|ing)|inbox|messages/i.test(question)) response='Where are things slipping through? We can start with email, Slack mentions or Jira tickets.'
    else if (/\b(team|setup|set up|something else|get started|new here|not sure|where (?:do|should) i start)\b|^no[.!]?$/i.test(question)) response='What’s one task you’d like help with? For example, I can help you find unanswered email or track blocked Jira tickets.'
    else if (/terminal|storefront/i.test(question)) {
      response='I opened the Storefront terminal.'
      navigate('terminal')
    } else if (/agents?|sessions?|codex|claude/i.test(question)) {
      response='I opened Agents.'
      navigate('agents')
    } else if (/start a task/i.test(question)) {
      response='I opened Tasks.'
      navigate('tasks')
    } else if (/meeting|follow[- ]?ups?|prepare/i.test(question)) {
      response='I opened Meetings.'
      navigate('meetings')
    } else if (/settings|accounts/i.test(question)) {
      response=phone?'Manage the AI connection on your desktop in Settings → Accounts.':'I opened Accounts in Settings.'
      if (!phone) navigate('settings')
    } else response='Try “Show scheduled jobs”, “Open the terminal” or “Show meetings”.'
    remember([...messages,{question,response,pendingService,schedule,
      opening:!messages.length ? text : undefined}])
  }
  if (!open) return null
  const reply = (words,{button,run,cancel,choices,report,chats,calendar}={})=>{
    const review=reviewForReport(report)
    const event=report && 'event' in report?report.event:meetingForReport(report,status.work)
    return <article className="g-message">
    <div className="g-line"><b>Geni</b></div><p className="g-body">{calendar?.summary || words}</p>
    <CalendarActions result={calendar} work={status.work} show={id=>navigate('meetings',id)}/>
    {button && <div className="g-actions"><button className="primary" onClick={run}>{button}<Icon name="right"/></button>
        {cancel && <button className="ghost" onClick={cancel}>Cancel</button>}</div>}
    {!!choices?.length && <div className="g-actions">
      {choices.map(choice=><button key={choice} className="small" onClick={()=>send(choice)}>{choice}</button>)}
    </div>}
    {review && <div className="g-actions"><ChatWith review={review}/></div>}
    {event && <div className="g-actions"><button className="small" onClick={()=>navigate('meetings',event)}>
      {stageOf(event,status.work)==='ended'?'View notes':'Open meeting'}</button></div>}
    {!!chats?.length && <div className="g-actions">{chats.map(item=>
      <ChatWith key={item.id} review={item} choose/>)}</div>}
  </article>
  }
  return <aside className="g-panel preview-chat" aria-label="Ask Geni" id="geni-panel" onKeyDown={event=>{
    if (event.key==='Escape') { if (menu) setMenu(false); else close?.() }
  }}>
    <header className="g-head">{mark}
      <div className="g-identity g-grow"><b>Ask Geni</b>
        {phone?<select aria-label="Choose Geni’s desktop" value={mac?'mac':'work'} onChange={event=>selectHost(event.target.value==='mac')}>
          <option value="work">Work laptop</option><option value="mac">Office Mac</option>
        </select>:<small>Work laptop{ready?' · '+model:''}</small>}
      </div>
      {!phone && <button className="g-icon" onClick={close} aria-label="Close Geni"><Icon name="close"/></button>}
    </header>
    <div className="g-scroll" ref={log}>
      <div className="g-thread" role="log" aria-live="polite" aria-label="Conversation">
        {messages.map(({question,response,opening,schedule,example},index)=><div key={index} className="preview-turn g-chat-turn">
          {opening && reply(opening)}
          <article className="g-message mine"><p className="g-body">{question}</p></article>
          {!ready || index!==messages.length-1 ? reply(response) : schedule?.button ?
            reply(response,{button:schedule.button,run:()=>send(schedule.button),cancel:()=>send('Cancel')}) :
            reply(response,{choices:example?.choices,report:example?.report,chats:example?.chats,calendar:example?.calendar})}
        </div>)}
        {(!ready || !messages.length) && reply(text,{button:label,run:action})}
      </div>
    </div>
    {!!notices.length && <NoticeList rows={notices} review={row=>navigate('session',row.session.id)}/>}
    {ready && <form className="g-composer" onSubmit={event=>{event.preventDefault();send(draft)}}>
      {menu && !!matches.length && <div className="g-menu" aria-label="Skills">
        {matches.map(([key,title])=><button type="button" key={key} onClick={()=>send(key)}><b>{key}</b> {title}</button>)}
      </div>}
      <div className="g-compose-line">
        <button type="button" aria-label="Show skills" className="g-icon" onClick={()=>{setMenu(!menu);input.current.focus()}}><Icon name="slash"/></button>
        <textarea aria-label="Ask Geni" rows={1} placeholder="Ask Geni or type / for skills" ref={input} value={draft}
          onChange={event=>{setDraft(event.target.value);setMenu(event.target.value.startsWith('/'))}}
          onKeyDown={event=>{if (event.key==='Enter' && !event.shiftKey && !event.nativeEvent.isComposing) {
            event.preventDefault()
            send(draft)
          }}}/>
        <button className="g-send" disabled={!draft.trim()} aria-label="Send to Geni"><Icon name="up"/></button>
      </div>
    </form>}
  </aside>
}
