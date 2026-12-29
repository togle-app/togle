import {Question} from './private-question.jsx'
import React,{useEffect,useLayoutEffect,useRef,useState} from 'react'
import {accounts,agentPane,canWrite,profilesFor,uid} from './model.js'
import {sessionProjects,sessionTitle} from './projects.js'
import {Btn,Empty,Field,I,MobileActions,Modal,ToolMark,Top,useDesk} from './ui'
import {agentReady,sessionById,sessionStatus} from './session-state.js'
import {talkDraft,continueMessages} from './terminal-talk.js'
import {copyRoomDraft,releaseRoomDraft,mentionName,roomMention,cancelRoom,deleteRoom,pauseRoom,reviewRoomPost,roomAsk,roomAudience,roomById,roomChoices,roomMembers,roomName as name,roomProblem,roomTarget,roomText,roomWriter,saveRoom} from './team-chat.js'

const mark=x=><span className="room-icon"><ToolMark name={x.tabs?agentPane(x)?.type:x.tool} s={18}/></span>
const label=x=>(x.tabs?agentPane(x)?.type:x.tool)+(x.account?' · '+accounts[x.account].name:'')
const emptyRole='Member'
const count=r=>r.members.length===1?'1 agent':r.members.length+' agents'
const display=(r,x)=>r.roles[x.id]||emptyRole

function NewAgent({add,cancel}){
 const {s,device}=useDesk()
 const projects=sessionProjects(s,device).folders.filter(f=>canWrite(s,f.host,device))
 const [folder,pick]=useState(projects[0]?.key)
 const p=projects.find(x=>x.key===folder)
 const profiles=p?profilesFor(p.host,p.account,s):[]
 const [profile,set]=useState(null)
 const chosen=profiles.find(x=>x.id===profile)||profiles[0]
 const [title,rename]=useState(null),[role,describe]=useState('')
 const text=title??(p?sessionTitle(s,p.host,p.folder):'')
 return <Modal title="New agent" className="room-editor" close={cancel} footer={<>
  <Btn onClick={cancel}>Back</Btn>
  <Btn kind="primary" disabled={!p||!chosen||!text.trim()||!canWrite(s,p.host,device)}
   onClick={()=>add({id:uid(),title:text.trim(),profile:chosen.id,tool:chosen.tool,host:p.host,account:p.account,project:p.key,folder:p.folder},role.trim())}>Add to room</Btn>
 </>}>
  <div className="rows room-form room-settings">
   <Field title="Agent name"><input data-start maxLength={80} value={text} onFocus={e=>e.target.select()} onChange={e=>rename(e.target.value)}/></Field>
   <Field title="Project folder"><select value={folder||''} onChange={e=>{pick(e.target.value);set(null)}}>
    {projects.map(f=><option key={f.key} value={f.key}>{f.folder} · {f.account} · {s.devices[f.host].name}</option>)}
   </select></Field>
   <Field title="Agent profile"><select value={chosen?.id||''} onChange={e=>set(e.target.value)}>
    {profiles.map(x=><option key={x.id} value={x.id}>{x.tool} · {x.label||x.id}</option>)}
   </select></Field>
   <Field title="Role in this room"><input maxLength={40} placeholder="Reviewer" value={role} onChange={e=>describe(e.target.value)}/></Field>
   <small>{chosen?'Saving the room will start this agent in Sessions. It keeps its terminal and project when it leaves the room.':'Choose a project with an available agent profile.'}</small>
  </div>
 </Modal>
}
export function RoomSetup({id,invite}){
 const {s,close,go,device}=useDesk()
 if(device!=='desk')return <Modal title="Room settings" close={close}>Manage rooms on your computer.</Modal>
 if(invite)return <ChooseRoom invite={invite}/>
 const r=roomById(s,id)
 if(id&&!r)return <Modal title="Room unavailable" close={close}>Open the room list again.</Modal>
 return <RoomForm room={r} close={close} open={key=>go('rooms',key)}/>
}
function ChooseRoom({invite}){
 const {s,close,go}=useDesk()
 const [selected,choose]=useState(null)
 const x=sessionById(s,invite)
 const r=roomById(s,selected)
 if(!x||selected&&!r)return <Modal title="Room unavailable" close={close}>Open the room list again.</Modal>
 if(selected!==null)return <RoomForm room={r} invite={invite} close={close} open={key=>go('rooms',key)}/>
 return <Modal title={'Add '+name(x)+' to a room'} close={close}>
  <div className="rows room-form">
   <Btn icon="plus" kind="soft" onClick={()=>choose('')}>New room</Btn>
   {s.rooms.map(r=><Btn key={r.id} icon="hash" onClick={()=>r.members.includes(invite)?go('rooms',r.id):choose(r.id)}
    disabled={r.members.length>=roomMembers&&!r.members.includes(invite)}>{r.name} · {r.members.includes(invite)?'Open room':count(r)}</Btn>)}
  </div>
 </Modal>
}
function RoomForm({room,invite,close,open}){
 const {s,device,change,notify}=useDesk()
 const [id]=useState(()=>room?.id||uid())
 const [revision]=useState(room?.revision||0)
 const [title,rename]=useState(room?.name||'')
 const [topic,describe]=useState(room?.topic||'')
 const [members,pick]=useState(()=>[...(room?.members||[]),...(invite?[invite]:[])])
 const [reply,setReply]=useState(room?.reply||'')
 const [roles,role]=useState(room?.roles||{})
 const [fresh,create]=useState([])
 const [adding,newAgent]=useState(false),[remove,confirm]=useState(false)
 const [filter,search]=useState('')
 const choices=roomChoices(s,device)
 const find=k=>choices.find(x=>x.id===k)||fresh.find(x=>x.id===k)
 const remote=members.some(k=>find(k)?.host&&find(k).host!=='pc')
 const names=k=>find(k)?name(find(k)):room?.names[k]||'Unavailable'
 const changed=!!room&&(members.length!==room.members.length||members.some(k=>!room.members.includes(k)))
 const stale=(room?.revision||0)!==revision
 const duplicate=s.rooms.some(r=>r.id!==id&&r.name.toLowerCase()===title.trim().toLowerCase())
 const full=!room&&s.rooms.length>=50
 const valid=!full&&roomWriter(s,device)&&!stale&&!duplicate&&title.trim()&&!title.trim().startsWith('#')&&members.every(k=>find(k)&&canWrite(s,find(k).host,device))
 function drop(k){
  pick(members.filter(x=>x!==k))
  if(reply===k)setReply('')
  create(fresh.filter(x=>x.id!==k))
 }
 function add(x,what){
  create([...fresh,x]);pick([...members,x.id]);role({...roles,[x.id]:what});newAgent(false)
 }
 function save(){
  if(!valid)return
  const ok=change(d=>saveRoom(d,device,{name:title,topic,members,roles,reply,fresh,revision},id))
  if(!ok){notify('Check room access and the selected agents. Nothing was saved.');return}
  open(id)
 }
 if(adding)return <NewAgent add={add} cancel={()=>newAgent(false)}/>
 if(remove)return <Modal title={'Delete #'+room.name+'?'} close={close} footer={<>
  <Btn onClick={()=>confirm(false)}>Cancel</Btn>
  <Btn kind="primary" disabled={stale} onClick={()=>{if(change(d=>deleteRoom(d,device,id,revision)))open()}}>Delete room</Btn>
 </>}>
  <p>This removes the room, its messages, drafts and pending handoffs. Agent sessions, their own histories and running work stay in place.</p>
 </Modal>
 const options=choices.filter(x=>!members.includes(x.id)&&(name(x)+' '+x.project+' '+s.devices[x.host].name+' '+label(x)).toLowerCase().includes(filter.trim().toLowerCase()))
 return <Modal title={room?'Room settings':'New room'} className="room-editor" close={close} footer={<>
  {room&&<Btn kind="text" className="room-delete" onClick={()=>confirm(true)}>Delete room…</Btn>}
  <span className="grow"/><Btn onClick={close}>Cancel</Btn>
  <Btn kind="primary" disabled={!valid} onClick={save}>{room?'Save changes':'Create room'}</Btn>
 </>}>
  <div className="rows room-form room-settings">
   <Field title="Room name"><input data-start maxLength={60} placeholder="release" value={title} onChange={e=>rename(e.target.value.replace(/^#+/,''))}/></Field>
   <Field title="Topic (optional)"><input maxLength={500} placeholder="What will you work on together?" value={topic} onChange={e=>describe(e.target.value)}/></Field>
   <div className="row"><b className="grow">Agents · {members.length} / {roomMembers}</b>
    <Btn icon="plus" kind="soft" disabled={members.length>=roomMembers} onClick={()=>newAgent(true)}>New agent</Btn>
   </div>
   {!!members.length&&<div className="rc-roster">{members.map(k=>{
    const x=find(k)
    return <div className="row" key={k}>
     {x&&mark(x)}<span className="grow member-label"><b className="ellipsis">{names(k)}</b><small className="ellipsis">{x?(x.folder?'New · ':'')+label(x)+' · '+(x.folder||x.project)+' · '+s.devices[x.host]?.name:'Session unavailable'}</small></span>
     <input aria-label={'Role for '+names(k)} list="room-roles" placeholder="Role" maxLength={40} value={roles[k]||''} onChange={e=>role({...roles,[k]:e.target.value})}/>
     <Btn label={'Remove '+names(k)} icon="smallX" onClick={()=>drop(k)}/>
    </div>
   })}</div>}
   <datalist id="room-roles">{['Engineer','Reviewer','Designer','Researcher','Coordinator'].map(r=><option key={r} value={r}/>)}</datalist>
   {members.length<roomMembers&&<div className="rc-choices">
    <div className="row"><I n="search" s={15}/><input aria-label="Find an agent" placeholder="Invite an existing agent…" value={filter} onChange={e=>search(e.target.value)}/></div>
    <div className="scroller">{options.map(x=><button key={x.id} className="row" aria-label={'Invite '+name(x)}
      onClick={()=>{pick([...members,x.id]);search('')}} disabled={!agentReady(s,x)||!canWrite(s,x.host,device)}>
      {mark(x)}<span className="grow ellipsis">{name(x)}</span><small className="ellipsis">{label(x)} · {x.project} · {s.devices[x.host]?.name}{!s.live[x.host]?' · Offline':''}</small><I n="plus" s={15}/>
    </button>)}
    {!options.length&&<small>{filter?'No matching sessions.':'No other available agents.'}</small>}</div>
   </div>}
   {!!members.length&&<Field title="Who replies by default?"><select aria-label="Who replies by default?" value={reply} onChange={e=>setReply(e.target.value)}>
    <option value="">Only when @mentioned</option>
    {members.map(k=><option key={k} value={k}>{names(k)}{roles[k]?' · '+roles[k]:''}</option>)}
   </select></Field>}
   <small>Only members see new room messages. Their private chats stay separate. {fresh.length?'New agents start when you save.':'Inviting agents sends no messages.'}</small>
   {members.map(find).filter(x=>x?.account==='personal').map(x=><p className="warning" key={x.id}>{name(x)} uses your Personal account and can read new messages in this room.</p>)}
   {remote&&<p className="note"><I n="shield"/>When asked, agents on other computers receive recent room messages. Private terminal history stays on its computer.</p>}
   {changed&&<p className="warning">Changing members starts a fresh conversation. Only you keep earlier messages. A started answer stays there. Unsent questions can be copied into a new draft.</p>}
   {stale&&<p role="alert">Room changed. Reopen its settings.</p>}
   {full&&<p role="alert">This computer has reached its limit of 50 rooms.</p>}
   {duplicate&&<p role="alert">Choose a different room name.</p>}
  </div>
 </Modal>
}
export function Rooms(){
 const {s,device,v,show,select,narrow}=useDesk()
 const list=s.rooms||[]
 const r=roomById(s,v.roomId)||list[0]
 const create=()=>show('roomSetup')
 const manage=device==='desk'&&roomWriter(s,device)
 return <div className="rc-page">
  {(!narrow||!v.detail||!r)&&<aside className="rc-list" aria-label="Room list">
   <header className="row"><h2 className="grow">Rooms</h2>
    {device==='desk'&&<Btn label="New room" icon="plus" kind="outline" disabled={!manage} onClick={create}/>}
    <MobileActions sessions/>
   </header>
   <div className="scroller grow">
    {list.map(x=>{
     const last=x.posts.at(-1)
     return <button className="rc-channel" key={x.id} aria-current={x===r?'page':undefined}
      aria-label={'Open room '+x.name} onClick={()=>select('roomId',x.id)}>
      <span className="row"><I n="hash"/><b className="grow ellipsis">{x.name}</b>
       {x.pending&&<i className={x.pending.stage==='review'?'hold':''}/>}<small>{x.members.length||''}</small></span>
      <span className="ellipsis">{x.paused?'Paused':x.pending?.stage==='review'?'Review a handoff':last?(last.from?x.names[last.from]:'You')+' · '+last.text:x.topic||'No messages yet'}</span>
     </button>
    })}
    {!r&&narrow&&<p>{manage?'Create a room to get started.':'Create a room on your computer.'}</p>}
   </div>
   <small className="row"><I n="monitor" s={15}/>{s.devices.pc.name}</small>
  </aside>}
  {r?(!narrow||v.detail)&&<RoomChat room={r} key={r.id+':'+r.audience}/>:
   !narrow&&<div className="grow rc-empty"><Empty icon="hash" title="A shared space for your agents" text="Keep a conversation together, invite existing sessions or create an agent here.">
    {manage&&<Btn kind="primary" icon="plus" onClick={create}>Create a room</Btn>}
   </Empty></div>}
 </div>
}

function ReviewPost({room,review}){
 const {s,device,change,notify}=useDesk()
 const {data,reason}=review
 const from=sessionById(s,data.from),to=data.to&&sessionById(s,data.to)
 function send(action){
  if(!change(d=>reviewRoomPost(d,device,room.id,review.id,action)))notify('This handoff changed. Check the current question.')
 }
 const heading=reason==='mixed'?'Check for private details':reason==='tool'?'Review this reply':'Review handoff'

 return <div className="room-approval">
  <div className="row wrap"><I n="shield" s={16}/><b>{heading}</b><small>Only you can see this draft</small></div>
  {reason==='mixed'&&<p>A private conversation overlapped this turn. Read the reply before you share it.</p>}
  {reason==='tool'&&<p>This session can’t post directly. Check its matching reply before sharing it.</p>}
  <div className="room-proposal"><b>{name(from)} {to?'→ '+name(to):'→ Team'}</b>{to&&from.host!==to.host&&<small className="rc-handoff">{s.devices[from.host].name} → {s.devices[to.host].name} · {to.project}</small>}<p>{data.text}</p></div>
  <div className="row wrap">
   <Btn kind="primary" onClick={()=>send('once')}>{to?'Send once':'Share reply'}</Btn>
   <Btn kind="quiet" onClick={()=>send('dismiss')}>Dismiss</Btn>
  </div>
 </div>
}

function MentionText({text,tag}){
 if(!tag||tag.error)return text
 return <>{text.slice(0,tag.start)}<span className="room-to">{text.slice(tag.start,tag.end)}</span>{text.slice(tag.end)}</>
}

function CopyQuestion({room,row}){
 const {s,device,change,notify}=useDesk()
 if(row.from||!roomWriter(s,device,room))return null
 return <Btn kind="text" onClick={()=>{
  if(change(d=>copyRoomDraft(d,device,room.id,room.version,row.id)))notify('Added to your draft. Check the members before sending.')
 }}>Copy to draft</Btn>
}
function RoomPost({item,people,choose,room}){
 const {s}=useDesk()
 const from=people.find(x=>x.id===item.from),to=people.find(x=>x.id===item.to)
 const state={received:'Received',queued:'Waiting for a fresh turn',withdrawn:'Withdrawn'}[item.receipt]
 if(!item.from)return <div className="room-own"><div className="room-question"><MentionText text={item.text} tag={item.tag}/></div>
   <small>{to?(item.tag?'':name(to)+' · ')+state:'Posted'}</small>{item.receipt==='withdrawn'&&<CopyQuestion room={room} row={item}/>}</div>
 if(!from)return null
 return <article className="room-post">
  {mark(from)}
  <div className="grow">
   <div className="row room-who"><b>{name(from)}</b><small className="rc-role">{item.role||display(room,from)}{from.host!=='pc'?' · '+s.devices[from.host]?.name:''}</small>
    {state&&<small className="room-receipt">· {state}</small>}
    <Question room={room} item={item} text={item.text} label={'Ask privately about '+name(from)}/>
    <Btn kind="quiet" icon="reply" size={14} label={'Reply to '+name(from)+' in the room'} onClick={()=>choose(from.id)}/>
   </div>
   <p>{to&&<span className="room-to">@{mentionName(to,people)} </span>}{item.text}</p>
  </div>
 </article>
}

function History({posts,people,choose,compact,room}){
 const [expanded,set]=useState([])
 const show=item=><RoomPost key={item.id} room={room} item={item} people={people} choose={choose}/>
 if(!compact)return posts.map(show)
 const rows=[]
 for(let i=0;i<posts.length;i++){
  const first=posts[i]
  if(!first.to||!first.from||first.receipt!=='received'){rows.push(show(first));continue}
  const group=[first]
  while(posts[i+1]?.from&&posts[i+1]?.to&&posts[i+1]?.request===first.request&&posts[i+1].receipt==='received')group.push(posts[++i])
  const open=expanded.includes(first.id)
  rows.push(<div className="room-fold" key={'fold'+first.id}>
   <Btn kind="text" icon={open?'up':'right'} aria-expanded={open} onClick={()=>set(old=>open?old.filter(id=>id!==first.id):[...old,first.id])}>
    {open?'Hide':'Show'} {group.length} agent {group.length===1?'message':'messages'}
   </Btn>
  </div>)
  if(open)rows.push(...group.map(show))
 }
 return rows
}

function PastTeams({room}){
 const chats=room.prior
 if(!chats?.length)return null
 const last=chats.at(-1)
 return <details className="room-earlier">
  <summary>Earlier messages · Only you{last.pending?' · Waiting for the original reply':last.saved?' · Saved question':''}</summary>
  {chats.slice().reverse().map(chat=><details key={chat.id}>
   <summary>{chat.goal} · {chat.posts.length} {chat.posts.length===1?'post':'posts'}</summary>
   {chat.posts.map(row=><div key={row.id}><p><b>{row.from?chat.names[row.from]:'You'} → {row.to?chat.names[row.to]:'You'}</b>
    {{withdrawn:' · Withdrawn',held:' · Unsent after members changed',unconfirmed:' · Delivery unconfirmed'}[row.receipt]}<br/>{row.text}</p>
    {!row.from&&<CopyQuestion room={room} row={row}/>}</div>)}
   {chat.review&&<p>Unshared answer · {chat.review.text}</p>}
   {chat.pending&&<p>The reply will appear here. New members cannot see it.</p>}
  </details>)}
 </details>
}

function RoomChat({room}){
 const {s,device,change,notify,show,go}=useDesk()
 const members=roomAudience(s,room)
 const [caret,setCaret]=useState(0)
 const mirror=useRef(null),move=useRef(null)
 const [cursor,highlight]=useState(0)
 const [compact,setCompact]=useState(false)
 const [people,see]=useState(false)
 // Close the old member list after an edit without unmounting the draft field.
 useEffect(()=>{see(false)},[room.version])
 const [latest,showLatest]=useState(false)
 const scroll=useRef(null),input=useRef(null),stay=useRef(true)
 const prefix=device+':room:'+room.id+':'
 const active=prefix+room.version+':'
 const reviewing=!!s.drafts[active+'review']
 const draft=active+(reviewing?'review':'message')
 const previous=Object.keys(s.drafts).find(k=>k.startsWith(prefix)&&!k.startsWith(prefix+room.version+':')&&s.drafts[k]?.trim())
 const value=s.drafts[draft]||''
 const size=[...value].length,over=size>roomText
 const recipient=!reviewing&&members.find(x=>x.id===room.reply)
 const problem=roomProblem(s,device,room)
 const pending=room.pending,waiting=pending?.stage==='review'
 const request=room.posts.find(p=>p.id===pending?.id)
 const working=request&&members.find(x=>x.id===request.to)
 const writable=roomWriter(s,device,room),edit=device==='desk'&&roomWriter(s,device)
 const settings=()=>show('roomSetup',{id:room.id})
 const setText=text=>change(d=>{d.drafts[draft]=text})
 const bottom=()=>{
  const el=scroll.current
  if(el){el.scrollTop=el.scrollHeight;stay.current=true;showLatest(false)}
 }
 useEffect(()=>{
  if(stay.current)bottom()
  else showLatest(true)
 },[room.posts.length,pending?.id,pending?.stage,problem,compact])
 const tag=roomMention(value,members)
 const ask=roomTarget(value,members,recipient?.id||'')
 const fragment=value.slice(0,caret).match(/(?:^|[\s([{])@([^@\n]{0,88})$/)
 const term=fragment?.[1].toLowerCase()
 const names=term!=null&&cursor>=0?members.filter(x=>mentionName(x,members).toLowerCase().startsWith(term)):[]
 const sync=()=>{
  const box=input.current,copy=mirror.current
  if(!box||!copy)return
  copy.style.width=box.clientWidth+'px'
  copy.scrollTop=box.scrollTop
 }
 useLayoutEffect(()=>{
  const box=input.current
  if(move.current!=null){
   box.focus()
   box.setSelectionRange(move.current,move.current)
   move.current=null
  }
  sync()
 },[value,caret,cursor])
 useEffect(()=>{
  const watch=new ResizeObserver(sync)
  watch.observe(input.current)
  return ()=>watch.disconnect()
 },[])
 function insert(text,pos,show=false){
  if([...text].length>roomText)return notify('Shorten the message before adding a mention.')
  move.current=pos
  setCaret(pos);highlight(show?0:-1);setText(text)
  input.current?.focus()
 }
 function choose(id,complete=false){
  const x=members.find(x=>x.id===id)
  if(!x||problem)return
  const token='@'+mentionName(x,members)
  const start=complete?caret-term.length-1:tag?.id?tag.start:0
  const end=complete?caret:tag?.id?tag.end:0
  const rest=value.slice(end)
  const prefix=value.slice(0,start)+token+(/^\s/.test(rest)?'':' ')
  insert(prefix+rest,prefix.length+(/^\s/.test(rest)?1:0))
 }
 function mention(){
  if(tag?.id){
   const prefix=value.slice(0,tag.start)+'@'
   insert(prefix+value.slice(tag.end),prefix.length,true)
   return
  }
  const pos=input.current.selectionStart
  const left=value.slice(0,pos)
  const prefix=left+(!left||/\s$/.test(left)?'':' ')+'@'
  insert(prefix+value.slice(input.current.selectionEnd),prefix.length,true)
 }
 function send(){
  if(!value.trim()||problem||pending||over)return
  if(ask.error)return notify(ask.error)
  if(!ask.text)return
  const sent=change(d=>{
   if(!roomAsk(d,device,room.id,room.version,ask.id,value))return false
   if(d.drafts[draft]===value)delete d.drafts[draft]
   return true
  })
  if(!sent){notify('Check the room or the selected agent. Your draft is still here.');return}
  stay.current=true
  setCaret(0);highlight(-1)
 }
 return <section className="rc-chat grow" aria-label={'Room '+room.name}>
  <Top className="rc-head">
   <div className="grow headtitle"><strong className="row"><I n="hash"/><span className="ellipsis">{room.name}</span></strong>
    {room.topic&&<small className="ellipsis" title={room.topic}>{room.topic}</small>}
   </div>
   <Btn label="Room members" className="rc-count" aria-expanded={people} onClick={()=>see(!people)}>
    <span className="rc-faces">{members.slice(0,3).map(x=><span key={x.id}>{mark(x)}</span>)}</span>
    {count(room)}<I n="chevron" s={13}/>
   </Btn>
   {edit&&<Btn kind="outline" icon="plus" label="Invite agents" onClick={settings}><span className="optional">Invite</span></Btn>}
   {edit&&<Btn icon="sliders" label="Room settings" onClick={settings}/>}
  </Top>
  {people&&<div className="rc-members" aria-label="Members in this room">
    {members.map(x=><div className="row" key={x.id}>
     {mark(x)}
     <div className="grow member-label"><b className="ellipsis">{name(x)}</b><small>{label(x)} · {x.project} · {s.devices[x.host]?.name}{!s.live[x.host]?' · Offline':''}</small></div>
     <span className="rc-role ellipsis">{display(room,x)}</span>
     {x.id===room.reply&&<small className="rc-default">Replies by default</small>}
     <Btn icon="arrowNE" label={'Open session '+name(x)} onClick={()=>go('agents',x.id)}/>
    </div>)}
    {!members.length&&<p>No agents yet. You can still post a note.</p>}
    {edit&&<Btn kind="text" onClick={settings}>Manage roles</Btn>}
  </div>}
  <div className="row room-meta rc-actions">
   <span className="grow ellipsis">{room.paused?'Paused':waiting?'Review needed':working?'Waiting for '+name(working):'Room history'}</span>
   <Btn kind="quiet" aria-pressed={compact} onClick={()=>{setCompact(!compact);stay.current=true}}>{compact?'All messages':'Highlights'}</Btn>
   {writable&&<Btn kind="quiet" onClick={()=>change(d=>pauseRoom(d,device,room.id,room.revision,!room.paused))}>{room.paused?'Resume':'Pause'}</Btn>}
  </div>
  <div className="scroller grow room-scroll" ref={scroll} onScroll={e=>{
   const el=e.currentTarget
   stay.current=el.scrollHeight-el.clientHeight-el.scrollTop<58
   if(stay.current)showLatest(false)
  }}>
   <div className="room-history">
    <PastTeams room={room}/>
    {!room.posts.length&&!problem&&<div className="room-welcome">
     <b>Welcome to #{room.name}</b>
     <p>{!members.length?'Post a note or invite agents to the room.':room.reply?room.names[room.reply]+' replies by default. Use @ to ask someone else.':'Post a note or type @ to ask one agent.'}</p>
     <small>Members share new room messages. Each agent keeps its private session.</small>
     {!members.length&&edit&&<div><Btn kind="soft" icon="plus" onClick={settings}>Invite or create an agent</Btn></div>}
    </div>}
    <div role="log" className="room-thread" aria-live="polite">
     <History room={room} posts={room.posts} people={members} choose={choose} compact={compact}/>
    </div>
    {problem?<div className="room-issue" role="status">{problem}</div>:
     waiting?<ReviewPost key={pending.id} room={room} review={pending}/>:
     working?<div className="row room-activity" role="status">{mark(working)}
      {pending.stage==='queued'&&s.talkHold?.[working.id]?<><span className="grow">{name(working)} has paused messages. Your question is saved.</span>
       <Btn kind="soft" onClick={()=>change(d=>continueMessages(d,device,working.id))}>Continue messages</Btn></>:
       pending.stage==='queued'&&['waiting','paused'].includes(sessionStatus(s,device,working))?<><span className="grow">{name(working)} needs your attention.</span>
       <Btn kind="soft" onClick={()=>go('agents',working.id,{terminalOnly:true,host:'all'})}>Open session</Btn></>:
       pending.stage==='queued'&&!pending.keepDraft&&(talkDraft(s,working)||s.draftHolds?.includes(working.id))?<><span className="grow">Waiting for your draft in {name(working)}. It will stay intact.</span>
       <Btn kind="soft" onClick={()=>change(d=>releaseRoomDraft(d,device,room.id,pending.id))}>Deliver now</Btn></>:
       <span className="grow">{name(working)} {pending.stage==='queued'?'is finishing another turn.':'is preparing a reply…'}</span>}
      <Btn kind="text" onClick={()=>change(d=>cancelRoom(d,device,room.id,pending.id))}>Stop handoffs</Btn>
     </div>:room.notice&&<div className="room-issue" role="status">{room.notice}</div>}
   </div>
  </div>
  <div className="room-composer">
   {latest&&<Btn kind="outline" className="room-latest" onClick={bottom}>Latest ↓</Btn>}
   {previous&&writable&&<div className="row rc-draft">
    <span className="grow">Room changed. An earlier draft is private.</span>
    <Btn kind="text" onClick={()=>{change(d=>{const keep=d.drafts[draft]||''
     d.drafts[active+'review']=d.drafts[previous]+(keep?'\n'+keep:'')
     delete d.drafts[active+'message'];delete d.drafts[previous]});input.current?.focus()}}>Review draft</Btn>
   </div>}
   <div className="room-input">
    {!!names.length&&<div className="room-mentions" role="group" aria-label="Choose one agent">
     {names.map((x,i)=><button key={x.id} id={'mention-'+device+'-'+x.id} aria-current={cursor===i} onMouseDown={e=>e.preventDefault()} onClick={()=>choose(x.id,true)}>
      {mark(x)}<span>{mentionName(x,members)}</span><small>{display(room,x)} · {x.project} · {s.devices[x.host]?.name}</small>
     </button>)}
    </div>}
    <div className={'room-writing'+(tag?.id?' has-tag':'')}>
     <div className="room-mirror" aria-hidden="true" ref={mirror}><MentionText text={value} tag={tag}/>{'\u200b'}</div>
     <textarea rows={2} aria-label="Room message" aria-invalid={over} onScroll={sync} onSelect={e=>setCaret(e.target.selectionStart)} ref={input} value={value} disabled={!!problem}
     aria-activedescendant={names[cursor]?'mention-'+device+'-'+names[cursor].id:undefined}
     onChange={e=>{highlight(0);setCaret(e.target.selectionStart);setText(e.target.value)}} placeholder={pending?'Draft a follow-up…':recipient?'Ask '+name(recipient)+' or type @…':members.length?'Post a note or type @ to ask an agent…':'Write a note…'}
     onKeyDown={e=>{
      if(e.nativeEvent.isComposing)return
      if(names.length&&e.key==='Escape'){e.preventDefault();e.stopPropagation();highlight(-1);return}
      if(names.length&&['ArrowUp','ArrowDown'].includes(e.key)){
       e.preventDefault()
       const next=(cursor+names.length+(e.key==='ArrowUp'?-1:1))%names.length
       highlight(next)
       e.currentTarget.closest('.room-input').querySelector('.room-mentions')?.children[next]?.scrollIntoView({block:'nearest'})
       return
      }
      if(e.key==='Tab'&&names[cursor]&&!e.shiftKey){e.preventDefault();choose(names[cursor].id,true)}
      if(e.key==='Enter'&&!e.shiftKey){e.preventDefault();if(names[cursor])choose(names[cursor].id,true);else send()}
     }}/>
     </div>
     <div className="row">
      {!!members.length&&<button type="button" className="room-at" aria-label="Mention an agent" title="Mention an agent" disabled={!!problem} onMouseDown={e=>e.preventDefault()} onClick={mention}>@</button>}
      <span className="grow"/>
      {size>=roomText-200?<small role="status" className={over?'room-error':'room-visible'}>{over?'Shorten · ':''}{size.toLocaleString('en-US')} / 3,000</small>:
       reviewing?<small role="status" className="room-visible">Check recipients before sending</small>:
       ask.error&&!names.length?<small className="room-error" role="status">{ask.error}</small>:
       <small className="room-visible">{recipient&&!tag&&value.trim()?name(recipient)+' replies by default':'Shared in #'+room.name}</small>}
      <Btn kind="send" icon="arrowUp" label="Send to room" disabled={over||!!problem||!!pending||!ask.text||!!ask.error} onClick={send}/>
    </div>
   </div>
  </div>
 </section>
}
