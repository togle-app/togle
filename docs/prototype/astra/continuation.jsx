import React,{useState} from 'react'
import {useDesk,Btn,Modal,ToolMark} from './ui'
import {alternatives,stillOwner,workPacket,advanceWork,latePatch,originalDraft,verifiedLayout} from './continuation.js'

export function Continuation({task:t}){
 const {s,device,change,go,show,notify}=useDesk(),h=t.handoff
 const owner=s.sessions.find(x=>x.id===t.agent)
 if(!owner||device!=='desk')return <p>{h.reclaimed?'Handoff withdrawn.':verifiedLayout(t)?'Review complete.':'Paused at the usage limit. Manage the next edit on your computer.'}</p>
 const act=(action,now=h.reset||Date.now())=>{if(!change(d=>advanceWork(d,device,h.rev,action,null,now)))notify('Check the owner and connection. Work stays paused.')}
 if(h.reclaimed)return <div className="rmp-card"><b>Handoff withdrawn</b><p>Original session unlocked. Late edits stay separate until you review them.</p>
  <Btn kind="soft" onClick={()=>go('agents',h.original)}>Original session</Btn>
  {h.separate?<details open className="rmp-info"><summary>Late patch · Not applied</summary><small>{h.separate.file} · {h.separate.base}</small><pre>{h.separate.patch}</pre></details>:
   <details className="rmp-info"><summary>Preview a late return</summary><Btn kind="text" onClick={()=>change(d=>latePatch(d,device,h.revoked))}>Simulate late patch</Btn></details>}</div>
 if(h.finished)return <div className="rmp-card"><b>{owner.tool} · {s.devices[owner.host].name}</b>
  <p>{t.agent===h.original?'Resumed in the original session at reset.':'Original session unlocked. Review changes before editing.'}</p>
  <small>{h.base} · Files {h.checkedFiles} · {h.checkedAt}</small>
  {!verifiedLayout(t)&&<p className="warning">Files changed after the check. Verify the new version before relying on it.</p>}
  <div className="row wrap">{t.agent!==h.original&&<Btn kind="outline" onClick={()=>go('agents',h.original)}>Original session</Btn>}
   <Btn kind="soft" onClick={()=>show('builds',{visual:true})}>Compare screens</Btn></div></div>
 const valid=stillOwner(s,t)
 return <div className="rmp-card">
  <small>Claude Code · {s.devices[t.host].name} · Work</small>
  <h3>{h.receipt?'Waiting for a handoff receipt':h.missed?'Missed the 3 PM reset':h.schedule?'Resume scheduled for 3 PM':'Usage limit reached'}</h3>
  <p>The desktop check passed. One local edit is saved. The 320 px check is still open.</p>
  {!valid&&<p className="warning">Check the original host, project instructions and profile. Only the reviewed checkout can resume.</p>}
  {h.receipt?<><p>Both sessions are on hold until the host confirms who owns the next edit. Checking never repeats the request.</p><Btn kind="primary" disabled={!valid} onClick={()=>act('receipt')}>Check receipt</Btn> <Btn kind="outline" onClick={()=>act('reclaim')}>Take it back</Btn>
    <small>Taking it back cancels this transfer. A late patch cannot overwrite your files.</small></>:<>
   <p className="meta">{h.missed?'Your computer was away. Review the files before continuing.':h.schedule?'Editing the original draft cancels the schedule. Files and access are checked again at reset.':h.reset?'Provider reset · 3 PM Berlin time':'The provider has not supplied a reset time.'}</p>
   <div className="row wrap">
    {h.missed?<Btn kind="primary" disabled={!valid} onClick={()=>act('manual')}>Resume now</Btn>:h.schedule?<Btn kind="outline" onClick={()=>act('cancel')}>Cancel resume</Btn>:<Btn kind="primary" disabled={!valid} onClick={()=>act(h.reset?'schedule':'check')}>{h.reset?'Resume at reset':'Check allowance'}</Btn>}
    <Btn kind="outline" disabled={!valid} onClick={()=>show('handoff')}>Continue with another agent</Btn>
   </div>
   {h.schedule&&<details className="rmp-info"><summary>Preview timing</summary><Btn kind="soft" disabled={!valid} onClick={()=>act('resume')}>Simulate reset</Btn><Btn kind="text" disabled={!valid} onClick={()=>act('resume',h.reset+3600000)}>Simulate missed reset</Btn></details>}
  </>}
 </div>
}

export function Handoff(){
 const {s,device,change,close,notify}=useDesk(),t=s.tasks.find(t=>t.id==='checkout')
 const [included,include]=useState(''),draft=originalDraft(s)
 const [choice,pick]=useState(''),[drop,delay]=useState(false),[signIn,review]=useState(null)
 if(device!=='desk'||!t?.handoff||!stillOwner(s,t)||t.handoff.receipt)return <Modal title="Continue work" close={close}><p>Ownership or access changed. Review the current task before continuing.</p></Modal>
 const options=alternatives(s,t),p=options.find(a=>a.token===choice)
 const move=p&&p.host!==t.host,conflict=t.handoff.targets.vps==='conflict'
 const needs=options.find(a=>a.issue==='Sign in privately')
 if(signIn)return <Modal title="Connect Codex privately" close={()=>review(null)} footer={<><Btn onClick={()=>review(null)}>Cancel</Btn>
  <Btn kind="primary" disabled={needs?.token!==signIn} onClick={()=>{
   if(change(d=>{
    const task=d.tasks.find(t=>t.id==='checkout')
    const row=alternatives(d,task).find(a=>a.token===signIn&&a.issue==='Sign in privately')
    const target=row&&d.profiles.find(p=>p.id===row.id&&p.host===row.host)
    if(!target||!stillOwner(d,task))return false
    delete target.needsLogin
    target.generation=(target.generation||0)+1
    return true
   }))review(null)
  }}>Simulate provider sign-in</Btn></>}>
  <div className="rows"><b>{needs?.label} · Work · {s.devices[needs?.host]?.name}</b>
   <p>Sign in with the provider on that computer. Only the connection status returns here. Never paste a password, key or verification code into an agent prompt.</p>
   <small>The handoff still needs your approval. This example opens no website and collects nothing.</small></div></Modal>
 function accept(){
  if(change(d=>advanceWork(d,device,t.handoff.rev,drop?'uncertain':'handoff',choice,Date.now(),included)))close()
  else notify('Recheck the selected profile and working copy. No work started.')
 }
 return <Modal title="Continue work" close={close} className="rmp-modal" footer={<><Btn onClick={close}>Cancel</Btn><Btn kind="primary" disabled={!p||!!p.issue} onClick={accept}>{move?'Transfer and continue':'Confirm handoff'}</Btn></>}>
  <div className="rows">
   <p>Pick one agent to finish the check. Claude’s original session and unsent draft stay on {s.devices[t.host].name}.</p>
   <div className="rmp-list">{options.map(a=><label className="row" key={a.host+a.id}>
    <input type="radio" name="replacement" aria-label={a.label} checked={p===a} onChange={()=>pick(a.token)} disabled={!!a.issue}/>
    <ToolMark name={a.tool}/><span className="grow"><b>{a.tool} · {s.devices[a.host].name}</b><small>{a.label} · {a.issue||a.route}</small></span>
   </label>)}</div>
   {needs&&<Btn kind="soft" icon="lock" onClick={()=>review(needs.token)}>Sign in privately</Btn>}
   {choice&&!p&&<p className="warning">The target changed. Select an available profile again.</p>}
   {p&&<><strong>{move?'Copy one patch to '+s.devices[p.host].name:'Continue in this checkout'}</strong>
    <pre>{workPacket(t)}</pre>
    <small>Files {t.handoff.files} · Running commands known to Togle · {t.handoff.commands.join(', ')||'None'}. External processes can still edit files.</small>
    {draft&&<label className="row"><input type="checkbox" aria-label="Include unsent draft" checked={!!included&&included===draft} onChange={e=>include(e.target.checked?draft:'')}/><span>Include unsent draft<br/>{draft}</span></label>}
    <p>{move?'Same verified repository and base. The original working copy stays on this computer. ':''}Only the reviewed text and patch follow the task. Private chats, mail, credentials and command approvals stay behind. The receiving agent uses its own project instructions.</p>
    {t.handoff.schedule&&<p className="warning">Confirming cancels the scheduled resume.</p>}</>}
   <details className="rmp-info"><summary>Preview interruptions</summary>
    <label className="row"><input type="checkbox" checked={drop} onChange={e=>delay(e.target.checked)}/>Delay the receipt</label>
    {options.some(a=>a.host==='vps')&&<Btn kind="text" onClick={()=>change(d=>advanceWork(d,device,t.handoff.rev,conflict?'clean':'conflict'))}>{conflict?'Restore clean copy':'Simulate conflicting edits'}</Btn>}
   </details>
  </div>
 </Modal>
}
