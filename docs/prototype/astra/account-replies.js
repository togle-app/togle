import {accounts,appointments,isNew,people,times} from './model.js'
import {accountRecipient,kindOf} from './mcp.js'
import {mailGroup} from './attention.js'
import {routeText} from './intents.js'

// The direct chat has no workspace commands or global fallback. Results and
// actions come only from the recipient's current account and tool assignments.
export function accountReply(s,device,ref,text){
 const r=accountRecipient(s,device,ref)
 if(!r?.ready)return {kind:'unavailable'}
 const q=routeText(text,r.page),calendar=r.page==='meetings'
 const outside=calendar?/\binbox\b|\bslack\b|\bjira\b|\bemails?\b/i:/\bcalendars?\b|\bagenda\b/i
 if(q.account&&q.account!==r.account||outside.test(text)||/^(?:\/|!)[^ ]+|\b(?:both|all) (?:my )?(?:accounts|calendars|inboxes)\b|\b(?:work and personal|personal and work)\b/i.test(text))return {kind:'scope'}
 const selected=r.inputs.filter(i=>!q.source||i.kind===q.source)
 if(!selected.length)return {kind:'scope'}
 const kinds=selected.map(i=>i.kind)
 if(/\b(schedule checks?|check now|check once|stop|refresh|pause|resume|restart|sync|sources?|connections?|tools?|controls?|checks?|monitoring)\b/i.test(text)&&!/\brelease checks?\b/i.test(text))return {kind:'controls',kinds}
 const ready=selected.filter(i=>!i.issue).map(i=>i.kind)
 if(!ready.length)return {kind:'controls',kinds}
 if(calendar){
  const day=q.hint.day??0
  const events=appointments(s).filter(e=>e.account===r.account)
  if(q.intent==='free'){
   const check=s.sourceChecks?.[r.account+':cal']
   if(check?.binding===r.inputs[0].version&&check.last?.failed)return {kind:'stale',kinds}
   const duration=q.hint.duration||30
   return {kind:'free',day,duration,slots:times({...s,events},day,duration,null,[]).filter(t=>!t.reason&&(q.hint.at==null||q.hint.at===t.at)).slice(0,3)}
  }
  return {kind:'events',day,items:events.filter(e=>e.day===day),prepare:q.intent==='brief'}
 }
 const draft=['reply','revise'].includes(q.intent)
 const all=draft||/\ball\b|\bevery\b/i.test(text)
 const unread=/\bunread\b/i.test(text)
 const items=s.inbox.filter(m=>m.account===r.account&&!m.summaryOnly&&ready.includes(kindOf(m)))
  .filter(m=>!q.hint.guests.length||q.hint.guests.includes(m.who))
  .filter(m=>unread?isNew(s,m):all||mailGroup(s,m,device)==='Your turn')
 const label=unread?'Unread messages':draft?'Choose a conversation for the draft':all?'All messages':'Needs a reply'
 return {kind:'messages',items,draft,label,description:accounts[r.account].name+(q.hint.guests.length?' · '+q.hint.guests.map(id=>people[id].name).join(', '):'')}
}
