import {SourceNotice,AccountTerminalButton} from './source-recovery.jsx'
import React,{useEffect,useState} from 'react'
import {accounts,time} from './model.js'
import {accountRecipient,accountRecipients,iconFor} from './mcp.js'
import {geniAccess} from './host-geni.js'
import {Btn,I,Modal,ToolMark,useDesk} from './ui'
import {applySourceCheck,removalProblem,removeSourceCheck,reviewSourceCheck,reviewSourceRemoval,sourceReviewLifetime,sourceReviewProblem,sourceRows} from './check-status.js'

function SourceName({row}){
 const {s}=useDesk()

 return <div className="row check-source-name">
  <span className="check-source-icon"><I n={iconFor(row.service)} s={19}/></span>
  <div className="grow"><strong>{row.name}</strong><small>{accounts[row.account].name} · {s.devices[row.host].name}</small></div>
 </div>
}
function useExpiry(review){
 const [expired,expire]=useState(false)
 useEffect(()=>{
  expire(false)
  if(!review)return
  const timer=setTimeout(()=>expire(true),Math.max(0,review.issued+sourceReviewLifetime-Date.now()))
  return ()=>clearTimeout(timer)
 },[review])
 return [expired,expire]
}
function CheckControls({row,refresh}){
 const {s,device,change}=useDesk()
 const [review]=useState(()=>reviewSourceCheck(s,device,row.account,row.service))
 const [expired,expire]=useExpiry(review)
 if(!review)return <p className="warning">Check the assigned project and agent in Connected tools.</p>
 const stale=expired?'The five-minute review expired.':sourceReviewProblem(s,device,review)
 if(stale)return <div className="warning" role="alert">{stale} <Btn kind="text" onClick={refresh}>Refresh review</Btn></div>
 const {action,problem}=review
 function submit(which){
  if(sourceReviewProblem(s,device,review)){expire(true);return}
  change(d=>applySourceCheck(d,device,review,which))
  refresh()
 }
 const title=action==='pause'?'Pause checks':action==='resume'?'Resume checks':row.schedule==='verify'?'Verify again and schedule':'Check now and schedule'
 return <div className="check-controls">
  <div className="check-worker">
   <div className="row"><ToolMark name={review.tool} s={17}/><b>{review.tool} · {review.profile}</b></div>
   <small>Run on {s.devices[row.host].name} · {review.project}</small>
   {review.reading&&<small>{review.reading}</small>}
  </div>
  {review.codex?<p><b>{review.cadence}</b> · {review.zone}</p>:<p>One-time checks only. Recurring checks require a Codex subscription.</p>}
  {row.schedule==='verify'&&<p className="warning">Setup access changed. Checks stay paused until the original connection is verified again.</p>}
  {problem&&<p className="warning" role="alert">{problem}</p>}
  <div className="row wrap check-operations">
   <Btn kind={review.codex?'outline':'primary'} disabled={!!problem} onClick={()=>submit('once')}>Check once</Btn>
   {review.codex&&<Btn kind={action==='pause'?'soft':'primary'} disabled={!!problem&&action!=='pause'} onClick={()=>submit(action)}>{title}</Btn>}
  </div>
  <small>{review.codex&&action==='schedule'?'Scheduling starts only after a successful check. ':''}One-time checks leave the schedule unchanged.</small>
 </div>
}

export function CheckStatus({kind='inbox',account='all',service,computer,direct}){
 const {s,device,close,show,ask,showAccount}=useDesk()
 const [allSources,expand]=useState(false)
 const rows=sourceRows(s,device,kind,allSources?'all':account)
 const [key,choose]=useState(()=>service?(account==='all'?'work':account)+':'+service:null)
 const [round,next]=useState(0)
 const selected=rows.find(row=>row.key===key)
 const requested=!allSources&&computer&&key&&key===account+':'+service
 const wrongHost=requested&&s.devices[selected?.host]?.name.toLowerCase()!==computer.toLowerCase()
 const page=kind==='calendar'?'Calendar':'Inbox'
 const area=kind==='calendar'?'meetings':'inbox'
 const recipient=selected&&!direct&&accountRecipients(s,device,area).find(r=>r.account===selected.account&&r.inputs.some(i=>i.kind===selected.service))
 const refresh=()=>next(n=>n+1)
 const empty=key?'This source is unavailable to this device.':'No connected sources are available here.'
 if(direct&&!accountRecipient(s,device,direct))return <Modal title="Check status" close={close}><p role="alert">Agent access changed. Open the current connection to review its checks.</p></Modal>
 return <Modal title="Check status" close={close} className="source-status">
  {key&&!direct&&<Btn kind="text" icon="left" onClick={()=>{expand(true);choose(null)}}>All {page} sources</Btn>}
  {wrongHost?<p role="alert">This source is unavailable on {computer}. No other computer was selected. Choose all sources to review a different connection.</p>:selected?<div className="check-details">
   <SourceName row={selected}/>
   <dl aria-live="polite">
    <div><dt>Last update</dt><dd>{selected.updated}{selected.count!=null&&' · '+selected.count+' '+(selected.count===1?'item':'items')}</dd></div>
    {selected.latest&&<div><dt>Last check</dt><dd className={selected.latest.failed?'check-failed':''}>{selected.latest.failed?'Failed':'Successful'} · {time(selected.latest.at)}</dd></div>}
    <div><dt>Next check</dt><dd>{selected.next}</dd></div>
   </dl>
   {selected.latest?.failed&&<p className="warning" role="alert">The check failed. {selected.count==null?'No report was published.':'The earlier report is still available.'}</p>}
   {selected.summaryOnly&&<p>This phone has summary access. Private conversations stay on the host.</p>}
   {selected.reason?<p className="warning" role="status">{selected.reason}</p>:<CheckControls key={selected.key+':'+round} row={selected} refresh={refresh}/>}
   {(selected.reason||selected.latest?.failed)&&<SourceNotice account={selected.account} kind={selected.service} stale={selected.latest?.failed}/>}
   {!selected.reason&&!selected.latest?.failed&&<AccountTerminalButton account={selected.account} kind={selected.service}/>}
   {recipient&&<Btn icon="bot" kind="text" onClick={()=>showAccount(area,recipient)}>Open {accounts[recipient.account].name} {page} agent</Btn>}
   {!direct&&!requested&&!selected.reason&&geniAccess(s,device)==='online'&&<Btn icon="geniSpark" kind="text" onClick={()=>ask('Review '+accounts[selected.account].name+' '+selected.name+' checks on '+s.devices[selected.host].name,{stage:true})}>Manage with Geni</Btn>}
  </div>:!key&&rows.length?<div className="check-list">
   <p>Select a source to review its latest update and check schedule.</p>
   {rows.map(row=><button key={row.key} onClick={()=>choose(row.key)} aria-label={accounts[row.account].name+' '+row.name+' check status'}>
    <SourceName row={row}/>
    <div className="check-times">
     <small>{row.count==null?'No report yet':row.count+' '+(row.count===1?'item':'items')+' · '+row.updated}</small>
     <small className={row.latest?.failed?'check-failed':''}>{row.latest?.failed?'Last check failed':row.next}</small>
    </div>
    <I n="right" s={15}/>
   </button>)}
  </div>:<p role="status">{empty}</p>}
  {device==='desk'&&(!selected||selected.reason)&&<Btn kind="text" icon="settings" onClick={()=>show('settings',{tab:'accounts'})}>Connected tools</Btn>}
  <small className="status-foot"><I n="shield" s={15}/>Read-only preview · Times shown in Berlin. No checks run automatically.</small>
 </Modal>
}

export function SourceCheckDetails({row}){
 const {s,device,change,show,navigate,narrow}=useDesk()
 const [review,setReview]=useState(null)
 const [expired]=useExpiry(review?.plan)
 const current=reviewSourceRemoval(s,device,row.account,row.service)
 const issue=review&&(expired?'The removal review expired. Cancel and review the latest schedule.':removalProblem(s,device,review))
 const kind=row.service==='cal'?'calendar':'inbox'
 function remove(){
  if(!review||removalProblem(s,device,review))return
  change(d=>removeSourceCheck(d,device,review))
  navigate({routineId:null,detail:!narrow})
 }
 return <div className="source-schedule">
  <SourceName row={row}/>
  <p>{row.when} · {row.at}</p>
  <dl>
   <div><dt>Last update</dt><dd>{row.updated}</dd></div>
   <div><dt>Next check</dt><dd>{row.next}</dd></div>
  </dl>
  {review?<div className="reviewbox" role="group" aria-label="Review removal">
   <h3>Remove this background agent?</h3>
   {issue?<p className="warning" role="alert">{issue}</p>:<>
    <p>{s.devices[row.host].name} · {review.plan.project} · {review.plan.profile}</p>
    <p>This ends only these {row.name} checks for {accounts[row.account].name}. The connected tool, latest report and conversations stay available.</p>
   </>}
   <div className="row wrap"><Btn onClick={()=>setReview(null)}>Cancel</Btn>
    <Btn kind="danger" disabled={!!issue} onClick={remove}>Confirm removal</Btn>
   </div>
  </div>:<>
   <div className="row wrap">
    <Btn kind="outline" onClick={()=>show('checkStatus',{kind,service:row.service,account:row.account})}>Check status</Btn>
    {current&&<Btn kind="quiet" onClick={()=>setReview(reviewSourceRemoval(s,device,row.account,row.service))}>Remove agent</Btn>}
   </div>
   {!current&&<small>{row.reason||'To remove this check, use the owning computer or the device with the original setup permission.'}</small>}
  </>}
 </div>
}
