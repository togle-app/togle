import React,{useState} from 'react'
import {Btn,I,Modal,Orb,useDesk} from './ui'
import {hasPro,missingReports,planStatus,restoreReports,serviceReady,setSync,waitlist} from './plans.js'
import {planAction,signIn} from './access.js'

const offers={
 monitor:['Keep watching while you’re away','Pro can follow checks and deployments on services you choose, even when your laptop sleeps. Local agents still need an awake computer.','Continue locally'],
 live:['Ask privately during a call','Pro can answer questions using the meeting and project details you select. Live answers need a separate AI connection. You can keep taking notes for free.','Back to meeting'],
 studio:['Use Togle Microphone','Pro includes Studio microphone cleanup. You can keep using your physical microphone with Free.','Keep current input'],
 remote:['Reach your agents remotely','Pro connects your devices through Togle. Each computer must be online and you choose what to share. Local work stays free.','Continue locally'],
 history:['Back up your history','Pro can sync report history across computers. Your local records stay on this computer on either plan.','Keep history local']
}
const free=['Local sessions, chat and terminal','Geni coordination and local schedules','Inbox, calendar and meeting prep','Transcripts, recaps and local history']
const extras=['Hosted monitoring and deadline alerts','Remote access to online devices','Private live answers and Togle Studio','History backup and sync']

function PlanCard({pro,active}){
 return <section className={'offer-card'+(pro?' paid':'')}>
  <div className="row"><b className="grow">{pro?'Togle Pro':'Togle Free'}</b>{active&&<small>Current plan</small>}</div>
  <div className="offer-price"><strong>{pro?'$8':'$0'}</strong> / month{pro?' · proposed':''}</div>
  <p>{pro?'Everything in Free, plus':'On your computer or server'}</p>
  <ul>{(pro?extras:free).map(text=><li key={text}><I n="check" s={14}/>{text}</li>)}</ul>
 </section>
}

export function PlanDialog({feature,close}){
 const {s,device,change}=useDesk()
 const [confirm,setConfirm]=useState(false)
 const [message,say]=useState('')
 const {online,ending}=s.plan
 const signed=s.prefs.shared.signedIn
 const pro=hasPro(s),joined=planStatus(s)==='waitlist'
 const offer=offers[feature]
 const title=pro&&!online?'Pro services unavailable':offer?.[0]||(pro?'Manage plan':'Compare plans')
 function update(fn,text){
  say(change(fn)?text:'Something changed. Check your account and try again.')
  setConfirm(false)
 }
 const act=(action,text)=>update(d=>planAction(d,device,action),text)
 const end=()=>act('expire','Pro ended. Togle Free is active and your local history is still here.')
 return <Modal title={title} close={close} wide={!offer} className="offer-modal" footer={<>
  <Btn onClick={close}>{offer?.[2]||'Done'}</Btn>
  {!signed?<Btn kind="primary" onClick={()=>update(d=>signIn(d,device,true),'Signed in to the sample account.')}>Sign in to preview</Btn>
   :!online?<Btn kind="primary" onClick={()=>act('restore','Pro services are available again.')}>Restore sample service</Btn>
   :!pro?<Btn kind={joined?'outline':'primary'} onClick={()=>update(d=>waitlist(d,device,!joined),joined?'Removed from the sample waitlist.':'You’re on the sample waitlist. Togle Free is still active.')}>{joined?'Leave waitlist':'Join Pro waitlist'}</Btn>
   :!offer&&ending?<Btn kind="primary" onClick={()=>act('resume','Renewal resumed in this preview.')}>Keep Pro</Btn>
   :!offer&&<Btn kind="outline" onClick={()=>confirm?act('cancel','Renewal cancelled. Pro stays active until the period ends.'):setConfirm(true)}>{confirm?'Confirm cancellation':'Cancel renewal'}</Btn>}
 </>}>
  <div className="offer-body">
   {offer?<><div className="row"><Orb s={22}/><strong>Togle Pro · $8 USD / month proposed</strong></div><p>{offer[1]}</p></>:
    <div className="offer-grid"><PlanCard active={!pro}/><PlanCard pro active={pro}/></div>}
   {signed&&!online?<p className="warning">Managed features are paused. Keep using local sessions, drafts and schedules.</p>
    :confirm?<p className="warning">At the end of the period, remote access, hosted watches, sync, Studio and live answers stop. Your local work and history stay available.</p>
    :pro?<p>{ending?'Renewal is off. Pro remains available through the current period.':'Pro is active in this sample workspace.'}</p>
    :!message&&<p>{joined?'You’re on the Pro waitlist. Your plan is still Free.':signed?'Join the waitlist for a launch email. Your plan stays Free.':'Sign in to join the Pro waitlist. Use Free without signing in.'}</p>}
   {message&&<div className="offer-result" role="status">{message}</div>}
   <small>Sample only · No email or payment. Prices in USD. Both plans use your own AI accounts. Provider charges may apply.</small>
   {!offer&&signed&&!confirm&&online&&<div className="sample-actions">
    <small>Preview controls</small>
    {!pro?<Btn kind="text" onClick={()=>act('preview','Previewing Pro. No subscription was purchased.')}>Preview Pro</Btn>:
     <>{ending&&<Btn kind="text" onClick={end}>Preview period end</Btn>}<Btn kind="text" onClick={()=>act('outage','Sample outage started.')}>Simulate outage</Btn></>}
   </div>}
  </div>
 </Modal>
}

export function AccountPlan(){
 const {s,device,show,change}=useDesk()
 const [review,setReview]=useState(false)
 const [message,say]=useState('')
 const pro=hasPro(s),status=planStatus(s),ready=serviceReady(s)
 const {ending,sync,backup}=s.plan
 const name=pro?'Togle Pro':'Togle Free'
 const state=pro?!ready?'Service unavailable · Local work continues':ending?'Renewal off · Pro until period end':'Sample subscription':
  status==='waitlist'?'On the Pro waitlist':status==='expired'?'Pro ended · Local history retained':'Local workspace · $0'
 const toggle=()=>{if(change(d=>setSync(d,device,!sync))){say(sync?'Sync stopped. Existing reports are unchanged.':'History sync is on.');setReview(false)}}
 const missing=missingReports(s)
 return <div className="block account-plan">
  <div className="setting-row"><Orb s={26}/><div className="grow"><b>{name}</b><small>{state}</small></div>
   {device==='desk'?<Btn kind="soft" onClick={()=>show('plan')}>{pro?'Manage plan':'Compare plans'}</Btn>:<small>Manage on desktop</small>}</div>
  {device==='desk'&&<>
   <div className="setting-row"><div className="grow"><b>History backup & sync</b><small>{!pro?'Local history stays on this computer.':sync?ready&&s.live.pc?'Sync on · '+backup.length+(backup.length===1?' report saved':' reports saved'):'Sync paused until reconnected':'Off · Your reports stay local.'}</small></div>
    <Btn kind="text" onClick={()=>pro?setReview(!review):show('plan',{feature:'history'})}>{pro?review?'Hide details':'Review sync':'See options'}</Btn></div>
   {pro&&review&&<div className="offer-body sync-review">
    <p>Sync scheduled report titles, times, results and summaries from this computer. Prompts, terminal output and meeting notes stay private.</p>
    {!ready||!s.live.pc?<small>Reconnect to access saved reports.</small>:<>
     {backup.length>0&&<small>{backup.length} saved · {missing.length} missing locally</small>}
     {missing.map(row=><div key={row.id}><b>{row.title}</b><small>{row.when} · {row.summary}</small></div>)}
     {!!missing.length&&<Btn kind="soft" onClick={()=>{if(change(d=>restoreReports(d,device)))say('Missing reports restored. Local reports were kept.')}}>Restore missing reports</Btn>}
    </>}
    <div><Btn kind="outline" disabled={!sync&&(!ready||!s.live.pc)} onClick={toggle}>{sync?'Stop sync':'Enable sync'}</Btn></div>
   </div>}
   {pro&&message&&<small role="status">{message}</small>}
  </>}
 </div>
}
