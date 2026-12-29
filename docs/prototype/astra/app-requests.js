// In-memory stand-in for Togle's local host. Only the action names below
// are available to callers. Owner review never goes through this API.
import {contract,actions,validCall,stable,matches} from './app-contract.js'
import {reviewLifetime} from './session-state.js'
import {canWrite,uid} from './model.js'
import {geniAccess} from './host-geni.js'
export const clients={geni:'Geni',desktop:'Desktop assistant',script:'Local script',person:'You'}
export const isOutside=client=>client==='desktop'||client==='script'
const error=code=>({v:1,error:code,message:contract.errors[code]})
const records=s=>s.appActions?.history||[]
const receipt=r=>({v:1,id:r.call.id,action:r.call.action,status:r.status,...(r.result?{result:structuredClone(r.result)}:{})})
export const findRequest=(s,key)=>records(s).find(r=>r.key===key)
export const pending=r=>['needs_user','waiting_for_sign_in'].includes(r?.status)
export const pendingRequests=s=>records(s).filter(pending)
const owned=(s,client,id)=>records(s).find(r=>r.client===client&&r.call.id===id)
export const keyFor=(s,client,id)=>owned(s,client,id)?.key

function finish(s,r,status,result){
 r.status=status
 if(result)r.result=result
 const list=s.appActions.events
 list.push({client:r.client,event:receipt(r)})
 return receipt(r)
}
export function awaitSignIn(s,r,token){
 r.approved=token
 return finish(s,r,'waiting_for_sign_in')
}
export function stopRequests(s,device,client,stopped){
 if(device!=='desk'||s.viewer==='phone'||!isOutside(client)||!s.live.pc)return false
 const state=s.appActions??={history:[],events:[],blocked:{}}
 state.blocked[client]=stopped
 if(stopped)for(const r of pendingRequests(s))if(r.client===client)finish(s,r,'cancelled')
 return true
}
export function declineRequest(s,device,key){
 const r=findRequest(s,key)
 if(device!=='desk'||s.viewer==='phone'||!pending(r))return false
 finish(s,r,r.approved?'cancelled':'declined')
 return true
}
export function expireRequests(s,now=Date.now()){
 for(const r of pendingRequests(s))if(now>=r.expires)finish(s,r,'cancelled')
}
export function completeRequest(s,r,result,local){
 if(!pending(r)||!matches(actions[r.call.action].result,result))return false
 r.local=local
 finish(s,r,'done',result)
 return true
}
export const readyFor=(s,client)=>s.viewer!=='phone'&&canWrite(s,'pc','desk')&&Object.hasOwn(clients,client)&&
 !s.appActions?.blocked[client]&&(client!=='geni'||geniAccess(s,'desk')==='online')

// The caller is assigned by the host, never by the contents of a request.
// All requests are serialized per caller. A rejected request isn't accepted.
export function appCall(s,client,body,now=Date.now()){
 if(!readyFor(s,client))return error('unavailable')
 if(body?.method==='request'&&typeof body.action==='string'&&!Object.hasOwn(actions,body.action))return error('unsupported')
 if(!validCall(body))return error('invalid_request')
 if(body.method==='describe')return {v:1,actions:structuredClone(actions)}
 expireRequests(s,now)
 if(body.method==='events'){
  const list=(s.appActions?.events||[]).filter(x=>x.client===client)
  if(body.after>list.length)return error('invalid_request')
  return {v:1,cursor:list.length,events:list.slice(body.after).map(x=>structuredClone(x.event))}
 }
 const prev=owned(s,client,body.id)
 if(body.method==='status'||body.method==='cancel'){
  if(!prev)return error('not_found')
  if(body.method==='cancel'&&pending(prev))return finish(s,prev,'cancelled')
  return receipt(prev)
 }
 if(prev)return stable(body)===stable(prev.call)?receipt(prev):error('id_conflict')
 // The script in the walkthrough is limited to Work. The host applies the
 // scope before resolving even a single local resource.
 if(client==='script'&&(body.input.account==='personal'||body.input.agents?.some(a=>a.account==='personal')||body.action==='workspace.open'))return error('unavailable')
 if(pendingRequests(s).some(r=>r.client===client))return error('busy')
 if(records(s).filter(r=>r.client===client).length>=100)return error('full')
 const record={key:uid(),client,call:structuredClone(body),expires:now+reviewLifetime,owner:s.devices.pc.pairedRevision}
 const state=s.appActions??={history:[],events:[],blocked:{}}
 state.history.push(record)
 return finish(s,record,'needs_user')
}
export function requestReview(s,client,action,input,extra={}){
 const id=uid()
 const response=appCall(s,client,{v:1,method:'request',id,action,input})
 if(response.error)return null
 const row=owned(s,client,id)
 if(!isOutside(client))row.context=extra
 return row.key
}
