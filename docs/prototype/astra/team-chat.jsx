import {TeamRoster} from './agent-levels'
import {TeamPreset} from './team-models.jsx'
import {modelPlan,settingLabel,uniqueTeamName} from './team-models.js'
import {VerifiedTeam} from './goals.jsx'
import {cleanGoal,teamWork,createTeam,existingTeam,proposeRoster} from './team-entry.js'
import {matchRole,otherFolders,readLevel,rolePrompt,sampleBrief,workplace} from './team-policy.js'
import {Question} from './private-question.jsx'
import React,{useEffect,useLayoutEffect,useRef,useState} from 'react'
import {accounts,agentPane,canWrite,profilesFor,uid} from './model.js'
import {assignmentMode,workLabel,agentLevel} from './delegation.js'
import {mailProblem} from './terminal-talk.js'
import {memberProgress,reportWait,reportWithout,continueMember,roomNeedsPickup,sampleRoomPickup,continueTeamRecipient} from './team-chat.js'
import {sessionProjects,sessionTitle} from './projects.js'
import {Btn,Empty,Field,I,MobileActions,Modal,ToolMark,Top,useDesk} from './ui'
import {agentReady,sessionById,sessionStatus} from './session-state.js'
import {resumeOffer} from './session-recovery.js'
import {hasPromptDraft,talkDraft,continueMessages} from './terminal-talk.js'
import {checkActive,copyRoomDraft,releaseRoomDraft,mentionName,roomMention,cancelRoom,deleteRoom,pauseRoom,reviewRoomPost,roomAsk,roomAudience,roomById,roomChoices,roomMembers,roomName as name,roomProblem,roomTarget,roomText,roomWriter,saveRoom} from './team-chat.js'

const mark=x=><span className="room-icon"><ToolMark name={x.tabs?agentPane(x)?.type:x.tool} s={18}/></span>
const label=x=>(x.tabs?agentPane(x)?.type:x.tool)+(x.account?' · '+accounts[x.account].name:'')
const emptyRole='Member'
const count=r=>r.members.length===1?'1 agent':r.members.length+' agents'
const display=(r,x)=>r.roles[x.id]||emptyRole
const teamBriefKey='desk:team-brief'
const exampleFor=s=>s.teamExample?
 s.sessions.some(x=>x.id==='open'&&x.title!=='Togle Open')?'Build Togle. Market & Design leads, Togle Opensource implements the app.':sampleBrief:
 s.sessions.some(x=>x.title==='Storefront')&&s.sessions.some(x=>x.title==='Release checks')?
 'Ship the release. Have Storefront lead and ask Release checks to verify the build.':'Build a checkout page with a developer and a reviewer.'

function NewAgent({add,cancel,preferred}){
 const {s,device}=useDesk()
 const projects=sessionProjects(s,device).folders.filter(f=>canWrite(s,f.host,device))
 const [folder,pick]=useState(projects.find(p=>preferred&&p.host===preferred.host&&p.account===preferred.account&&p.folder===(preferred.folder||preferred.project))?.key||projects[0]?.key)
 const p=projects.find(x=>x.key===folder)
 const profiles=p?profilesFor(p.host,p.account,s).filter(profile=>profile.mail==='connected'):[]
 const [profile,set]=useState(null)
 const chosen=profiles.find(x=>x.id===profile)||profiles[0]
 const [title,rename]=useState(null),[role,describe]=useState('')
 const text=title??(p?sessionTitle(s,p.host,p.folder):'')
 return <Modal title="New agent" className="room-editor" close={cancel} footer={<>
  <Btn onClick={cancel}>Back</Btn>
  <Btn kind="primary" disabled={!p||!chosen||!text.trim()||!canWrite(s,p.host,device)}
   onClick={()=>add({id:uid(),title:text.trim(),profile:chosen.id,tool:chosen.tool,host:p.host,account:p.account,project:p.key,folder:p.folder},role.trim())}>Add to team</Btn>
 </>}>
  <div className="rows room-form room-settings">
   <Field title="Agent name"><input data-start maxLength={80} value={text} onFocus={e=>e.target.select()} onChange={e=>rename(e.target.value)}/></Field>
   <Field title="Project folder"><select value={folder||''} onChange={e=>{pick(e.target.value);set(null)}}>
    {projects.map(f=><option key={f.key} value={f.key}>{f.folder} · {f.account} · {s.devices[f.host].name}</option>)}
   </select></Field>
   <Field title="Agent profile"><select value={chosen?.id||''} onChange={e=>set(e.target.value)}>
    {profiles.map(x=><option key={x.id} value={x.id}>{x.tool} · {x.label||x.id}</option>)}
   </select></Field>
   <Field title="Role in this team"><input maxLength={40} placeholder="Reviewer" value={role} onChange={e=>describe(e.target.value)}/></Field>
   <small>{chosen?'Saving the team will start this agent in Sessions. It keeps its terminal and project when it leaves the team.':'Choose a project with an available agent profile.'}</small>
  </div>
 </Modal>
}
export function RoomSetup({id,invite,inspect,lead,brief,run,target,account,draftKey,onSaved,plain}){
 const {s,close,go,device}=useDesk()
 if(device!=='desk')return <Modal title="Team settings" close={close}>Manage teams on your computer.</Modal>
 if(invite)return <ChooseRoom invite={invite}/>
 const r=roomById(s,id)
 if(id&&!r)return <Modal title="Team unavailable" close={close}>Open the team list again.</Modal>
 // A blank New team action can resume the draft from Teams. Never copy it
 // into a different session, account, team settings or a request from Geni.
 const resume=!r&&!lead&&!target&&!account&&!run&&!draftKey&&brief==null&&s.drafts[teamBriefKey]?.trim()
 return <RoomForm room={r} ordinary={plain} inspect={inspect} lead={lead} initial={resume?s.drafts[teamBriefKey]:brief} run={run} target={target} account={account}
  draftKey={resume?teamBriefKey:draftKey} onSaved={onSaved} close={close} open={key=>inspect?close():go('rooms',key)}/>
}
function ChooseRoom({invite}){
 const {s,close,go}=useDesk()
 const [selected,choose]=useState(null)
 const x=sessionById(s,invite)
 const r=roomById(s,selected)
 if(!x||selected&&!r)return <Modal title="Team unavailable" close={close}>Open the team list again.</Modal>
 if(selected!==null)return <RoomForm room={r} invite={r?invite:undefined} lead={r?undefined:invite} close={close} open={key=>go('rooms',key)}/>
 return <Modal title={'Add '+name(x)+' to a team'} close={close}>
  <div className="rows room-form">
   <Btn icon="plus" kind="soft" onClick={()=>choose('')}>New team</Btn>
   {s.rooms.map(r=><Btn key={r.id} icon="hash" onClick={()=>r.members.includes(invite)?go('rooms',r.id):choose(r.id)}
    disabled={r.members.length>=roomMembers&&!r.members.includes(invite)}>{r.name} · {r.members.includes(invite)?'Open team':count(r)}</Btn>)}
  </div>
 </Modal>
}
function RoomForm({room,invite,close,open,inspect,lead,ordinary=false,initial='',run=false,target,account,draftKey,onSaved}){
 const {s,device,change,notify,show}=useDesk()
 const [id]=useState(()=>room?.id||uid())
 const [revision]=useState(room?.revision||0)
 const [anchor]=useState(()=>lead&&sessionById(s,lead))
 const [first]=useState(()=>initial?proposeRoster(s,device,initial,{lead,account}):null)
 const [title,rename]=useState(room?.name||first?.name||(anchor?uniqueTeamName(s,anchor.project.split(/[\\/]/).at(-1).slice(0,50)):''))
 const [topic,describe]=useState(room?.topic||initial)
 const [members,pick]=useState(()=>[...(room?.members||first?.members||(lead?[lead]:[])),...(invite?[invite]:[])])
 const [reply,setReply]=useState(room?.reply||first?.reply||lead||'')
 const [roles,role]=useState(room?.roles||first?.roles||(lead?{[lead]:'Lead'}:{}))
 const [levels,level]=useState(room?.levels||first?.levels||(lead?{[lead]:0}:{}))
 const [preset,selectPreset]=useState(room?.preset||'auto')
 const [models,configure]=useState(room?.models||{})
 const [prompts,prompt]=useState(()=>Object.fromEntries(Object.entries(room?.prompts||{}).filter(([k,v])=>v!==rolePrompt(room,k))))
 const [brief,setBrief]=useState('')
 const [unresolved,resolve]=useState(first?.unresolved||[])
 const [continueOnSave,planContinue]=useState({})
 const [unused,unmatched]=useState(first?.unused||[])
 const [error,warn]=useState(first?.unresolved?.length?'':first?.error||'')
 const [replacing,replace]=useState(null)
 const [omitted,omit]=useState([])
 const [allowed,allow]=useState([])
 const [manual,customize]=useState(!!room)
 const [suggested,generated]=useState(!!first?.members)
 const [start,startWithGoal]=useState(!!run&&!target)
 const [dest]=useState(()=>target&&existingTeam(s,initial,target))
 const [missing,missingRoles]=useState(first?.missing||[])
 const [fresh,create]=useState(first?.fresh||[])
 const [source]=useState(()=>s.drafts[draftKey])
 const editing=manual||suggested||!!lead
 const [lastBrief,remember]=useState(initial)
 const [another,chooseAnother]=useState(false)
 const [checking,verify]=useState(!ordinary&&!room&&!target&&!!teamWork(initial).verified)
 const [plain,setPlain]=useState(ordinary)
 const [confirmClose,guard]=useState(false)
 const [pending,delay]=useState('')
 const locked=checkActive(s,room)||!!room?.pending?.jobs
 const staleSuggestions=!room&&manual&&suggested&&topic.trim()!==lastBrief.trim()
 const reuse=!room&&!lead&&!manual&&!another&&existingTeam(s,topic,target)
 const repeat=!!reuse&&!!topic.trim()
 function suggest(text){
  remember(text)
  if(!plain&&teamWork(text).verified){verify(true);return}
  draft(text)
 }
 useEffect(()=>{
  if(!pending)return
  const timer=setTimeout(()=>{delay('');if(!manual)suggest(pending)},230)
  return ()=>clearTimeout(timer)
 },[pending,manual])
 const dirty=useRef(false)
 function dismiss(){
  if(!dirty.current){close();return}
  guard(true)
 }
 const [adding,newAgent]=useState(false),[remove,confirm]=useState(false)
 const [filter,search]=useState('')
 const choices=roomChoices(s,device)
 const find=k=>choices.find(x=>x.id===k)||fresh.find(x=>x.id===k)
 const remote=members.some(k=>find(k)?.host&&find(k).host!=='pc')
 const names=k=>find(k)?name(find(k)):room?.names[k]||'Unavailable'
 const continuing=members.filter(k=>continueOnSave[k])
 const changedSession=members.find(k=>continueOnSave[k]?
  resumeOffer(s,device,find(k))?.source!==continueOnSave[k]:
  find(k)?.closed&&!room?.members.includes(k))
 const changed=!!room&&(members.length!==room.members.length||members.some(k=>!room.members.includes(k)))
 const stale=(room?.revision||0)!==revision
 const duplicate=s.rooms.some(r=>r.id!==id&&r.name.toLowerCase()===title.trim().toLowerCase())
 const full=!room&&s.rooms.length>=50
 const ids=f=>Object.fromEntries(members.map(k=>[k,f(k)]))
 const spec={id,name:title,topic,preset,models,members,roles:ids(k=>roles[k]?.trim()||'Member'),levels:ids(k=>levels[k]??1),names:ids(names),prompts,reply}
 const badLevel=members.some(k=>readLevel(spec.levels[k])===null)
 const badPrompt=members.some(k=>prompts[k]!==undefined&&(!prompts[k].trim()||[...prompts[k]].length>8000))
 const leads=members.filter(k=>readLevel(spec.levels[k])===0)
 const responder=leads.length===1?leads[0]:leads.length&&!leads.includes(reply)?'':reply
 spec.reply=responder
 const invalid=badLevel?'Enter a whole number starting at 0.':badPrompt?'Each agent needs a role prompt.':leads.length>1&&!responder?'Choose which Level 0 agent should answer.':''
 const blocked=work=>work?.team===id&&work.peers.some(([k],i,chain)=>i&&!(Number(spec.levels[chain[i-1][0]])<Number(spec.levels[k])))
 const held=(s.talkLog||[]).filter(q=>['queued','offline'].includes(q.state)&&blocked(q.assignment)).length+
   (room?.pending?.stage==='queued'&&blocked(room.posts.find(p=>p.id===room.pending.id)?.assignment)?1:0)
 function draft(text){
  planContinue({})
  omit([]);allow([])
  if(!room&&!text.trim()){
   warn('');generated(false);missingRoles([]);create([]);resolve([]);unmatched([])
   rename(anchor?uniqueTeamName(s,anchor.project.split(/[\\/]/).at(-1).slice(0,50)):'')
   pick(lead?[lead]:[]);role(lead?{[lead]:'Lead'}:{});level(lead?{[lead]:0}:{});setReply(lead||'')
   return
  }
  const p=proposeRoster(s,device,text,{lead,account,previous:room?spec:null,extra:room?fresh:[]})
  resolve(p.unresolved||[]);unmatched(p.unused||[])
  if(p.error&&!p.unresolved?.length){warn(p.error);if(!room)generated(false);return}
  warn('');rename(p.name);pick(p.members);setReply(p.reply);role(p.roles);level(p.levels)
  create(room?[...fresh,...p.fresh]:p.fresh);missingRoles(p.missing);generated(true)
 }
 function type(text,defer=false){
  dirty.current=true
  describe(text);chooseAnother(false)
  delay(defer&&!manual?text:'')
  if(!room&&!manual&&(!text||!defer))suggest(text)
 }
 function edit(){
  dirty.current=true;customize(true);delay('')
  if(!room)warn('')
 }
 const update=(what,k,v)=>{
  edit()
  const set={roles:role,levels:level,prompts:prompt,models:configure}[what]
  set(prev=>({...prev,[k]:v}))
 }
 const owner=find(responder)
 const notFound=unused.filter(n=>!members.some(k=>names(k).toLowerCase().includes(n.toLowerCase())))
 const outside=room?[]:otherFolders(members.map(find),owner)
 const valid=!pending&&!unresolved.length&&!changedSession&&!staleSuggestions&&editing&&(!error||room)&&topic.length<=500&&!invalid&&
  outside.every(o=>allowed.includes(o.key))&&(!start||topic.trim()&&responder&&!missing.length)&&
  !!modelPlan(spec,find)&&!full&&roomWriter(s,device)&&!stale&&!duplicate&&title.trim()&&!title.trim().startsWith('#')&&members.every(k=>find(k)&&canWrite(s,find(k).host,device))
 function drop(k){
  edit();missingRoles([])
  planContinue(Object.fromEntries(Object.entries(continueOnSave).filter(([id])=>id!==k)))
  pick(members.filter(x=>x!==k))
  if(reply===k)setReply('')
  create(fresh.filter(x=>x.id!==k))
 }
 function offerFor(x){
  const offer=resumeOffer(s,device,x)
  if(!offer||offer.problem)return offer
  const problem=mailProblem(s,x)
  return problem?{problem}:offer
 }
 function addExisting(x,offer,item){
  if(x.closed){
   if(!offer?.source)return
   planContinue({...continueOnSave,[x.id]:offer.source})
  }
  if(item){chooseMatch(item,x);return}
  edit();missingRoles([]);pick([...members,x.id]);search('')
 }
 function chooseMatch(item,x,what){
  edit()
  resolve(unresolved.filter(row=>row.key!==item.key))
  if(!x){omit([...omitted,item.name]);return}
  const kind=matchRole(item,''),lead=kind==='Lead',review=kind==='Reviewer'
  const title=kind||what||'Member'
  pick([...members.filter(k=>k!==item.replaceId),x.id])
  role({...roles,[x.id]:item.replaceId?roles[item.replaceId]:title})
  level({...levels,[x.id]:item.replaceId?levels[item.replaceId]:lead||review?0:1})
  if(lead||!members.length)setReply(x.id)
 }
 function add(x,what){
  if(replacing){chooseMatch(replacing,x,what);create([...fresh,x]);replace(null);newAgent(false);return}
  edit();missingRoles([])
  create([...fresh,x]);pick([...members,x.id]);role({...roles,[x.id]:what});newAgent(false)
 }
 function save(existing){
  if(!existing&&!valid)return
  const form={...spec,fresh,revision,omitted,continueOnSave}
  const ok=change(d=>{
   if(draftKey&&d.drafts[draftKey]!==source)return false
   const saved=existing?roomAsk(d,device,existing.id,existing.version,existing.reply,cleanGoal(topic),Date.now(),id+'-reuse'):
    room?saveRoom(d,device,form,id):createTeam(d,device,form,id,start?topic:null)
   if(saved&&draftKey)delete d.drafts[draftKey]
   return saved
  })
  if(!ok){notify('Check the team, your draft and agent availability. Nothing was sent.');return}
  onSaved?.()
  open(existing?.id||id)
 }
 if(confirmClose)return <Modal key="discard" title="Discard team edits?" close={()=>guard(false)} footer={<>
   <Btn kind="text" onClick={close}>Discard edits</Btn><Btn kind="primary" onClick={()=>guard(false)}>Keep editing</Btn>
  </>}><p>Your edits haven’t been saved. Existing sessions and teams are unchanged.</p></Modal>
 if(checking)return <VerifiedTeam text={cleanGoal(topic)} account={anchor?.account||account} anchor={anchor} draftKey={draftKey} onSaved={onSaved}
  onRegular={text=>{setPlain(true);verify(false);describe(text);if(!manual){remember(text);draft(text)}}}/>
 if(target&&dest){
  const to=roomById(s,dest.id)
  const reason=!to||to.version!==dest.version?'This team changed. Open the request again.':
   roomProblem(s,device,to)||(to.pending?'A request is in progress. Your draft will stay here.':
   !to.reply?'This team has no default responder. Choose a member in the team.':'')
  return <Modal title={'Message #'+dest.name} close={close} className="room-editor" footer={<>
   <Btn onClick={close}>Cancel</Btn>
   <Btn kind="primary" onClick={()=>save(to)} disabled={!!reason||!topic.trim()||topic.length>roomText}>Send to #{dest.name}</Btn>
  </>}>
   <div className="room-form rows">
    <Field title="Team message"><textarea data-start rows={3} value={topic} onChange={e=>describe(e.target.value)}/></Field>
    <small>{to?.reply?to.names[to.reply]+' will answer. ':''}{dest.members.length>(to?.reply?1:0)&&
     (to?.reply?'Also visible to ':'Visible to ')+dest.members.filter(k=>k!==to?.reply).map(k=>dest.names[k]).join(', ')+'.'}</small>
    {reason&&<p role="status">{reason}</p>}
    {topic.length>roomText&&<p role="alert">Shorten your message · {topic.length} / {roomText}</p>}
   </div>
  </Modal>
 }
 if(adding)return <NewAgent preferred={replacing?owner:null} add={add} cancel={()=>{replace(null);newAgent(false)}}/>
 if(remove)return <Modal title={'Delete #'+room.name+'?'} close={close} footer={<>
  <Btn onClick={()=>confirm(false)}>Cancel</Btn>
  <Btn kind="primary" disabled={stale} onClick={()=>{if(change(d=>deleteRoom(d,device,id,revision)))open()}}>Delete team</Btn>
 </>}>
  <p>This removes the team, its messages, drafts and pending handoffs. Agent sessions, their own histories and running work stay in place.</p>
 </Modal>
 const options=choices.filter(x=>!members.includes(x.id)&&(name(x)+' '+x.project+' '+s.devices[x.host].name+' '+label(x)).toLowerCase().includes(filter.trim().toLowerCase()))
 return <Modal title={room?'Team settings':lead?'New team with '+(anchor?.title||'this agent'):'New team'} className="room-editor" close={dismiss} footer={<>
  {room?<Btn kind="text" className="room-delete" disabled={locked} onClick={()=>confirm(true)}>Delete team…</Btn>:
   !!topic.trim()&&editing&&!repeat?<label className="team-kickoff"><input type="checkbox" checked={start} onChange={e=>startWithGoal(e.target.checked)}/>Send goal to {responder?names(responder):'the lead'}</label>:null}
  <span className="grow"/><Btn onClick={close}>Cancel</Btn>
  {repeat?(start&&reuse.reply?<Btn kind="primary" disabled={!!reuse.pending||!!roomProblem(s,device,reuse)} onClick={()=>save(reuse)}>Send to #{reuse.name}</Btn>:
   <Btn kind="primary" onClick={()=>open(reuse.id)}>Open #{reuse.name}</Btn>):
   <Btn kind="primary" disabled={!valid} onClick={()=>save()}>{room?'Save changes':start?'Create and start':'Create team'}</Btn>}
 </>}>
  <div className="rows room-form room-settings">
   {!room&&<div className="team-brief">
    <div className="row wrap"><label className="grow" htmlFor="team-intent">What should this team do?</label>
     {!topic&& !manual&&!lead&&<button className="team-example" onClick={()=>type(exampleFor(s))}>Use an example</button>}
    </div>
    <textarea id="team-intent" rows={editing?2:3} data-start value={topic} onChange={e=>type(e.target.value,e.nativeEvent.isComposing||Math.abs(e.target.value.length-topic.length)===1)}
     placeholder={lead?'Review my changes with a second agent…':'Build a checkout page with a designer and two developers…'}/>
    {topic.length>500&&<p role="alert">Shorten the description · {topic.length} / 500</p>}
    {error&&<p role="alert">{error}</p>}
    {!editing&&<div className="row wrap"><small className="grow">Describe the work. We’ll suggest agents and roles.</small>
     <button className="team-example" onClick={edit}>Choose manually</button></div>}
    {lead&&<small>{anchor?.title} stays in its project. Its private draft and history stay out of the team.</small>}
    {lead&&!topic&&s.rooms.some(r=>!r.members.includes(lead))&&<button className="team-example" onClick={()=>show('roomSetup',{invite:lead})}>Join an existing team</button>}
    {repeat&&<div className="team-match row wrap"><span className="grow">You have #{reuse.name} · {count(reuse)}</span>
     <Btn kind="text" onClick={()=>chooseAnother(true)}>Create another team</Btn></div>}
    {staleSuggestions&&<div className="team-match row wrap"><span className="grow">The roster still reflects your earlier goal.</span>
     <Btn kind="text" onClick={()=>remember(topic)}>Keep these agents</Btn>
     <Btn kind="text" onClick={()=>{customize(false);prompt({});configure({});setPlain(false);if(teamWork(topic).verified)verify(true);else draft(topic);remember(topic)}}>Suggest again</Btn></div>}
    {editing&&!repeat&&!unresolved.length&&members.length<=2&&!!topic.trim()&&<label className="independent"><input type="checkbox" checked={false} disabled={!!pending} onChange={()=>verify(true)}/>Independent review <small>Fix and check with two new sessions</small></label>}
    {target&&!reuse&&!manual&&<small>Couldn’t find #{target}. You can create a new team here.</small>}
   </div>}
   {editing&&!repeat&&<>
   {room&&!locked&&<details className="team-suggest"><summary>Add agents by describing what you need</summary>
    <textarea aria-label="Describe team changes" value={brief} rows={2} maxLength={500} placeholder="Add a tester" onChange={e=>setBrief(e.target.value)}/>
    <Btn kind="soft" onClick={()=>draft(brief)}>Preview additions</Btn>
    {error&&<p role="alert">{error}</p>}</details>}
   <div className="team-head" onChangeCapture={edit}>
   <Field title="Team name"><input data-start={!!room||undefined} maxLength={60} placeholder="release" value={title} onChange={e=>rename(e.target.value.replace(/^#+/,''))}/></Field>
   {leads.length===1?<small><b>{names(responder)}</b> answers unless you mention someone else.</small>:!!members.length&&<Field title="Who replies by default?"><select aria-label="Who replies by default?" value={responder} onChange={e=>setReply(e.target.value)}>
    <option value="">Only when @mentioned</option>
    {(leads.length?leads:members).map(k=><option key={k} value={k}>{names(k)}{roles[k]?' · '+roles[k]:''}</option>)}
   </select></Field>}
   </div>
   {room&&<Field title="Team goal"><textarea onChangeCapture={()=>{dirty.current=true}} rows={2} maxLength={500} placeholder="What will you work on together?" value={topic} onChange={e=>describe(e.target.value)}/></Field>}
   <div className="row wrap"><b className="grow">Agents · {members.length}</b>{!!members.length&&<TeamPreset value={preset} choose={v=>{dirty.current=true;selectPreset(v)}}/>}
    {!unresolved.length&&<Btn icon="plus" kind="soft" disabled={locked||members.length>=roomMembers} onClick={()=>newAgent(true)}>New agent</Btn>}
   </div>
   {!!omitted.length&&<small>Left out of this goal · {omitted.join(', ')}</small>}
   {!!notFound.length&&<small>No agent matches · {notFound.join(', ')}</small>}
   {outside.map(({x,folder,key})=><div key={x.id} className="team-match rows">
    <b>{name(x)} works in {folder}. This team uses {workplace(owner)}.</b>
    <div className="row wrap"><label className="grow"><input type="checkbox" checked={allowed.includes(key)}
      onChange={e=>allow(e.target.checked?[...allowed,key]:allowed.filter(a=>a!==key))}/> Use {folder} {topic.trim()?'for this goal':'in this team'}</label>
     {!x.folder&&<Btn kind="text" onClick={()=>{replace({replaceId:x.id});newAgent(true)}}>New agent in {workplace(owner)}</Btn>}</div>
   </div>)}
   {unresolved.map(item=>{
    const stopped=item.stopped&&find(item.stopped),offer=stopped&&offerFor(stopped)
    return <div className="team-match rows" key={item.key}>
    <div className="row wrap"><b>{item.name}</b><small className="grow">{item.reason}</small>
     <Btn kind="text" onClick={()=>chooseMatch(item,null)}>Leave out</Btn></div>
    {stopped&&<div className="row wrap"><small className="grow">{name(stopped)} · {label(stopped)} · {stopped.project} · {s.devices[stopped.host].name}</small>
     {offer?.source&&<Btn kind="outline" disabled={members.length>=roomMembers||members.includes(stopped.id)}
      onClick={()=>addExisting(stopped,offer,item)}>Continue on save</Btn>}
     {offer?.problem&&<small>{offer.problem}</small>}</div>}
    <div className="row wrap"><select style={{minWidth:0,flex:1}} disabled={members.length>=roomMembers} aria-label={'Choose a session for '+item.name} value="" onChange={e=>{
     const x=find(e.target.value)
     if(x&&!members.includes(x.id))chooseMatch(item,x)
    }}><option value="" disabled>Choose a session…</option>
     {item.candidates.map(k=>find(k)).filter(x=>x&&!members.includes(x.id)&&!x.archived&&!x.closed&&canWrite(s,x.host,device)&&!mailProblem(s,x)).map(x=>
      <option key={x.id} value={x.id}>{name(x)} · {label(x)} · {x.project} · {s.devices[x.host]?.name}</option>)}
    </select>
    <Btn kind="text" disabled={members.length>=roomMembers} onClick={()=>{replace(item);newAgent(true)}}>New agent</Btn></div>
   </div>})}
   {missing.length>0&&<p className="warning">No matching session for {missing.join(', ')}. Add an agent or keep the smaller team.</p>}
   {changedSession?<p role="alert">{names(changedSession)} changed. Remove this session and choose it again.</p>:
    !!continuing.length&&<small role="status">Will continue when saved · {continuing.map(names).join(', ')}. Private drafts stay in their original sessions.</small>}
   {!!members.length&&<>
    <TeamRoster locked={locked} spec={spec} find={find} remove={drop} update={update} inspect={inspect}/>
    <small>Open an agent to edit its model, effort or instructions. Level 0 is highest. Assign work to larger numbers. Peers can discuss.</small>
    {start&&!responder&&<small role="alert">Choose who gets the first message.</small>}
    {!modelPlan(spec,find)&&<small role="alert">Update the unavailable model or effort before saving.</small>}
    {locked&&<small>Finish or stop this goal to change members or delete the team. Work already started keeps its model and instructions.</small>}
    {!!held&&<p className="warning" role="status">{held} waiting {held===1?'assignment':'assignments'} will be held.</p>}
    {invalid&&<p className="warning" role="alert">{invalid}</p>}
    {members.some(k=>s.rooms.some(t=>t.id!==id&&t.members.includes(k)))&&<small>Reused sessions may remember other teams. Use New agent for a separate conversation.</small>}
   </>}
   {!locked&&members.length<roomMembers&&<details className="rc-add" open={!suggested||!!invite||!members.length}><summary>Add an existing agent</summary><div className="rc-choices">
    <div className="row"><I n="search" s={15}/><input aria-label="Find an agent" placeholder="Invite an existing agent…" value={filter} onChange={e=>search(e.target.value)}/></div>
    <div className="scroller">{options.map(x=>{
     const offer=offerFor(x),detail=label(x)+' · '+x.project+' · '+s.devices[x.host]?.name
     const problem=offer?.problem||mailProblem(s,x)||(!s.live[x.host]?'Offline':'')
     return <button key={x.id} aria-label={(offer?.source?'Continue on save and invite ':'Invite ')+name(x)}
      aria-description={problem?detail+' · '+problem:detail}
      onClick={()=>addExisting(x,offer)} disabled={!agentReady(s,x)||!canWrite(s,x.host,device)||!!problem||x.closed&&!offer?.source}>
      {mark(x)}<span className="agent-title">{name(x)}</span><small>{detail}{problem&&' · '+problem}</small>
      {offer?.source?<b>Continue on save</b>:<I n="plus" s={15}/>}
     </button>
    })}
    {!options.length&&<small>{filter?'No matching sessions.':'No other available agents.'}</small>}</div>
   </div></details>}

   <small>Only members see new team messages. Their private chats stay separate. {fresh.length?'New agents start when you save.':start?'The first message goes to the lead.':'Inviting agents sends no messages.'}</small>
   {members.map(find).filter(x=>x?.account==='personal').map(x=><p className="warning" key={x.id}>{name(x)} uses your Personal account and can read new messages in this team.</p>)}
   {remote&&<p className="note"><I n="shield"/>When asked, agents on other computers receive recent team messages. Private terminal history stays on its computer.</p>}
   {changed&&<p className="warning">Changing members starts a fresh conversation. Only you keep earlier messages. A started answer stays there. Unsent questions can be copied into a new draft.</p>}
   {stale&&<p role="alert">Team changed. Reopen its settings.</p>}
   {full&&<p role="alert">This computer has reached its limit of 50 teams.</p>}
   {duplicate&&<p role="alert">Choose a different team name.</p>}
   </>}
  </div>
 </Modal>
}
function FirstTeam({manage,create}){
 const {s,device,change}=useDesk()
 const draft=s.drafts[teamBriefKey]||''
 const edit=text=>change(d=>{if(text)d.drafts[teamBriefKey]=text;else delete d.drafts[teamBriefKey]})
 const long=draft.length>500
 return <section className="team-first grow">
  <header className="row"><h2 className="grow">Teams</h2><MobileActions sessions/></header>
  <div className="rc-empty grow scroller">
   {manage?<div className="team-start">
    <span className="team-mark"><I n="team" s={28}/></span>
    <h2><label htmlFor="team-start-brief">What should your team do?</label></h2>
    <p>Describe the work. Togle will suggest a lead and teammates. You can change who does what before anyone starts.</p>
    <div className="team-start-input">
     <textarea id="team-start-brief" value={draft} rows={3} placeholder="Have one agent build the checkout page and another review it…"
      aria-invalid={long} onChange={e=>edit(e.target.value)} onKeyDown={e=>{
       if(!e.nativeEvent.isComposing&&e.key==='Enter'&&(e.ctrlKey||e.metaKey)&&!long){e.preventDefault();create()}
      }}/>
     <div className="row wrap">
      {long?<small role="alert">Shorten the description · {draft.length} / 500</small>:
       !draft?<button className="team-example" onClick={()=>edit(exampleFor(s))}>Use an example</button>:
       <small>Nothing sent</small>}
      <span className="grow"/>
      <Btn kind="primary" disabled={long} onClick={create}>{draft.trim()?'Review team':'New team'}<I n="arrowRight" s={15}/></Btn>
     </div>
    </div>
   </div>:<Empty icon="team" title="No teams yet" text={device==='desk'?'Connect to your computer to create a team.':'Create a team on your computer. Its conversation will appear here.'}/>}
  </div>
 </section>
}
export function Teams(){
 const {s,device,v,show,select,narrow}=useDesk()
 const list=s.rooms||[]
 const r=roomById(s,v.roomId)||list[0]
 const create=()=>show('roomSetup')
 const manage=device==='desk'&&roomWriter(s,device)
 if(!r)return <div className="rc-page"><FirstTeam manage={manage} create={create}/></div>
 return <div className="rc-page">
  {(!narrow||!v.detail)&&<aside className="rc-list" aria-label="Team list">
   <header className="row"><h2 className="grow">Teams</h2>
    {device==='desk'&&<Btn label="New team" icon="plus" kind="outline" disabled={!manage} onClick={create}><span>New team</span></Btn>}
    <MobileActions sessions/>
   </header>
   <div className="scroller grow">
    {list.map(x=>{
     const last=x.highlights?x.posts.findLast(p=>!p.to||!p.from):x.posts.at(-1)
     return <button className="rc-channel" key={x.id} aria-current={x===r?'page':undefined}
      aria-label={'Open team '+x.name} onClick={()=>select('roomId',x.id)}>
      <span className="row"><I n="hash"/><b className="grow ellipsis">{x.name}</b>
       {x.pending&&<i className={x.pending.stage==='review'?'hold':''}/>}<small>{x.members.length||''}</small></span>
      <span className="ellipsis">{x.paused?'Paused':x.pending?.stage==='review'?'Review a handoff':x.highlights&&x.pending?.jobs?
       x.pending.jobs.filter(j=>j.state==='done').length+' of '+x.pending.jobs.length+' replies':last?(last.from?x.names[last.from]:'You')+' · '+last.text:x.topic||'No messages yet'}</span>
     </button>
    })}
   </div>
   <small className="row"><I n="monitor" s={15}/>{s.devices.pc.name}</small>
  </aside>}
  {(!narrow||v.detail)&&<RoomChat room={r} key={r.id+':'+r.audience}/>}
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
 const state={held:'Held',received:'Received',queued:'Waiting for a fresh turn',withdrawn:'Withdrawn'}[item.receipt]
 if(!item.from)return <div className="room-own"><div className="room-question"><MentionText text={item.text} tag={item.tag}/></div>
   {item.omitted?.length>0&&<small>Left out of this goal · {item.omitted.join(', ')}</small>}
   <small>{to?(item.tag?'':name(to)+' · ')+state:'Posted'}</small>{item.receipt==='withdrawn'&&<CopyQuestion room={room} row={item}/>}</div>
 if(!from)return null
 return <article className="room-post">
  {mark(from)}
  <div className="grow">
   <div className="row room-who"><b>{name(from)}</b><small className="rc-role">{item.role||display(room,from)}{from.host!=='pc'?' · '+s.devices[from.host]?.name:''}</small>
    {item.action&&<small className="room-receipt">{item.action==='assign'?'Assigned':'Asked'}</small>}{state&&state!=='Received'&&<small className="room-receipt">· {state}</small>}
    <Question room={room} item={item} text={item.text} label={'Ask privately about '+name(from)}/>
    <Btn kind="quiet" icon="reply" size={14} label={'Reply to '+name(from)+' in the team'} onClick={()=>choose(from.id)}/>
   </div>
   <p>{to&&<span className="room-to">@{mentionName(to,people)} </span>}{item.text}</p>
   {item.partial&&<details><summary>Earlier report</summary><p>{item.partial}</p></details>}
   {item.assignment&&(room.pending?.id===item.id||item.mode==='automatic'||!!to?.yolo?.enabled)&&
    <small className="work-origin">{workLabel(item.assignment,room.pending?.id===item.id?assignmentMode(s,item.assignment):item.mode||assignmentMode(s,item.assignment))}</small>}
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
  const fold=item=>item?.to&&item.from&&item.request===first.request&&(item.receipt==='received'||room.highlights&&room.pending?.jobs&&item.request===room.request)
  if(!fold(first)){rows.push(show(first));continue}
  const group=[first]
  while(fold(posts[i+1]))group.push(posts[++i])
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
 const [compact,setCompact]=useState(!!room.highlights)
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
 const stopped=pending?.stage==='queued'&&working?.closed&&resumeOffer(s,device,working)
 const waitingCheck=roomNeedsPickup(s,room)
 function resume(){
  if(!change(d=>continueTeamRecipient(d,device,room.id,pending.id,working.id,stopped.source)))
   notify('Open the original session to check what changed. Your question is saved.')
 }
 const reportDelay=reportWait(s,room,device)
 const draftOnly=working&&!pending?.keepDraft&&talkDraft(s,working)
 const here=draftOnly&&hasPromptDraft(s,working,device)
 const openLead=()=>go('agents',request.to,{terminalOnly:true,host:'all'})
 const keepDraft=()=>change(d=>releaseRoomDraft(d,device,room.id,pending.id))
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
  if(!sent){notify('Check the team or the selected agent. Your draft is still here.');return}
  stay.current=true
  setCaret(0);highlight(-1)
 }
 return <section className="rc-chat grow" aria-label={'Team '+room.name}>
  <Top className="rc-head">
   <div className="grow headtitle"><strong className="row"><I n="hash"/><span className="ellipsis">{room.name}</span></strong>
    {room.topic&&<small className="ellipsis" title={room.topic}>{room.topic}</small>}
   </div>
   <Btn label="Team members" className="rc-count" aria-expanded={people} onClick={()=>see(!people)}>
    <span className="rc-faces">{members.slice(0,3).map(x=><span key={x.id}>{mark(x)}</span>)}</span>
    {count(room)}<I n="chevron" s={13}/>
   </Btn>
   {room.goalId&&s.goals.some(g=>g.id===room.goalId)&&<Btn kind="soft" icon="tasks" onClick={()=>show('goalDetails',{id:room.goalId})}>View plan</Btn>}
   {edit&&<Btn kind="outline" icon="plus" label="Invite agents" disabled={checkActive(s,room)} onClick={settings}><span className="optional">Invite</span></Btn>}
   {edit&&<Btn icon="sliders" label="Team settings" onClick={settings}/>}
  </Top>
  {people&&<div className="rc-members" aria-label="Members in this team">
    {members.map(x=><div className="row" key={x.id}>
     {mark(x)}
     <div className="grow member-label"><b className="ellipsis">{name(x)}</b><small>{label(x)} · {x.project} · {s.devices[x.host]?.name}{!s.live[x.host]?' · Offline':''}</small></div>
     <span className="rc-role ellipsis" title={settingLabel(room.settings?.[x.id])}>{display(room,x)} · {agentLevel(room,x)===null?'Update required':'Level '+agentLevel(room,x)}</span>
     {x.id===room.reply&&<small className="rc-default">Replies by default</small>}
     {edit&&<Btn icon="sliders" label={'Edit role for '+name(x)} onClick={()=>show('roomSetup',{id:room.id,inspect:x.id})}/>}
     <Btn icon="arrowNE" label={'Open session '+name(x)} onClick={()=>go('agents',x.id)}/>
    </div>)}
    {!members.length&&<p>No agents yet. You can still post a note.</p>}
    {edit&&<Btn kind="text" onClick={settings}>Manage roles</Btn>}
  </div>}
  <div className="row room-meta rc-actions">
   <span className="grow ellipsis">{room.paused?'Paused':waiting?'Review needed':pending?.jobs?
    pending.jobs.filter(j=>j.state==='done').length+' of '+pending.jobs.length+' replies':working?'Waiting for '+name(working):'Team history'}</span>
   {(!room.highlights||new Set(room.posts.map(p=>p.request)).size>1)&&<Btn kind="quiet" aria-pressed={compact} onClick={()=>{setCompact(!compact);stay.current=true}}>{compact?'All messages':'Highlights'}</Btn>}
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
     <p>{!members.length?'Post a note or invite agents to the team.':room.reply?room.names[room.reply]+' replies by default. Use @ to ask someone else.':'Post a note or type @ to ask one agent.'}</p>
     <small>Members share new team messages. Each agent keeps its private session.</small>
     {!members.length&&edit&&<div><Btn kind="soft" icon="plus" onClick={settings}>Invite or create an agent</Btn></div>}
    </div>}
    <div role="log" className="room-thread" aria-live="polite">
     <History room={room} posts={room.posts} people={members} choose={choose} compact={compact}/>
    </div>
    {problem?<div className="room-issue" role="status">{problem}</div>:
     waiting?<ReviewPost key={pending.id} room={room} review={pending}/>:
     pending?.jobs?<div className="room-issue team-progress" role="status">
      {pending.jobs.map(job=>{
       const worker=members.find(x=>x.id===job.to),status=memberProgress(s,room,job,device)
       return <div key={job.id} className="row wrap">
       {worker&&mark(worker)}
       <span className="grow ellipsis">{room.names[job.to]}{worker&&worker.host!==working?.host&&<small>{s.devices[worker.host]?.name}</small>}</span>
       <b className={job.state}>{status}</b>
       {status==='Needs you'&&<Btn kind="text" onClick={()=>go('agents',job.to,{terminalOnly:true,host:'all'})}>Open session</Btn>}
       {status==='Waiting for your draft'&&<Btn kind="text" onClick={()=>go('agents',job.to,{terminalOnly:true,host:'all'})}>Open draft</Btn>}
       {writable&&device==='desk'&&status==='Needs a turn'&&<Btn kind="soft" onClick={()=>change(d=>continueMember(d,device,room.id,job.id))}>Continue {room.names[job.to]}</Btn>}
       {writable&&['queued','running'].includes(job.state)&&status!=='Working'&&
        <Btn kind="text" onClick={()=>change(d=>reportWithout(d,device,room.id,job.id))}>Report without {room.names[job.to]}</Btn>}
      </div>})}
      {!!reportDelay&&<div className="row wrap"><span className="grow">{reportDelay}</span>
       {draftOnly&&!reportWait(s,room,device,false)?<>{here&&<Btn kind="text" onClick={openLead}>Open draft</Btn>}
        {writable&&<Btn kind="soft" onClick={keepDraft}>Deliver now</Btn>}</>:
        <Btn kind="text" onClick={openLead}>{working?.closed?'Continue':'Open session'}</Btn>}</div>}
      {writable&&<Btn kind="text" onClick={()=>change(d=>cancelRoom(d,device,room.id,pending.id))}>Stop handoffs</Btn>}
     </div>:
     working?<div className="row room-activity" role="status">{mark(working)}
      {stopped?<><span className="grow">{name(working)} stopped. Your request is saved. {stopped.problem}</span>
       {stopped.source&&writable?<Btn kind="soft" onClick={resume}>Continue {name(working)}</Btn>:<Btn kind="soft" onClick={openLead}>Open session</Btn>}</>:
       waitingCheck?<><span className="grow">Waiting for {name(working)} to check messages. Your request is saved.</span>
        <Btn kind="soft" onClick={openLead}>Open session</Btn>
        {device==='desk'&&<Btn kind="text" onClick={()=>change(d=>sampleRoomPickup(d,room.id,pending.id,working.id))}>Simulate agent check</Btn>}</>:
       pending.stage==='queued'&&s.talkHold?.[working.id]?<><span className="grow">{name(working)} has paused messages. Your question is saved.</span>
       <Btn kind="soft" onClick={()=>change(d=>continueMessages(d,device,working.id))}>Continue messages</Btn></>:
       pending.stage==='queued'&&['waiting','paused'].includes(sessionStatus(s,device,working))?<><span className="grow">{name(working)} needs your attention.</span>
       <Btn kind="soft" onClick={()=>go('agents',working.id,{terminalOnly:true,host:'all'})}>Open session</Btn></>:
       pending.stage==='queued'&&draftOnly?<><span className="grow">Waiting for your draft in {name(working)}{!here?(device==='desk'?' on your phone':' on your computer'):''}. It will stay intact.</span>
       {here&&<Btn kind="text" onClick={openLead}>Open draft</Btn>}
       {writable&&<Btn kind="soft" onClick={keepDraft}>Deliver now</Btn>}</>:
       <span className="grow">{name(working)} {pending.stage==='queued'?'is finishing another turn.':'is preparing a reply…'}</span>}
      <Btn kind="text" onClick={()=>change(d=>cancelRoom(d,device,room.id,pending.id))}>Stop handoffs</Btn>
     </div>:room.notice&&<div className="room-issue" role="status">{room.notice}</div>}
   </div>
  </div>
  <div className="room-composer">
   {latest&&<Btn kind="outline" className="room-latest" onClick={bottom}>Latest ↓</Btn>}
   {previous&&writable&&<div className="row rc-draft">
    <span className="grow">Team changed. An earlier draft is private.</span>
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
     <textarea rows={2} aria-label="Team message" aria-invalid={over} onScroll={sync} onSelect={e=>setCaret(e.target.selectionStart)} ref={input} value={value} disabled={!!problem}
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
       <small className="room-visible">{recipient&&!tag&&value.trim()?name(recipient)+(recipient.yolo?.enabled?' · YOLO on for this goal':' replies by default'):'Shared in #'+room.name}</small>}
      <Btn kind="send" icon="arrowUp" label="Send to team" disabled={over||!!problem||!!pending||!ask.text||!!ask.error} onClick={send}/>
    </div>
   </div>
  </div>
 </section>
}
