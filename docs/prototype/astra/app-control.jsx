import React,{useEffect,useState} from 'react'
import {useDesk,Btn,Modal,ToolMark,I,Field} from './ui'
import {accounts,agentPane,people} from './model.js'
import {fullPath} from './projects.js'
import {actions} from './app-contract.js'
import {clients,requestReview,findRequest,declineRequest,expireRequests,pendingRequests,isOutside,pending} from './app-requests.js'
import {ownerReview,reviewAction,selectForReview} from './app-review.js'
import {providerNames,setupMenu,setupReview} from './app-setup.js'

export function useSetup(){
 const {s,device,change,show,notify,go,setGeni,setPlan}=useDesk()
 return (request=setupMenu(),onDone)=>{
  if(device!=='desk')return notify('Set up agent profiles on your computer.')
  const client=request.context.manual?'person':'geni'
  if(client==='geni'&&request.input.open&&!request.context.draft&&!request.context.localOnly){
   const plan=setupReview(s,request.input,{},request.context.choose)
   // Navigating to the exact same running sessions changes nothing. An
   // outside assistant must still use the owner's ordinary review.
   if(!plan.blocked&&plan.active.every(x=>x.session&&!x.login)){
    onDone?.();setPlan(false);setGeni(false)
    go('agents',plan.active[0].session.id,{terminalOnly:true})
    notify(plural(plan.active.length,'session')+' already open.'+unavailableNote(plan))
    return
   }
  }
  const ticket=change(d=>requestReview(d,client,'agents.setup',request.input,request.context))
  if(!ticket)return notify('Check this computer or finish the pending setup in Today.')
  show('appReview',{ticket,onDone})
 }
}

export function PendingActions(){
 const {s,show,device}=useDesk()
 if(device!=='desk')return null
 return pendingRequests(s).map(r=><div key={r.key} className="app-pending row">
  <I n="shield" s={19}/><span className="grow"><b>{actions[r.call.action].label}</b><small>{clients[r.client]} · {r.approved?'Waiting for sign-in':'Needs your review'}</small></span>
  <Btn kind="soft" onClick={()=>show('appReview',{ticket:r.key})}>Review</Btn>
 </div>)
}

const label=p=>p?.hint?.includes('@')?p.hint:p?.label||p?.hint||'Current account'
function unavailableNote(plan){
 const missing=plan.rows.filter(x=>x.unsupported)
 const other=plan.rows.length-plan.active.length-missing.length
 return (missing.length?' '+missing.map(x=>x.tool+' for '+accounts[x.account].name).join(', ')+' unavailable.':'')+(other?' '+other+' skipped.':'')
}
const plural=(count,name)=>count+' '+name+(count===1?'':'s')
function SetupRows({r,plan,set}){
 const selection=r.selection||{}
 const choose=(group,key,value)=>set({...selection,[group]:{...selection[group],[key]:value}})
 const items=['work','personal'].map(account=>plan.rows.filter(x=>x.account===account)).filter(list=>list.length)
 return <div className="setup-choices">
 {r.context?.text&&<p className="setup-quote">“{r.context.text}”</p>}
 {plan.open&&<small className="setup-sharing">These agents can message other sessions in this workspace.</small>}
 {r.context?.localOnly&&<p className="warning">This setup runs on {plan.computer} only. Open Togle on the other computer to set up its accounts.</p>}
 {r.context?.draft&&<p className="setup-footnote">Unsent draft · {r.context.draft}</p>}
 {r.context?.manual&&<label className="row setup-open"><input type="checkbox" checked={plan.open} onChange={e=>set({...selection,open:e.target.checked})}/>Open sessions now</label>}
 {items.map(rows=>{
  const {account,projects,target}=rows[0],name=accounts[account].name
  const folder=plan.open&&rows.some(x=>x.enabled)
  return <section className="setup-account" key={account} aria-label={name+' agents'}>
   <div className="setup-group row"><h3>{name}</h3>
    {folder&&<select aria-label={name+' folder'} value={target} onChange={e=>choose('folders',account,e.target.value)}>
     <option value="">Choose a folder</option>
     {projects.map(f=><option key={f.key} value={f.key}>{fullPath(f.host,f.folder)}</option>)}
     <option value="other">Another folder…</option>
    </select>}
   </div>
   {folder&&target==='other'&&<input className="setup-path" aria-label={name+' folder path'} placeholder="Project folder on this computer" value={selection.paths?.[account]||''} onChange={e=>choose('paths',account,e.target.value)}/>}
   {rows.map(row=>{
    const {enabled,unsupported,profile,key,options,provider}=row,tool=providerNames[provider]
    const identity=name+' '+tool+(row.slot?' '+row.slot:'')
    const note=unsupported||(!enabled?'':row.login?(profile?'Sign in again':'New profile · Sign in privately'):
     row.agy?'Uses the current terminal sign-in':row.session?'Already open':'')
    return <div className={'setup-option row'+(unsupported?' unavailable':'')} key={key}>
     <label className="row grow">
      <input type="checkbox" aria-label={identity} checked={enabled} disabled={!!unsupported} onChange={e=>choose('enabled',key,e.target.checked)}/>
      <ToolMark name={row.tool} s={20}/>
      <span className="grow"><b>{tool}{row.slot?' '+row.slot:''}</b>{note&&<small>{note}</small>}</span>
     </label>
     {enabled&&!row.agy&&options.length>0&&<select aria-label={identity+' profile'} title={profile?label(profile):undefined} value={row.wanted} onChange={e=>choose('profiles',key,e.target.value)}>
      <option value="" disabled>Choose profile</option>{options.map((p,i)=><option key={p.id} value={p.id}>{label(p)}{options.filter(x=>label(x)===label(p)).length>1?' · Profile '+(i+1):''}</option>)}
      <option value="new">Add account…</option>
     </select>}
    </div>
   })}
  </section>
 })}
 {plan.active.some(x=>x.issue==='Choose different accounts')&&<p className="warning">Choose a different account for each session, or add an account.</p>}
 {plan.active.some(x=>x.issue==='Review project instructions')&&<p className="warning">Review the changed project instructions in Sessions before opening these agents.</p>}
 {!plan.active.length&&<small role="status">{plan.rows.every(x=>x.unsupported)?'This setup isn’t available for the selected accounts.':'Choose the profiles to use.'}</small>}
 {!plan.open&&<small className="setup-footnote">No sessions will open. Your defaults stay the same.</small>}
 </div>
}

const countNames={needsAttention:'Need attention',running:'Running tasks',upcoming:'Events today',unavailable:'Sources unavailable'}
function ReviewContent({r,plan,set}){
 const {action,input}=r.call
 if(action==='agents.setup')return <SetupRows {...{r,plan,set}}/>
 return <div className="rows app-detail">
  {action==='tasks.create'&&<><b>{input.title}</b><p>Save as a to-do. No agent will start and no schedule will be added.</p></>}
  {action==='teams.create'&&<>
   <h3>#{input.name}</h3>
   <div>Who should be in this team?<small>Optional. Members can talk here and read new posts.</small></div>
   <div className="setup-account">{plan.choices.map(x=><label key={x.id} className="row setup-option">
    <input type="checkbox" checked={plan.ids.includes(x.id)} onChange={e=>set({members:e.target.checked?[...plan.ids,x.id]:plan.ids.filter(id=>id!==x.id)})}/>
    <ToolMark name={x.tool}/><span className="grow">{x.title}<small>{agentPane(x).profile} · {x.project}</small></span></label>)}
    {!plan.choices.length&&<small className="setup-option">No eligible sessions. Invite agents later.</small>}</div>
  </>}
  {action==='inbox.draft'&&<>
   <Field title="Reply to"><select aria-label="Reply to" value={plan.message?.id||''} onChange={e=>set({mail:e.target.value})}>
    <option value="">Choose an email</option>
    {plan.mail.map(m=><option key={m.id} value={m.id}>{people[m.who]?.name} · {m.subject}</option>)}
   </select></Field><article className="reviewbox">{input.text}</article>
   <small>The assistant won’t see your mailbox. Review and send separately in Inbox.</small>
  </>}
  {action==='today.summary'&&<>
   <p>Share these counts only, from this computer.</p>
   <div className="setup-account">{Object.entries(plan.counts).map(([id,n])=><div className="row setup-option" key={id}><span className="grow">{countNames[id]}</span><b>{n}</b></div>)}</div>
   <small>As of this review · Unavailable sources are excluded. No names, messages or results are shared.</small>
  </>}
  {action==='workspace.open'&&<p>Open <b>{input.page}</b> in your window. This returns the name of the view only. An assistant with separate screen access may see what you see.</p>}
  {plan.note&&plan.note!=='Choose the original email.'&&<small role="status">{plan.note}</small>}
 </div>
}

const outcomes={'tasks.create':'Task added','teams.create':'Team created','inbox.draft':'Draft saved','workspace.open':'View requested','today.summary':'Counts shared','agents.setup':'Your agents'}
const resultButtons={tasks:'Open task',rooms:'Open team',inbox:'Open draft'}
function Completed({r,back,lab}){
 const {s,go,show,close}=useDesk()
 const {local,result,call:{action}}=r
 const profiles=local?.links||[]
 const opened=profiles.filter(p=>p.session)
 const open=()=>go(local.page,local.id)
 const skipped=result.skipped
 return <Modal title={outcomes[action]} close={back} className="app-review" footer={<>
  {lab&&<Btn kind="text" onClick={back}>View receipt</Btn>}
  {local?.page?<Btn kind="primary" onClick={open}>{resultButtons[local.page]||'Open view'}</Btn>:
   opened.length?<Btn kind="primary" onClick={()=>go('agents',opened[0].session,{terminalOnly:true})}>View sessions</Btn>:
   profiles.length?<Btn kind="soft" onClick={()=>show('settings',{tab:'profiles',host:'pc'})}>View profiles</Btn>:
   <Btn kind="primary" onClick={close}>Done</Btn>}
 </>}>
 {profiles.length>0?<><p role="status">{result.ready} ready{result.opened?' · '+result.opened+' opened':''}{result.reused?' · '+result.reused+' reused':''}{skipped?' · '+skipped+' skipped':''}</p>
 <div className="setup-account">{profiles.map(p=>{
  const x=p.session&&s.sessions.find(x=>x.id===p.session&&!x.archived)
  const profile=s.profiles.find(a=>a.id===p.profile&&a.host==='pc'&&!a.hidden&&(a.generation||0)===p.generation)
  return <div className="row setup-option" key={p.profile}><ToolMark name={p.tool} s={20}/>
   <span className="grow"><b>{p.tool} · {accounts[p.account].name}</b><small>{profile?label(profile):'Profile changed'}{x?' · '+x.project:''}</small></span>
   {x?<Btn kind="text" label={'Open '+x.title} onClick={()=>go('agents',x.id)}>Open<I n="arrowNE" s={14}/></Btn>:<small>{p.session?'Closed':'Ready'}</small>}
  </div>
 })}</div></>:<p role="status">{actions[action].description}</p>}
 </Modal>
}

const buttons={'today.summary':'Share counts','tasks.create':'Create task','teams.create':'Create team','inbox.draft':'Save draft','workspace.open':'Open view'}
export function AppReview({ticket,lab,onDone}){
 const {s,device,change,show,close,setPlan,setGeni,go,notify}=useDesk()
 const r=findRequest(s,ticket)
 const plan=r&&ownerReview(s,r)
 const [pinned,pin]=useState(plan?.token)
 const [error,warn]=useState(false)
 const [provider,signIn]=useState(false)
 const outside=r&&isOutside(r.client)
 const declined=()=>change(d=>declineRequest(d,device,ticket))
 function back(){
  if(lab)show('appLab',lab)
  else close()
 }
 const dismiss=()=>{if(!outside)declined();back()}
 if(!r||device!=='desk')return null
 if(r.status==='done')return <Completed r={r} back={back} lab={lab}/>
 const waiting=r.status==='waiting_for_sign_in'
 const login=plan?.active?.find(row=>row.login)
 const changed=error||!plan||plan.token!==pinned
 const title=actions[r.call.action].label
 const blocked=changed||plan.blocked
 const {input}=r.call
 function update(selection){
  const token=change(d=>selectForReview(d,device,ticket,selection,pinned)&&ownerReview(d,findRequest(d,ticket))?.token)
  if(token)pin(token)
  else warn(true)
 }
 function approve(signInKey){
  const next=change(d=>{
   const status=reviewAction(d,device,ticket,pinned,{signIn:signInKey})
   return status&&{status,row:findRequest(d,ticket),token:ownerReview(d,findRequest(d,ticket))?.token}
  })
  if(!next)return warn(true)
  pin(next.token);signIn(false)
  if(next.status!=='done')return
  const {local,result}=next.row
  if(!local?.keepRequest)onDone?.()
  if(next.row.call.action==='agents.setup'){
   setPlan(false);setGeni(false)
   const first=local.links.find(p=>p.session)
   if(first&&!outside&&!lab){
    go('agents',first.session,{terminalOnly:true})
    const note=[result.opened&&plural(result.opened,'session')+' opened',result.reused&&result.reused+' already open'].filter(Boolean).join(' · ')
    notify(note+'.'+unavailableNote(plan)+(local.keepRequest?' The session has a draft. Your request is still in the original field.':''))
    return
   }
  }
  if(next.row.call.action==='workspace.open')go(next.row.local.page)
 }
 let label=buttons[r.call.action]
 if(plan?.active){
  const n=plan.active.filter(x=>!x.session).length
  const ready=plan.active.filter(x=>!x.login&&!x.session).length
  label=login?(plan.open&&ready?'Open '+plural(ready,'session')+' and sign in':'Continue to sign-in'):!plan.open?'Finish setup':n?'Open '+plural(n,'session'):'Reuse sessions'
 }
 const stop=()=>{declined();back()}
 return <Modal title={waiting?'Finish signing in':title} close={dismiss} className="app-review" footer={<>
  {pending(r)&&<Btn onClick={stop}>{waiting?'Stop setup':outside?'Decline':'Cancel'}</Btn>}
  {changed?<Btn kind="soft" onClick={dismiss}>{outside?'Back':'Close'}</Btn>:
   waiting?<Btn kind="primary" onClick={()=>provider?approve(login.key):signIn(true)}>{provider?'Simulate successful sign-in':'Sign in privately'}</Btn>:
   <Btn kind="primary" disabled={blocked} onClick={()=>approve()}>{label}</Btn>}
 </>}>
 <div className="app-origin row"><I n={outside?'shield':'monitor'} s={16}/><span>{clients[r.client]} · {s.devices.pc.name}{input.account?' · '+accounts[input.account].name:''}</span></div>
 {changed?<p className="warning" role="alert">{pending(r)?'The account, work or access changed. Cancel and review a fresh request.':'This request has ended. No further steps will run.'}</p>:
  waiting?<section className="setup-login">
   <ToolMark name={login.tool} s={32}/><h3>{login.tool} · {accounts[login.account].name}</h3>
   <p>{provider?'Provider sign-in preview. No credentials are collected here.':'Sign in with the provider. Your assistant will never receive the code or password.'}</p>
   <small role="status">{r.local?.links.some(p=>p.session)?plural(r.local.links.filter(p=>p.session).length,'session')+' already open. ':''}Stopping leaves completed sign-ins and sessions in place.</small>
  </section>:
  <ReviewContent {...{r,plan,set:update}}/>}
 {outside&&<small className="app-trust">Review in your own Togle window. The assistant can’t approve this request.</small>}
 </Modal>
}

export function RequestTimer({sample,change}){
 const due=Math.min(...pendingRequests(sample).map(r=>r.expires))
 useEffect(()=>{
  if(!Number.isFinite(due))return
  const timer=setTimeout(()=>change(d=>expireRequests(d)),Math.max(1,due-Date.now()+1))
  return ()=>clearTimeout(timer)
 },[change,due])
 return null
}
