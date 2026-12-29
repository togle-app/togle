// Illustrative comparison for the pricing pilot. One prior observation is
// already on the phone. The optional copy can only carry a later signed result
// in the intended design. No networking or encryption runs in this mock.
import {phoneMember,grantProof} from './access.js'
import {serviceReady} from './plans.js'

export const initialCopy=()=>({step:'choose',enabled:false,previous:{passed:47,time:'9:15 AM',rev:'84cf321'}})
const scope=s=>grantProof(s,'phone','vps','project')
export const copyAccess=s=>!!(s.resultCopy&&phoneMember(s)&&s.grants.vps?.tasks&&s.devices.vps&&s.resultCopy.fence===scope(s))
export function resultTrial(s,device,action){
 const e=s.resultCopy
 if(!copyAccess(s)||!serviceReady(s))return false
 if(device==='desk'&&e.step==='choose'&&s.live.vps){
  if(action==='enable'||action==='disable'){e.enabled=action==='enable';return true}
  if(action!=='advance')return false
  e.step='due'
  s.previewTime=870
  if(e.enabled)e.sealed={passed:48,time:'11:40 AM',rev:e.previous.rev}
  s.live.vps=false
  return true
 }
 if(e.step!=='due')return false
 if(device==='phone'&&action==='read'&&s.live.phone&&!e.open){
  e.open=true
  if(e.enabled&&e.sealed&&e.sealed.rev===e.previous.rev)e.received={...e.sealed}
  return true
 }
 if(device==='desk'&&action==='delete'&&e.sealed){
  delete e.sealed
  e.enabled=false
  return true
 }
 if(device==='desk'&&action==='reset'){
  s.live.vps=true
  delete s.previewTime
  s.resultCopy={...initialCopy(),fence:scope(s)}
  return true
 }
 return false
}
export function copyExample(s){
 s.resultCopy={...initialCopy(),fence:scope(s)}
}
export function phoneCopy(s){
 if(!copyAccess(s))return null
 const {step,open,received,previous}=s.resultCopy
 return {step,open,previous,...open&&received?{received}:{}}
}
