import {verifiedLayout} from './continuation.js'
import {sampleTime} from './work-evidence.js'
import React,{useState} from 'react'
import {useDesk,Btn,Modal,Seg,I} from './ui'
import {builds,checkBuild,recommendation,pairKey,testTogether} from './build-review.js'
import {canWrite} from './model.js'

export function Builds({visual=false}){
 const {s,device,change,close}=useDesk(),[draft,set]=useState(null),[copied,report]=useState('')
 if(visual)return <Screens/>
 if(device!=='desk')return null
 const rows=builds(s),stamp=JSON.stringify([rows.map(r=>r.key),s.integration])
 const missing=rows.find(r=>!r.current),stale=draft&&draft.stamp!==stamp
 async function copy(){
  try{await navigator.clipboard.writeText(draft.value);report('Copied. Nothing was sent.')}
  catch{report('Select the draft to copy it manually.')}
 }
 return <Modal title="Release checks" close={close} className="rmp-modal" footer={draft?<><Btn onClick={()=>{set(null);report('')}}>Back</Btn><Btn kind="primary" disabled={stale||!draft.value.trim()} onClick={copy}>Copy update</Btn></>:<>
  <Btn onClick={close}>Done</Btn><Btn kind="primary" onClick={()=>set({stamp,value:recommendation(rows,s.integration)})}>Draft update</Btn></>}>
  <div className="rows">
   <div className="rmp-status"><I n={missing?'clock':'checkCircle'}/><div><b>{missing?'Checks still needed':'Both local checks passed'}</b><p>{recommendation(rows,s.integration)}</p></div></div>
   {draft?<><strong>Use in your work app</strong><textarea aria-label="Update for my work app" rows={5} value={draft.value} onChange={e=>{set({...draft,value:e.target.value});report('')}}/>
    <small>Only the text above is copied. Use it where your organization allows. No company account is connected by this action.</small>
    {stale&&<p className="warning">Evidence changed. Review the current checks before copying.</p>}{copied&&<p role="status">{copied}</p>}</>:rows.map(r=>
    <div key={r.id} className="rmp-card">
     <div className="row wrap"><b className="grow">{r.project}</b><span className={r.current?'green':'warning'}>{!r.live?'Unavailable':r.current?'Current':'Earlier build'}</span></div>
     <small>{r.owner} · {s.devices[r.host]?.name} · {r.branch} · {r.target}</small>
     <p>{r.count} tests passed on <code>{r.seen}</code> · {r.time}</p>
     {!r.current?<Btn kind="soft" disabled={!r.live} onClick={()=>change(d=>checkBuild(d,device,r.key,'check'))}>Check current build</Btn>:
      r.reviewed?<p className="green">Claude Code reviewed {r.target} · No blocking issue reported.</p>:
      r.reviewer?<details className="rmp-info"><summary>Independent review</summary><p>Share this revision and its test results with {r.reviewer.id} for a read-only review. {r.owner} keeps the edits.</p>
       <Btn kind="soft" onClick={()=>change(d=>checkBuild(d,device,r.key,'review'))}>Ask Claude Code</Btn></details>:<small>No second profile available.</small>}
    </div>)}
   {!draft&&!missing&&s.integration?.key!==pairKey(rows)&&<Btn kind="soft" onClick={()=>change(d=>testTogether(d,device,pairKey(rows)))}>Test together</Btn>}
   <details className="rmp-info"><summary>Preview a later commit</summary><Btn kind="outline" disabled={s.apiUpdated} onClick={()=>change(d=>{d.apiUpdated=true})}>Change API revision</Btn></details>
  </div>
 </Modal>
}

function Screens(){
 const {s,close,device,change}=useDesk(),[width,size]=useState('320'),[version,side]=useState('both')
 const t=s.tasks.find(t=>t.id==='checkout'),h=t.handoff,key=[t.agent,h.base,h.files,width].join(':')
 const ready=verifiedLayout(t)&&canWrite(s,t.host,device)
 return <Modal title="Compare screens" wide close={close} className="rmp-modal" footer={<Btn onClick={close}>Done</Btn>}>
  <div className="rows">
   <small>Checkout · build at {h.base} · Files {h.checkedFiles} · Sample browser captures</small>
   <div className="row wrap"><Seg label="Checkout width" options={['320','390'].map(n=>[n,n+' px'])} value={width} set={size}/>
    <Seg label="Compare screens" options={[['before','Before'],['after','After'],['both','Both']]} value={version} set={side}/></div>
   <div className="rmp-pair">{['before','after'].filter(a=>version==='both'||a===version).map(v=>
    <div key={v} className="rmp-capture" style={{maxWidth:width+'px'}}><small>{v==='before'?'Before · 9:06 AM':'After · '+h.checkedAt}</small>
     <b>Order summary</b><div className={'rmp-price '+v}><span>Express international shipping</span><strong>$14.00</strong></div><div className="rmp-checkout">Continue to payment</div>
    </div>)}</div>
   <p>{version==='before'?'Check the shipping label on the smallest display.':'The updated label wraps and the amount stays visible.'}</p>
   {!ready&&<p className="warning">Earlier captures only. Current files {h.files} need a new check.</p>}
   <div className="rmp-list"><div className="row wrap"><span className="grow">Android emulator · {width} px</span>{s.emulated?.[key]?<b className="green">Passed · {s.emulated[key]}</b>:<Btn kind="soft" disabled={!ready} onClick={()=>change(d=>{
    const now=d.tasks.find(t=>t.id==='checkout')
    if(verifiedLayout(now)&&now.handoff.files===h.files&&now.agent===t.agent&&canWrite(d,now.host,device))(d.emulated??={})[key]=sampleTime(d)
   })}>Simulate check</Btn>}</div><div>Physical phone · Untested</div></div>
   <details className="rmp-info"><summary>Preview an outside edit</summary><Btn kind="text" disabled={!ready} onClick={()=>change(d=>{
    const now=d.tasks.find(v=>v.id==='checkout')
    if(!verifiedLayout(now)||now.handoff.files!==h.files||!canWrite(d,now.host,device))return false
    now.handoff.files='6b72d15'
    now.status='waiting'
    now.answer='Earlier check only. The checkout changed after the screen comparison.'
   })}>Change checkout files</Btn></details>
  </div></Modal>
}
