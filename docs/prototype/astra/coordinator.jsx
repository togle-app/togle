import React,{useEffect,useRef,useState} from 'react'
import {computers,accounts,agentPane,canWrite,profilesFor,uid,visible} from './model'
import {folderKey,fullPath,sessionProjects,sessionTitle} from './projects'
import {Btn,Field,I,Modal,Orb,Seg,Status,ToolMark,useDesk} from './ui'
import {RegularSession} from './groups'
import {agentReady,canMessage,childRequired,coordinatorTitle,currentCommand,decideCommand,deliverMessages,deliveryProblem,dismissReceipt,eligible,linkedAgents,manageTeam,memberView,parentsOf,previewMessages,readTeam,reviewLifetime,sameResult,saveTeam,sessionById,sessionVisible,setupProblem,teamAccess,visibleTurns} from './coordination.js'

const location=(s,x)=>s.devices[x.host].name+' · '+x.project
const cli=x=>agentPane(x)?.type
function AgentLine({x,details}){
 const {s}=useDesk()

 return <><span className="co-avatar"><ToolMark name={cli(x)} s={19}/></span>
  <span className="grow co-label"><b>{x.title}</b><small>{details||cli(x)+' · '+s.devices[x.host].name}</small></span></>
}

function ChildAccess({label,readOnly,set,locked}){
 return locked?<small>{locked}</small>:<select value={readOnly?'read':'message'} aria-label={'Access to '+label} onChange={e=>set(e.target.value==='read')}>
  <option value="message">Read &amp; message</option><option value="read">Read only</option>
 </select>
}

// Show the destination and agent before creation. Picking a different
// computer or profile is optional, even when adding several children.
function SessionSetup({label,host,project,account,profile,children}){
 const {s,device}=useDesk()
 const chosen=profilesFor(host,account,s).find(p=>p.id===profile)
 const available=!!chosen&&canWrite(s,host,device)
 const [open,toggle]=useState(!available)
 useEffect(()=>{if(!available)toggle(true)},[available])
 const name=accounts[account].name
 const destination=[s.devices[host]?.name,project,name,chosen?.tool||'Choose an agent',chosen?.label!==name&&chosen?.label].filter(Boolean).join(' · ')
 return <div className="session-setup">
  <button type="button" className="row" aria-expanded={open} aria-label={'Change '+label+' setup'} aria-description={destination} title={destination}
   onClick={()=>toggle(!open)}>
   <I n="folder" s={15}/><span className="grow">{destination}</span><I n={open?'chevron':'right'} s={14}/>
  </button>
  <div hidden={!open} className="co-grid">{children}</div>
 </div>
}
function ChildDraft({child,index,folders,update,remove,access}){
 const {s,device}=useDesk()
 const n=index+1
 const input=useRef()
 useEffect(()=>{
  input.current.focus({preventScroll:true})
  input.current.select()
  input.current.closest('.child-draft').scrollIntoView({block:'nearest'})
 },[])
 const key=folderKey({host:child.host,folder:child.project})
 const profiles=profilesFor(child.host,child.account,s)
 function move(key){
  const p=folders.find(row=>row.key===key)
  if(!p)return
  update({host:p.host,project:p.folder,profile:profilesFor(p.host,p.account,s)[0]?.id})
 }
 return <div className="child-draft" role="group" aria-label={'New child '+n}>
  <div className="row child-head"><I n="bot" s={15}/><b className="grow">New child {n}</b>
   {access}
   <Btn icon="smallX" size={14} label={'Remove new child '+n} onClick={remove}/>
  </div>
  <Field title="Child name"><input aria-label={'Child name '+n} ref={input} autoComplete="off" maxLength={80} placeholder="For example, Review the export" value={child.title} onChange={e=>update({title:e.target.value,customTitle:true})}/></Field>
  <SessionSetup label={'child '+n} {...child}>
   <Field title="Project"><select aria-label={'Child project '+n} value={key} onChange={e=>move(e.target.value)}>
    {folders.map(p=><option key={p.key} value={p.key} disabled={!canWrite(s,p.host,device)}>{s.devices[p.host].name} · {p.folder}{!canWrite(s,p.host,device)?' · Unavailable':''}</option>)}
   </select></Field>
   <Field title="Agent profile"><select aria-label={'Child CLI '+n} value={child.profile||''} onChange={e=>update({profile:e.target.value})}>
    {!profiles.some(p=>p.id===child.profile)&&<option disabled value={child.profile||''}>{profiles.length?'Select a CLI':'No available CLI'}</option>}
    {profiles.map(p=><option key={p.id} value={p.id}>{p.tool}{p.label?' · '+p.label:''}</option>)}
   </select></Field>
  </SessionSetup>
 </div>
}

export function SessionEditor({groupId,project,host:defaultHost,initialMode='geni',inWorkspace=false}){
 const {s,device,pins,change,go,notify,close,show}=useDesk()
 const current=sessionById(s,groupId)
 const old=current?.geni||current?.pastGeni
 const editing=!!current?.geni
 const [mode,setMode]=useState(initialMode)
 const [id]=useState(()=>groupId||uid())
 const [revision]=useState(current?.geni?.revision||0)
 const [name,setName]=useState(old?.name??current?.title??null)
 const [purpose,describe]=useState(old?.purpose||'')
 const [chosen,select]=useState(()=>current?linkedAgents(s,device,current).map(x=>x.id):[])
 const [drafts,setDrafts]=useState([])
 const {sessions,folders}=sessionProjects(s,device,pins)
 const [folder,pick]=useState(()=>{
  if(project)return folderKey(project)
  const candidates=defaultHost?folders.filter(p=>p.host===defaultHost):folders
  const ready=p=>canWrite(s,p.host,device)&&(initialMode==='terminal'||profilesFor(p.host,p.account,s).length)
  return (candidates.find(ready)||candidates[0]||folders[0])?.key
 })
 const target=folders.find(p=>p.key===folder)
 const [selected,setProfile]=useState(()=>target&&profilesFor(target.host,target.account,s)[0]?.id)
 const [limited,setLimited]=useState(old?.readOnly||[])
 const [confirm,setConfirm]=useState(false)
 if(groupId&&(!current||!sessionVisible(s,device,current)))return <Modal close={close} title="Session unavailable">Check project access and open the session again.</Modal>
 if(!current&&!target){
  const available=computers(s).filter(h=>visible(s,device,h)&&canWrite(s,h,device))
  const destination=available.includes(defaultHost)?defaultHost:available[0]
  return <Modal title="New session" close={close}>
   <p>{folder?'The chosen project is no longer available. Open a new session to choose again.':destination?'Pin a folder to start your first session.':'Choose a computer with project and terminal access.'}</p>
   {destination?<Btn icon="folder" kind="soft" onClick={()=>show('folders',{host:destination})}>Folders on {s.devices[destination].name}</Btn>:
    <Btn icon="both" kind="soft" onClick={()=>show('settings',{tab:'devices'})}>Devices</Btn>}
  </Modal>
 }
 function chooseProject(key){
  if(key===folder)return
  const next=folders.find(p=>p.key===key)
  pick(key)
  setProfile(next&&profilesFor(next.host,next.account,s)[0]?.id)
  if(next?.account===target?.account)return
  select([])
  setLimited([])
  setDrafts([])
 }
 const modes=!current&&<Seg className="session-choice" label="Start with" options={[['terminal','Terminal','terminal'],['agent','Agent','bot'],['geni','Geni','geniSpark']]} value={mode} set={setMode}/>
 if(mode!=='geni')return <RegularSession project={project} target={target} options={folders} sessions={sessions} chooseProject={chooseProject} shell={mode==='terminal'} title={name} setTitle={setName} chosen={selected} setProfile={setProfile}>{modes}</RegularSession>
 const {host,account}=current||target
 const profiles=profilesFor(host,account,s)
 const profile=agentPane(current)?.profile||selected
 const projectName=current?current.project:target.folder
 const sessionName=name??sessionTitle({sessions},host,projectName,true)
 const childFolders=folders.filter(p=>p.account===account)
 const locked=s.prefs.shared.worker==='Read only'
 const restricted=x=>!agentReady(s,x)||!canWrite(s,x.host,device)||locked
 function link(x,checked){
  select(checked?[...chosen,x.id]:chosen.filter(id=>id!==x.id))
  if(checked&&restricted(x)&&!limited.includes(x.id))setLimited([...limited,x.id])
 }
 function suggestTitle(computer,folder){
  return sessionTitle({sessions:[...sessions,...drafts,{host,title:sessionName}]},computer,folder)
 }
 function addChild(){
  const p=childFolders.find(p=>p.host===host&&p.folder===projectName)||childFolders.find(p=>canWrite(s,p.host,device))||childFolders[0]
  if(!p)return
  const title=suggestTitle(p.host,p.folder)
  setDrafts([...drafts,{id:uid(),host:p.host,account,project:p.folder,title,profile:profilesFor(p.host,account,s)[0]?.id}])
 }
 function updateChild(child,patch){
  if(patch.project&&!child.customTitle)patch={...patch,title:suggestTitle(patch.host,patch.project)}
  setDrafts(rows=>rows.map(x=>x.id===child.id?{...x,...patch}:x))
 }
 function childAccess(key,label,restriction){
  return <ChildAccess label={label} locked={restriction} readOnly={limited.includes(key)} set={read=>setLimited(old=>read?[...old,key]:old.filter(k=>k!==key))}/>
 }
 const readOnly=chosen.filter(k=>{
  const x=sessionById(s,k)
  const existingWriter=current?.geni?.members.includes(k)&&!current.geni.readOnly?.includes(k)
  return limited.includes(k)||x&&restricted(x)&&!existingWriter
 })
 for(const child of drafts)if(locked||limited.includes(child.id))readOnly.push(child.id)
 const plan={id,title:sessionName,host,account,readOnly,project:projectName,profile,purpose,members:chosen,newChildren:drafts,existing:!!groupId,revision}
 const problem=setupProblem(s,device,plan)
 const options=eligible(s,device,plan)
 const count=chosen.length+drafts.length
 const parents=current&&!editing?parentsOf(s,id).filter(x=>sessionVisible(s,device,x)):[]
 function save(){
  if(problem)return
  if(!change(d=>saveTeam(d,device,plan))){notify('The sessions changed. Check access and try again.');return}
  if(inWorkspace&&current)close()
  else go('agents',id,{named:!inWorkspace,focusPrompt:id})
  notify(editing?'Child sessions updated':current?'Geni role enabled':'Geni session created')
 }
 const canReturn=editing&&revision===current.geni.revision&&canWrite(s,host,device)
 if(confirm)return <Modal title="Return to a regular agent?" close={close} footer={<>
  <Btn onClick={()=>setConfirm(false)}>Cancel</Btn>
  <Btn kind="primary" disabled={!canReturn} onClick={()=>{change(d=>manageTeam(d,device,id,'convert',revision));if(inWorkspace)close();else go('agents',id,{named:false})}}>Return to agent</Btn></>}>
  <p>The session will stop coordinating other agents. Its terminal, tabs and linked task stay in place. You can enable Geni again later.</p>
  {!canReturn&&<p role="alert" className="warning">The session or its access changed. Reopen its settings to continue.</p>}
 </Modal>
 return <Modal title={editing?'Manage Geni session':current?'Make this a Geni session':'New Geni session'} className="team-editor" close={close} footer={<>
  {editing&&<Btn kind="quiet" disabled={!canReturn} onClick={()=>setConfirm(true)}>Return to agent</Btn>}
  <span className="grow"/><Btn onClick={close}>Cancel</Btn>
  <Btn kind="primary" onClick={save} disabled={!!problem}>{editing?'Save changes':current?'Make Geni session':'Create Geni session'}</Btn>
 </>}>
  <div className="rows co-form">
   {modes}
   <Field title="What should Geni coordinate?"><textarea data-start={!current?true:undefined} rows={2} maxLength={480} placeholder="Describe the outcome and any constraints (optional)…" value={purpose} onChange={e=>describe(e.target.value)}/></Field>
   <Field title="Session name"><input data-start={current?true:undefined} aria-label="Session name" maxLength={80} placeholder="For example, Storefront launch" value={sessionName} onFocus={e=>e.currentTarget.select()} onChange={e=>setName(e.target.value)}/></Field>
   {current?<div className="row co-source"><AgentLine x={current} details={cli(current)+' · '+location(s,current)}/><Orb s={25}/></div>:
    <SessionSetup label="Geni" host={host} project={projectName} account={account} profile={profile}>
     <Field title="Project"><select aria-label="Geni project" value={target.key} onChange={e=>chooseProject(e.target.value)}>
      {folders.map(p=><option key={p.key} value={p.key}>{s.devices[p.host].name} · {p.folder} · {accounts[p.account].name}</option>)}
     </select></Field>
     <Field title="Run Geni with"><select aria-label="Geni CLI" value={profile||''} onChange={e=>setProfile(e.target.value)}>
      {!profiles.some(p=>p.id===profile)&&<option disabled value={profile||''}>{profiles.length?'Select a CLI':'No available CLI'}</option>}
      {profiles.map(p=><option key={p.id} value={p.id}>{p.tool}{p.label?' · '+p.label:''}</option>)}
     </select></Field>
    </SessionSetup>}
   {current&&!editing&&<p className="meta">This agent keeps its terminal history, tabs and any linked task. {parents.length>0&&'Converting it removes it from '+parents.map(coordinatorTitle).join(', ')+'.'}</p>}
   {problem&&problem!==childRequired&&<p role="alert" className="warning">{problem}</p>}
   <section className="child-picker" aria-label="Child sessions">
    <div className="row child-heading">
     <h3>Child sessions</h3><span className="child-count" aria-live="polite">{count}</span><span className="grow"/>
     <Btn kind="soft" icon="plus" disabled={!childFolders.length} onClick={addChild}>New child</Btn>
    </div>
    <p className="child-hint">{count?'Geni can read each selected session. You review messages before sending.':editing&&!problem?'This device can’t see the remaining children. You can add another here.':childRequired}</p>
    {drafts.map((child,i)=><ChildDraft key={child.id} child={child} index={i} folders={childFolders}
     access={childAccess(child.id,'new child '+(i+1),locked?'Read only':'')}
     update={patch=>updateChild(child,patch)}
     remove={()=>setDrafts(rows=>rows.filter(x=>x.id!==child.id))}/>)}
    <div className="row existing-children"><b className="grow">Existing sessions</b><small>{accounts[account].name}</small></div>
    {options.length?<div className="co-options">
    {options.map(x=><div key={x.id} className="row co-option">
     <label className="row grow">
     <input type="checkbox" aria-label={'Link '+x.title+' on '+s.devices[x.host].name} checked={chosen.includes(x.id)} onChange={e=>link(x,e.target.checked)}/>
     <AgentLine x={x} details={cli(x)+' · '+location(s,x)}/></label>
     {restricted(x)?<small>{!s.live[x.host]?'Offline':!agentReady(s,x)?'CLI unavailable':'Read only'}</small>:chosen.includes(x.id)&&childAccess(x.id,x.title)}
    </div>)}</div>:<p className="meta">No eligible {accounts[account].name} agents. Choose New child to start one here.</p>}
   </section>
   {drafts.length>0&&<small className="note"><I n="shield"/>New children start when you save. They appear in Sessions with their own terminals.</small>}
  </div>
 </Modal>
}

export function CommandReview({offer}){
 const {s,device,change,close}=useDesk()
 const session=currentCommand(s,device,offer)
 const [busy,setBusy]=useState(false)
 // A sibling client may have answered first, or this device may have lost its
 // grant. Remove the controls immediately and return to the live terminal.
 useEffect(()=>{if(!session)close()},[!!session])
 if(!session)return null
 function decide(action){
  if(busy)return
  setBusy(true)
  change(d=>decideCommand(d,device,offer,action))
 }
 return <Modal title="Review command" close={close} className="command-review" footer={<>
  <Btn disabled={busy} onClick={()=>decide('deny')}>Deny</Btn>
  <Btn kind="primary" icon="check" disabled={busy} onClick={()=>decide('approve')}>Approve once</Btn>
 </>}>
  <div className="rows">
   <div className="row co-source"><AgentLine x={session} details={cli(session)+' · '+s.devices[session.host].name+' · '+accounts[session.account].name}/></div>
   <div className="reviewbox">
    <small>Project folder</small><code>{fullPath(session.host,session.project)}</code>
    <small>Full command</small><code>{offer.command}</code>
   </div>
   <div><h3>Inspect draft release notes</h3>
    <p>This reads the local changes in docs/release-notes.md. It leaves the file unchanged and publishes nothing.</p>
   </div>
   <p className="warning">The output may include unpublished release details. Check who can view this terminal.</p>
   <small className="note"><I n="shield"/>Only the first decision counts. This sample records the decision without running a command.</small>
  </div>
 </Modal>
}

export function MessageReview({id,only,request='',draftKey,from,reviewAge=0}){
 const {s,device,change,close,notify}=useDesk()
 const snapshot=(age=0)=>({before:s,ticket:uid(),openedAt:Date.now()-Math.max(0,age)})
 const [{before,ticket,openedAt},refresh]=useState(()=>snapshot(reviewAge))
 const [expired,setExpired]=useState(false)
 const [blocked,setBlocked]=useState([])
 const lead=sessionById(s,id)
 const linked=linkedAgents(s,device,lead)
 const source=from&&linked.find(x=>x.id===from)
 const members=linkedAgents(before,device,sessionById(before,id)).filter(x=>x.id!==from&&(!only||x.id===only)&&linked.some(y=>y.id===x.id))
 const [ids,setIds]=useState(()=>{
  const active=members.filter(x=>canMessage(s,device,lead,x)).map(x=>x.id)
  return only?[only]:from?active.slice(0,1):active
 })
 const [edits,edit]=useState({})
 const [done,setDone]=useState(false)
 const plan=previewMessages(before,device,id,ids,request,ticket,from,openedAt)
 if(plan){
  // Keep edits while recipients are unchecked. The initial evidence and clock
  // stay fixed until a person explicitly asks for a new review.
  for(const item of plan.items)item.text=edits[item.id]??item.text
 }
 const missing=ids.some(key=>!members.some(x=>x.id===key))
 const stale=ids.some(key=>blocked.includes(key))
 const check=deliveryProblem(s,device,plan)
 const problem=expired?'The review expired. Check the latest messages before sending.':
  !ids.length?'Select at least one agent.':missing?'The recipient list changed. Check the remaining agents.':
  check||stale&&'Access changed after this review opened. Review the message again.'
 const sent=done&&lead?.geni?.turns.find(turn=>turn.id===ticket)
 useEffect(()=>{
  const timer=setTimeout(()=>setExpired(true),Math.max(0,openedAt+reviewLifetime-Date.now()))
  return ()=>clearTimeout(timer)
 },[openedAt])
 useEffect(()=>{
  if(sent){
   close()
   notify(sent.items.some(item=>item.receipt==='queued')?'Busy agents will receive their messages after this turn.':
    ids.length===1?'Message received in preview':ids.length+' messages received in preview')
  }else if(done&&problem)setDone(false)
 },[sent,done,problem])
 useEffect(()=>{
  // A restored grant cannot silently reactivate an earlier approval. A person
  // can still deselect the unavailable agent and approve the others.
  const lost=ids.filter(key=>!blocked.includes(key)&&(!canMessage(s,device,lead,sessionById(s,key))||
   from&&(!source||!s.live[source.host]||!agentReady(s,source))))
  if(lost.length)setBlocked([...blocked,...lost])
 },[s,ids,blocked])
 function renew(){
  setExpired(false)
  setBlocked([])
  setDone(false)
  refresh(snapshot())
  setIds(ids.filter(key=>canMessage(s,device,lead,sessionById(s,key))))
  // Expiry alone preserves edits. Rebuild a quote when the source changes.
  if(from&&!sameResult(before,s,from))edit({})
 }
 function send(){
  if(done||problem)return
  if(Date.now()-openedAt>=reviewLifetime){setExpired(true);return}
  setDone(true)
  change(d=>{if(deliverMessages(d,device,plan)&&draftKey&&d.drafts[draftKey]?.trim()===request)delete d.drafts[draftKey]})
 }
 if(!lead?.geni||!sessionVisible(s,device,lead)||from&&!source||!members.length)return <Modal title="Session unavailable" close={close}>Reopen the session and check linked agents.</Modal>
 const needsRefresh=expired||stale||missing||/changed|expired/.test(check)
 return <Modal className="team-editor" title={from?'Review handoff':'Review messages'} close={close} footer={<>
  <Btn onClick={close}>Cancel</Btn><Btn kind="primary" icon="send" disabled={!!problem||done} onClick={send}>Send to {ids.length} {ids.length===1?'agent':'agents'}</Btn>
 </>}>
 <div className="rows co-form">
  {source?<><div className="row co-source"><AgentLine x={source}/><small>Source</small></div>
  <p>Pass this result to another session. Only the text you approve below goes to the selected agents.</p></>:
   <p>Each agent receives only the message under its name. Busy agents wait until their turn ends.</p>}
  {members.map(x=>{
   const item=plan?.items.find(i=>i.id===x.id)
   const recipient=sessionById(s,x.id)
   const online=s.live[x.host]
   const enabled=canMessage(s,device,lead,recipient)
   return <div className="co-message" key={x.id}>
    <label className="row">
     <input type="checkbox" checked={ids.includes(x.id)} disabled={!ids.includes(x.id)&&!enabled} aria-label={'Send to '+x.title} onChange={e=>setIds(e.target.checked?[...ids,x.id]:ids.filter(id=>id!==x.id))}/>
     <AgentLine x={x} details={cli(x)+' · '+location(s,x)}/>
     {!enabled&&<small>{!online?'Offline':!agentReady(s,recipient)?'CLI unavailable':'Read only'}</small>}
    </label>
    {item&&<textarea aria-label={'Message for '+x.title} rows={from?8:3} value={item.text} maxLength={1000} onChange={e=>edit({...edits,[x.id]:e.target.value})}/>}
   </div>
  })}
  {problem?<div className="warning" role="alert">{problem}
   {needsRefresh&&<Btn kind="text" onClick={renew}>Refresh review</Btn>}
  </div>:<small className="note"><I n="shield"/>This sample review expires in 15 minutes. No real commands will run.</small>}
 </div>
 </Modal>
}
function Summary({items}){
 const {s}=useDesk()

 const problem=items.find(x=>x.status==='offline'||x.status==='paused')||items.find(x=>x.status==='waiting')
 const checking=items.some(x=>x.id==='api'&&x.status==='working')
 const ready=items.some(x=>x.id==='api'&&x.status==='ready')
 if(!items.length)return <p>This device can’t see the linked children. Check project access or add an accessible child.</p>
 return <p>{problem?problem.status==='offline'?s.devices[problem.host].name+' is offline. Its last update is shown below.':problem.title+' needs attention before work can continue.':
  checking?'Staging is still running. Wait for the final check before confirming Friday.':
  ready?'Staging passed. The release update is ready for your review.':
  items.some(x=>x.status==='working')?'Work is in progress. Here’s the latest from each session.':'Here’s the latest from your linked sessions.'}</p>
}
function Receipt({item,turn}){
 const {change,device,v}=useDesk()
 if(item.receipt==='unconfirmed'&&item.dismissed?.[device])return null
 if(item.receipt==='unconfirmed')return <div className="co-receipt co-unsure" role="status">
  <b>Delivery unconfirmed</b><span>Check this terminal before trying again. Togle won’t resend the message.</span>
  <Btn kind="text" onClick={()=>change(d=>dismissReceipt(d,device,v.agentId,turn.id,item.id))}>Dismiss</Btn>
 </div>
 if(item.receipt==='queued')return <div className="co-receipt" role="status"><b>Queued</b><span>Waiting for the current turn to finish.</span></div>
 return <div className="co-receipt" role="status"><b>Received</b><span>Confirmed in the agent’s preview history.</span></div>
}

function Reports({items,turn,lead}){
 const {navigate,s,device,show}=useDesk()
 const sent=turn?.kind==='sent'
 const recipients=lead?linkedAgents(s,device,lead).filter(x=>canMessage(s,device,lead,x)):[]
 return <div className="co-reports">{items.map(item=><div key={item.id}>
  <div className="row co-report-title"><button className="row grow" onClick={()=>navigate({memberId:item.id})}>
   <ToolMark name={item.tool} s={16}/><b className="ellipsis">{item.title}</b><small>{s.devices[item.host].name}</small><I n="arrowNE" s={14}/>
  </button>
  {lead&&s.live[item.host]&&agentReady(s,sessionById(s,item.id))&&recipients.some(x=>x.id!==item.id)&&<Btn kind="text" label={'Hand off '+item.title+' result'} onClick={()=>show('teamMessage',{id:lead.id,from:item.id})}>Hand off <I n="arrowRight" s={13}/></Btn>}</div>
  {sent?<><div className="co-prompt">{item.text}</div><Receipt item={item} turn={turn}/></>:<p>{item.summary}</p>}
 </div>)}</div>
}

export function TeamView({lead,open,inWorkspace=false,children}){
 const {s,device,change,show,go,navigate,v}=useDesk()
 const id=lead.id,team=lead.geni
 const priorTask=team.converted&&s.tasks.find(t=>t.id===lead.taskId&&t.agent===id)
 const priorOutput=team.converted&&(priorTask||agentPane(lead)?.log.length)?memberView(s,lead):null
 const draftKey=device+':coordinate:'+id
 const text=s.drafts[draftKey]||''
 const set=value=>change(d=>{d.drafts[draftKey]=value})
 const members=linkedAgents(s,device,lead)
 const items=members.map(x=>memberView(s,x))
 const turns=visibleTurns(s,device,lead)
 const access=teamAccess(s,device,lead)
 const allowed=access==='online'&&!team.paused
 const writable=canWrite(s,lead.host,device)
 const scope=v.coTargets?.[id]||''
 const selected=members.filter(x=>!scope||x.id===scope)
 const canRead=allowed&&!!selected.length
 const messaging=selected.some(x=>canMessage(s,device,lead,x))
 const wantsAction=/^(?:please\s+)?(?:ask|assign|coordinate|delegate|direct|fix|have|implement|message|prepare|request|run|send|tell|update|write)\b/i.test(text.trim())&&!text.trim().endsWith('?')
 const chooseTarget=key=>navigate({coTargets:{...v.coTargets,[id]:key}})
 const [details,inspect]=useState(null)
 const scroll=useRef()
 const last=turns.at(-1)
 useEffect(()=>{if(last&&scroll.current)scroll.current.scrollTop=scroll.current.scrollHeight},[last?.id])
 const edit=()=>show('teamEditor',{groupId:id,inWorkspace})
 function message(only){
  // The member shortcut must never move a draft addressed to another agent.
  const useDraft=!only||!scope||only===scope
  show('teamMessage',{id,only:only||scope||undefined,...(useDraft?{request:text.trim(),draftKey}:{})})
 }
 function submit(){
  if(!text.trim()||!canRead)return
  if(wantsAction){if(messaging)message();return}
  read(text.trim(),scope,true)
 }
 function read(question,only,submitted=false){
  if(!allowed||!members.length)return
  change(d=>{if(readTeam(d,device,id,question,only)&&submitted&&d.drafts[draftKey]?.trim()===question)delete d.drafts[draftKey]})
 }
 const header=<div className="co-agent-name row"><Orb s={23}/><span>Geni</span><small>{cli(lead)} · {s.devices[lead.host].name}</small></div>
 const linked=<aside className="co-team">
  <div className="row co-h"><h3 className="grow">Linked sessions <small>{members.length}</small></h3><Btn kind="text" onClick={edit} disabled={!writable} icon="plus">Manage</Btn></div>
  {members.map(x=>{
   const item=memberView(s,x)
   return <div key={x.id} className="co-member">
    <button className="row" aria-expanded={details===x.id} aria-label={'Inspect '+x.title} onClick={()=>inspect(details===x.id?null:x.id)}>
     <AgentLine x={x}/><I n={details===x.id?'up':'chevron'} s={15}/>
    </button>
    <div className="row co-state"><Status value={item.status}/><small className="ellipsis">{x.project}</small></div>
    {details===x.id&&<div className="co-member-more">
     <p>{item.summary}</p>
     {item.taskId&&<Btn kind="text" label={'Open '+x.title+' task'} onClick={()=>go('tasks',item.taskId)}>Open task</Btn>}
     {!children&&<Btn kind="text" onClick={()=>read('Check '+x.title,x.id)} disabled={!allowed}>Read latest</Btn>}
    </div>}
    <div className="row wrap co-member-actions">
     {canMessage(s,device,lead,x)?<Btn kind="outline" aria-label={'Message '+x.title} onClick={()=>message(x.id)}>Message</Btn>:
      <small className="inline"><I n="lock" s={13}/>{!s.live[x.host]?'Offline':team.paused?'Paused':!agentReady(s,x)?'CLI unavailable':'Read only'}</small>}
     <Btn kind="text" aria-label={'Open '+x.title+' terminal'} onClick={()=>navigate({memberId:x.id})}>Terminal <I n="arrowNE" s={13}/></Btn>
    </div>
   </div>
  })}
  {!members.length&&<Btn className="co-add" kind="soft" icon="plus" onClick={edit}>Link sessions</Btn>}
  <div className="co-policy"><I n="shield"/><span>Only linked sessions are visible here. Messages require your review.</span></div>
 </aside>
 const panel=open&&<div className="co-mini-team scroller">{linked}</div>
 if(children)return <section className="co-main co-terminal grow">
    {panel}
    <div className="co-terminal-body grow">{children}</div>
   </section>
 return <section className="co-main grow">
    {panel}
    <div className="scroller grow co-scroll" ref={scroll}><div className="co-history">
     <div className="co-intro">
      <div className="row wrap"><span className={'co-state-pill'+(allowed?'':' idle')}><i/>{team.paused?'Paused':access!=='online'?'Unavailable':!members.length?'No visible children':'Coordinating'}</span><small>{new Set(members.map(x=>x.host)).size} {new Set(members.map(x=>x.host)).size===1?'computer':'computers'}</small>
      <span className="grow"/><Btn kind="quiet" disabled={!writable||team.paused&&access!=='online'} onClick={()=>change(d=>manageTeam(d,device,id,team.paused?'resume':'pause',team.revision))}>{team.paused?'Resume':'Pause'}</Btn></div>
      <h2>{team.purpose||priorTask?.title||'Coordinate '+coordinatorTitle(lead)}</h2>
      {team.converted&&<details className="co-origin">
       <summary><I n="terminal" s={15}/><span className="ellipsis grow">Original session · {lead.title}</span><I n="chevron" s={14}/></summary>
       {priorTask?.prompt&&<p>{priorTask.prompt}</p>}
       {priorOutput&&<p>{priorOutput.summary}</p>}
       <Btn kind="text" icon="terminal" onClick={()=>navigate({terminalOnly:true})}>Terminal history</Btn>
      </details>}
     </div>
     <div className="co-answer">
      {header}
      {access!=='online'?<p>{access==='disabled'?'Geni is off on this computer. Enable it in Settings to continue.':access==='missing'?'The original CLI profile is unavailable. Restore it in Agent profiles to resume.':'The computer is offline. Reconnect to resume this session.'}</p>:team.paused?<p>Coordination paused. The agents keep working in their own sessions.</p>:<><Summary items={items}/><Reports items={items} lead={lead}/></>}
      {!members.length&&writable&&<Btn kind="text" icon="plus" onClick={edit}>Choose linked sessions</Btn>}
      {id==='friday'&&members.some(x=>x.id==='api')&&<Btn kind="text" icon="branch" onClick={()=>show('goalDetails',{release:true})}>View release plan <I n="arrowRight" s={14}/></Btn>}
     </div>
     {turns.map(turn=><div key={turn.id} className="co-turn">
      <div className="co-question">{turn.kind==='read'?turn.text:turn.from?'Handed off '+sessionById(s,turn.from).title+' result':'Sent to '+turn.items.length+(turn.items.length===1?' agent':' agents')}</div>
      <div className="co-answer">{header}{turn.kind!=='sent'&&<Summary items={turn.items}/>}<Reports items={turn.items} turn={turn}/></div>
     </div>)}
    </div></div>
    <div className="co-composer">
     <div className="row wrap co-quick">
      <Btn kind="outline" icon="retry" disabled={!canRead} onClick={()=>read(scope?'Check '+selected[0]?.title:'What is the latest from each agent?',scope)}>Check progress</Btn>
      <Btn kind="outline" icon="branch" disabled={!messaging} onClick={()=>message()}>Assign work</Btn>
     </div>
     <div className="co-input">
      <textarea rows={2} maxLength={900} aria-label="Ask this Geni session" value={text} onChange={e=>set(e.target.value)} onKeyDown={e=>{if(e.key==='Enter'&&!e.shiftKey&&!e.nativeEvent.isComposing&&text.trim()){e.preventDefault();submit()}}} placeholder={!members.length?'No accessible children…':!messaging?'Ask about progress…':'Ask Geni or assign work…'} disabled={!canRead}/>
      <div className="row"><label className="co-scope">
       <I n="branch" s={15}/><span className="ellipsis">{scope?selected[0]?.title||'Choose sessions':'All linked agents'}</span><I n="chevron" s={13}/>
       <select aria-label="Address agents" value={scope} onChange={e=>chooseTarget(e.target.value)}>
        <option value="">All linked agents</option>
        {scope&&!selected.length&&<option disabled value={scope}>Choose sessions</option>}
        {members.map(x=><option key={x.id} value={x.id}>{x.title} · {s.devices[x.host].name}</option>)}
       </select></label><span className="grow"/>
       {text.trim()&&messaging&&<Btn kind={wantsAction?'primary':'text'} onClick={()=>message()}>Review {scope?'message':'messages'}</Btn>}
       {wantsAction&&!messaging&&<small className="ellipsis">Read only</small>}
       {wantsAction&&messaging?null:<Btn kind="send" icon="arrowUp" label="Ask coordinator" disabled={!text.trim()||!canRead||wantsAction} onClick={submit}/>}
      </div>
     </div>
    </div>
   </section>
}
