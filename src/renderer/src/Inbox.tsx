import { chatTurns } from '@shared/chat-turns'
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { GeniSnapshot } from '@shared/geni'
import { geniError } from '@shared/geni'
import { teamSkills, type TeamAgent } from '@shared/geni-team'
import { activeDiscussion, linkedTodo, memberName, profileName, taskLinks, teamStatus, type DiscussionTurn, type InboxItem } from '@shared/work'
import { Icon } from './Icon'
import { useGeni } from './geni/desktop'
import { LinkTask, useOpenSource } from './WorkLinks'
import './inbox.css'

const time = (at:number) => new Date(at).toLocaleTimeString([], {hour:'numeric',minute:'2-digit'})
function day(at:number) {
  const date = new Date(at)
  const today = new Date()
  if (date.toDateString() === today.toDateString()) return 'Today'
  today.setDate(today.getDate()-1)
  return date.toDateString() === today.toDateString() ? 'Yesterday' : date.toLocaleDateString([], {month:'short',day:'numeric'})
}
function Mark({member,view}:{member:TeamAgent;view:GeniSnapshot}) {
  return <span className="inbox-mark" data-service={teamSkills[member.role].name}
    data-profile={profileName(view.workers.find(w => w.id === member.worker))}>
    <Icon name={member.role} size={18}/>
  </span>
}
function TurnTools({text,quote}:{text:string;quote():void}) {
  const [copied,setCopied] = useState('')
  return <div className="inbox-tools">
    <span role="status">{copied}</span>
    <button type="button" aria-label="Quote the answer" title="Quote" onClick={quote}><Icon name="quote"/></button>
    <button type="button" aria-label="Copy the answer" title="Copy" onClick={() => {
      void navigator.clipboard.writeText(text).then(() => setCopied('Copied'), () => setCopied('Select text to copy'))
    }}><Icon name="copy"/></button>
  </div>
}

function Discussion({view,member,item}:{view:GeniSnapshot;member:TeamAgent;item?:InboxItem}) {
  const {client,state,nav,openTask} = useGeni()
  const openSource = useOpenSource()
  const {worker,label,service,schedule,status,problem:checkProblem,reviewed} = teamStatus(view,member)
  const thread = item?.id
  const key = thread ?? member.id
  const [draft,setDraft] = useState(() => client.inboxDraft(key))
  const [turns,setTurns] = useState<DiscussionTurn[]>()
  const [problem,setProblem] = useState('')
  const input = useRef<HTMLTextAreaElement>(null)
  const log = useRef<HTMLDivElement>(null)
  const bottom = useRef(true)
  const active = activeDiscussion(view,{member:member.id,thread})
  const checking = view.runs.find(r => r.teamId === member.id && !r.discussion && ['working','sending','waiting','unknown'].includes(r.status) && !r.seen)
  const locked = !worker || state.offline || state.busy || view.paused
  const topic = item ? {kind:'inbox' as const,id:item.id} : undefined
  const linked = topic && linkedTodo(view,topic)
  const session = linked && taskLinks(view,linked).find(link => link.kind === 'session')
  const latest = turns?.findLast(t => t.role === 'update')
  const hasDraft = turns?.some(t => t.role === 'draft' && t.at >= (latest?.at ?? 0))
  const updates = view.work?.inbox.filter(i => i.member === member.id && !i.handled) ?? []
  const changeDraft = (next:string) => setDraft(client.inboxDraft(key,next))
  useEffect(() => {
    let alive = true
    void client.discussion({member:member.id,thread}).then(rows => {
      if (alive) {setTurns(rows);setProblem('')}
    },e => { if (alive) {setTurns(undefined);setProblem(geniError(e))} })
    return () => { alive=false }
  },[client,member.id,thread,view.revision,view.context,item?.version,active?.status])
  useLayoutEffect(() => {
    const field = input.current
    if (field) {field.style.height='auto';field.style.height=field.scrollHeight+'px'}
  },[draft,worker])
  useLayoutEffect(() => {
    const box = log.current
    if (!box) return
    const follow = () => {if (bottom.current) box.scrollTop=box.scrollHeight}
    follow()
    const resize = new ResizeObserver(follow)
    resize.observe(box)
    if (box.firstElementChild) resize.observe(box.firstElementChild)
    return () => resize.disconnect()
  },[turns?.length,active?.status])
  const send = async (request=draft, reply=false) => {
    if (locked || !request.trim() || active) return
    const sent = await client.change({op:'inbox-ask',member:member.id,thread,version:item?.version,text:request.trim(),draft:reply || undefined},view.epoch,true)
    if (sent && client.get().view?.context === view.context) {
      bottom.current=true
      if (!reply && client.inboxDraft(key) === request) changeDraft('')
    }
  }
  return <section className="inbox-chat" aria-label={'Private chat with '+label}>
    <header>
      <button type="button" className="inbox-back" aria-label="Back to Inbox" onClick={() => nav.follow({page:'inbox'})}><Icon name="back" size={20}/></button>
      <Mark member={member} view={view}/>
      <div className="inbox-heading">
        <h2 tabIndex={-1}>{label}</h2>
        <span><Icon name="lock" size={12}/>Private chat · {status}</span>
      </div>
      {schedule && <button type="button" className="inbox-schedule" aria-label="View schedule" onClick={() => {
        client.home();nav.follow({page:'tasks',filter:'Scheduled',job:schedule.id})
      }}><Icon name="clock"/><span>{schedule.paused?'Paused':'Schedule'}</span></button>}
    </header>
    <div className="inbox-log" ref={log} role="log" aria-label="Conversation" tabIndex={0}
      onScroll={({currentTarget:box}) => {bottom.current=box.scrollHeight-box.scrollTop-box.clientHeight<18}}>
      <div>
        {!item && <div className="inbox-overview">
          <strong>{service} agent</strong>
          {updates.length ? <p>{updates.length} {updates.length===1?'update':'updates'} to review.</p> :
            !checking && !checkProblem && <p>{reviewed ? 'No open updates. Ask a question or check for new activity.' :
              'Run the first check to see what needs your attention.'}</p>}
          <div className="inbox-topics">{updates.map(i => <button type="button" key={i.id}
            onClick={() => nav.follow({page:'inbox',member:member.id,thread:i.id})}>{i.title}<Icon name="geniExternal"/></button>)}</div>
          {checkProblem && !checking && <p role="alert">{checkProblem}</p>}
          <div className="inbox-actions"><button type="button" disabled={!!checking || !!active || locked} className="small"
            onClick={() => void client.change({op:'team-run',id:member.id},view.epoch,true)}>{checking?'Checking…':'Run now'}</button>
            {member.billing==='api' && <small>Uses your API account.</small>}</div>
        </div>}
        {chatTurns(turns?.filter(t => item || t.role!=='update') ?? [], t => t.role==='user').map(group =>
          <div className="inbox-exchange" key={group[0].id}>{group.map(entry => {
          const mine = entry.role==='user'
          const update = entry.role==='update'
          return <article key={entry.id} className={update?'inbox-report':'inbox-turn'+(mine?' from-me':'')}>
            <div className="inbox-byline">
              <strong>{mine?'You':entry.role==='draft'?'Private draft':service+' agent'}</strong><time>{time(entry.at)}</time>
              {!mine && <TurnTools text={entry.text} quote={() => {
                changeDraft('“'+entry.text.slice(0,800)+'”\n'+draft);input.current?.focus()
              }}/>}
            </div>
            <p>{entry.text}</p>
            {update && <blockquote><strong>{[entry.sender,entry.title].filter(Boolean).join(' · ')}</strong>
              {entry.id===latest?.id && item?.due && <p>{item.due}</p>}</blockquote>}
            {item && topic && latest?.id===entry.id && <div className="inbox-actions">
              {!hasDraft && <button type="button" className="small primary" disabled={locked || !!active}
                onClick={() => void send(member.role==='jira'?'Draft an update':'Draft a reply',true)}>
                {member.role==='jira'?'Draft update':'Draft reply'}</button>}
              <LinkTask source={topic}/>
              {session && <button className="small" type="button" onClick={() => openSource(session)}>Open {view.sessions.find(s=>s.id===session.id)?.title} session</button>}
              <button className="inbox-handle" type="button" disabled={state.busy || state.offline}
                onClick={() => void client.change({op:'inbox-handle',id:item.id,version:item.version,handled:!item.handled},view.epoch,true)}>
                <Icon name="check" size={14}/>{item.handled?'Mark unhandled':'Mark handled'}</button>
            </div>}
          </article>
        })}</div>)}
        {(active || checking) && <div className="inbox-notice" role="status">{(active ?? checking)?.status==='waiting' ?
          <button className="link" onClick={() => openTask((active ?? checking)!.session!)}>Review the agent’s request</button>
          : (active ?? checking)?.status==='unknown' ? 'Waiting for the device to confirm delivery.' : service+' agent is working…'}</div>}
      </div>
    </div>
    <footer>
      {(problem || state.error) && <p role="alert">{problem||state.error}</p>}
      {worker && !state.offline ? <form className="inbox-composer" onSubmit={e=>{e.preventDefault();void send()}}>
        <textarea ref={input} rows={1} maxLength={2000} aria-label={'Message '+service+' agent'} value={draft}
          placeholder={item ? 'Ask about '+(item.sender || 'this update')+'…' : 'Ask your '+service+' agent…'}
          onChange={e=>changeDraft(e.target.value)} onKeyDown={e=>{
            if (e.key==='Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {e.preventDefault();void send()}
          }}/>
        <button type="submit" disabled={!draft.trim() || locked || !!active} aria-label="Send message"><Icon name="send" size={18}/></button>
      </form>:<p role="status">{state.offline?'Reconnect to your desktop.':status}</p>}
    </footer>
  </section>
}

export function Inbox() {
  const {view,nav,client,show,state} = useGeni()
  const work = nav.work?.page==='inbox' ? nav.work : undefined
  const team=view?.team ?? []
  const items=view?.work?.inbox ?? []
  const current=work?.thread ?? work?.member
  const selected=current?items.find(i=>i.id===current):items.find(i=>!i.handled) ?? items[0]
  const member=team.find(m=>m.id===(selected?.member ?? work?.member)) ?? (!current ? team[0] : undefined)
  const root=useRef<HTMLElement>(null)
  useLayoutEffect(() => {
    if (current && root.current?.querySelector<HTMLElement>('.inbox-back')?.offsetWidth)
      root.current.querySelector<HTMLElement>('.inbox-heading h2')?.focus({preventScroll:true})
  },[current])
  const guide = () => {client.home();if(client.get().mode!=='agents')client.mode('agents');if(!client.get().draft)client.setDraft('Help me set up an email agent');show()}
  return <section className="inbox-page" data-detail={!!current && !!member} ref={root} aria-label="Inbox" onKeyDown={e=>{
    if(e.key==='Escape' && current && !e.defaultPrevented) {e.stopPropagation();nav.follow({page:'inbox'})}
  }}>
    <div className="inbox-list">
      <h2>Inbox</h2>
      {view && !!team.length && <h3 className="tasks-label">Background agents</h3>}
      {view && team.map(m=>{
        const s=teamStatus(view,m)
        return <button type="button" key={m.id} className="inbox-agent" title={s.status} aria-label={'Chat with '+s.label}
          aria-current={!selected && member===m || undefined} onClick={() => nav.follow({page:'inbox',member:m.id})}>
          <Mark member={m} view={view}/><span>{s.label}</span>{s.unread>0 && <span className="inbox-total">{s.unread}</span>}
        </button>
      })}
      {!team.length && <div className="inbox-empty">
        {state.offline?'Reconnect to see your Inbox.':view?.paused?'Resume Geni to see your Inbox.':
          view ? 'Set up an email, Slack, Jira or GitHub agent to see updates here.' : 'Checking agents…'}
        {view && <button type="button" onClick={guide}>Ask Geni</button>}
      </div>}
      {view && !!items.length && <div className="inbox-updates">{items.map((i,n)=>{
        const m=team.find(row=>row.id===i.member)
        return m && <div key={i.id}>
          {(!n || day(i.at)!==day(items[n-1].at)) && <h3 className="tasks-label">{day(i.at)}</h3>}
          <button type="button" className="inbox-alert" data-handled={i.handled} aria-current={selected?.id===i.id || undefined}
            onClick={()=>nav.follow({page:'inbox',member:m.id,thread:i.id})}>
            <span className="inbox-alert-meta"><span>{memberName(view,m)}</span><time>{time(i.at)}</time></span>
            <span>{i.title}</span>
            {i.handled && <small><Icon name="check" size={12}/>Handled</small>}
          </button>
        </div>
      })}</div>}
    </div>
    {view && member && <Discussion key={[view.context,view.epoch,member.id,selected?.id].join('/')} view={view} member={member} item={selected}/>}
    {current && !member && <p className="inbox-empty" role="status">This agent is unavailable. Review its original profile.</p>}
  </section>
}
