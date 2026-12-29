// This panel is available in the design case only. It is intentionally
// separate from the everyday workspace and makes no outside connections.
import React,{useState} from 'react'
import {useDesk,Btn,Field,Modal} from './ui'
import {actions,contract,example,examples} from './app-contract.js'
import {appCall,clients,keyFor,stopRequests} from './app-requests.js'

const json=value=>JSON.stringify(value,null,2)
function download(){
 const link=document.createElement('a')
 const url=URL.createObjectURL(new Blob([json(contract)],{type:'application/json'}))
 link.href=url
 link.download='togle-app-actions-proposal.json'
 link.click()
 setTimeout(()=>URL.revokeObjectURL(url),1000)
}
export function AppLab({previous,initial='agents.setup'}){
 const {s,change,device,close,show}=useDesk()
 const [client,caller]=useState(previous?.client||'desktop')
 const [action,pick]=useState(previous?.action||initial)
 const [body,edit]=useState(previous?.body||json(example(initial)))
 const [last,setLast]=useState(previous?.id)
 const [answer,report]=useState(()=>{
  if(!previous)return null
  return appCall(structuredClone(s),previous.client,{v:1,method:'status',id:previous.id})
 })
 const [cursor,mark]=useState(previous?.cursor||0)
 const [bad,invalid]=useState(false)
 const stopped=!!s.appActions?.blocked[client]
 const record=last&&keyFor(s,client,last)
 const review=record&&['needs_user','waiting_for_sign_in'].includes(answer?.status)
 const sequence=(s.appActions?.history||[]).filter(r=>r.client===client).length+1
 function choose(name,who=client){
  caller(who);pick(name);invalid(false);report(null)
  if(client!==who)mark(0)
  const n=who===client?sequence:(s.appActions?.history||[]).filter(r=>r.client===who).length+1
  edit(json(example(name,n)))
 }
 function run(method){
  let request
  try{request=method?{v:1,method,...(method==='events'?{after:cursor}:method==='describe'?{}:{id:last})}:JSON.parse(body)}
  catch{invalid(true);return}
  invalid(false)
  const response=change(d=>appCall(d,client,request))
  if(response.id)setLast(response.id)
  if(response.cursor!==undefined)mark(response.cursor)
  report(response)
 }
 function toggle(){
  change(d=>stopRequests(d,device,client,!stopped));report(null)
 }
 if(device!=='desk')return null
 return <Modal wide className="app-lab" title="App actions API" close={close} footer={<>
  <Btn kind="text" onClick={download}>Download contract</Btn><span className="grow"/>
  <Btn onClick={close}>Close</Btn>
  {review&&<Btn kind="primary" onClick={()=>show('appReview',{ticket:record,lab:{previous:{client,action,body,id:last,cursor}}})}>Review in Togle</Btn>}
 </>}>
 <p>Offline design example · No CLI, account or network is used.</p>
 <div className="lab-panes">
  <section>
   <h3>1 · Assistant request</h3>
   <Field title="Sample caller"><select aria-label="Sample caller" value={client} onChange={e=>choose(action,e.target.value)}>
    <option value="desktop">{clients.desktop} · Work and Personal</option>
    <option value="script">{clients.script} · Work only</option>
   </select></Field>
   <Field title="Example action"><select aria-label="Example action" value={action} onChange={e=>choose(e.target.value)}>{examples.map(name=><option key={name} value={name}>{actions[name].label}</option>)}</select></Field>
   <textarea aria-label="Request JSON" spellCheck={false} value={body} onChange={e=>{edit(e.target.value);invalid(false)}}/>
   {bad&&<small role="alert">Enter a valid JSON object. Nothing ran.</small>}
   <div className="row wrap"><Btn kind="soft" onClick={()=>run()}>Simulate request</Btn><Btn onClick={()=>choose(action)}>New example</Btn></div>
  </section>
  <section>
   <h3>2 · Caller’s receipt</h3>
   {answer?<pre role="status" tabIndex={0}>{json(answer)}</pre>:<p className="lab-empty">{stopped?'Requests from this caller are stopped.':'Simulate a request, then review it as the owner. Only the result shown here goes back to the caller.'}</p>}
   <div className="row wrap lab-tools">
    <Btn kind="outline" disabled={!last} onClick={()=>run('status')}>Status</Btn>
    <Btn kind="outline" onClick={()=>run('events')}>Events</Btn>
    <Btn kind="outline" onClick={()=>run('describe')}>Describe</Btn>
    <Btn kind="outline" disabled={!last} onClick={()=>run('cancel')}>Cancel request</Btn>
   </div>
   <small>Retry the same JSON to retrieve the original receipt. A different action needs a new ID.</small>
   <div className="row"><Btn kind="text" onClick={toggle}>{stopped?'Allow requests':'Stop access'}</Btn></div>
  </section>
 </div>
 <details className="lab-contract"><summary>Proposed MCP and CLI contract</summary>
  <p>Both adapters would ask the local host. The caller cannot choose its identity or approve its own request.</p>
  <pre tabIndex={0}>{json(contract)}</pre>
 </details>
 </Modal>
}
