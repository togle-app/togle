import {uid} from './model.js'

// Maya's request is one example of a commitment. A sent message, a reminder
// and a read-only check have separate lifetimes. Only the review may link them.
export function answered(s){
 return !!s.replies.ship?.length&&!s.release.followUp&&!s.release.watch
}
// Only the known up-to-date final template may suggest finishing. Free-form
// replies in any language default to keeping the commitment. The choice is
// visible at review, and a missing choice at dispatch always preserves it.
export function followSuggested(check,text){
 return !(check?.complete&&check.online&&text===check.reply)
}
export function followDue(s){
 return !!s.release.followUp&&!!s.release.reminderDue
}
export function markDue(s){
 if(!s.release.followUp||s.release.reminderDue)return false
 s.release.reminderDue=true
 s.previewTime=Math.max(885,s.previewTime||555)
 return true
}
export function recordReply(s,follow){
 if(follow){
  s.release.followUp=true
  delete s.handled.ship
  delete s.snoozed.ship
 }else{
  delete s.release.followUp
  delete s.release.reminderDue
  s.release.watch=null
 }
 delete s.release.draftVersion
 delete s.release.draftBase
}
export function dismissReminder(s){
 if(!s.release.followUp)return false
 delete s.release.followUp
 delete s.release.reminderDue
 return true
}

// Regular conversations can each carry one local reminder. Keep it attached
// to the source identity, even if an account is temporarily unavailable.
export function reminderKey(s,m){
 if(!m||m.summaryOnly||m.id==='ship'||m.id==='csv'&&s.stagingRequest)return null
 const kind=m.kind||'mail',b=s.bindings[m.account]?.[kind]
 // A profile or computer may change without changing the actual mailbox.
 // Some tools expose more than one mailbox under the same provider source.
 const tool=b&&s.agents.find(a=>a.id===b.id)?.tools?.[kind]
 const links=tool?.link?tool.links?.filter(l=>l.id===tool.link&&l.source===b.source):[]
 if(tool?.link&&links?.length!==1)return null
 const mailbox=links[0]?.mailboxId||tool?.link||b?.source
 return b&&JSON.stringify([m.account,kind,b.source,mailbox,m.id])
}
export const threadReminder=(s,m)=>s.followUps?.[reminderKey(s,m)]
// Retain the conversation, but an answer or triage choice made before a
// new incoming request cannot satisfy that request.
export function newIncoming(s,m){
 ;(s.replyStart??={})[m.id]=s.replies[m.id]?.length||0
 delete s.seen[m.id]
 delete s.handled[m.id]
 delete s.snoozed[m.id]
 m.unread=true
 m.priority=true
}
export const newerRequest=(s,m)=>s.replyStart?.[m.id]!=null&&(s.replies[m.id]?.length||0)<=s.replyStart[m.id]
export const reminderDue=(s,row)=>!!row&&row.at<=(s.previewTime||555)

// Some desktop WebKit versions expose the time field as plain text.
// Keep incomplete input editable and never send a NaN or an invalid time.
export function reminderMinute(value){
 const parts=/^([01]\d|2[0-3]):([0-5]\d)$/.exec(value)
 return parts?Number(parts[1])*60+Number(parts[2]):null
}

// Only explicit, same-day times in the example language suggest a deadline.
// A vague promise still offers an editable reminder in the review.
export function suggestedReminder(s,m,text){
 const saved=threadReminder(s,m)
 const now=s.previewTime||555
 const promise=/\b(?:i(?:['’]ll| will)|we(?:['’]ll| will))\s+(?:check|verify|follow up|update|confirm|send|share|get back|let you know|take a look|reply|review|test)\b/i.test(text)
 const clock=promise&&!/\b(tomorrow|next|monday|tuesday|wednesday|thursday|friday|saturday|sunday)\b/i.test(text)&&
  text.match(/\b(?:before|by)\s+(?:(noon)|(\d{1,2})(?::([0-5]\d))?\s*(am|pm))\b/i)
 const when=clock&&(clock[1]?720:+clock[2]>=1&&+clock[2]<=12?
  (+clock[2]%12+(clock[4].toLowerCase()==='pm'?12:0))*60+Number(clock[3]||0):null)
 const at=when&&when>now?Math.max(now,when-15):saved?.at??Math.min(1439,now+60)
 return {on:!!saved||!!(when&&when>now),at,promise,deadline:when&&when>now?when:null}
}
export function saveThreadReminder(s,m,choice,stamp){
 const key=reminderKey(s,m)
 if(!key||choice===undefined)return
 if(choice===null){delete s.followUps?.[key];return}
 // Rebase the reminder on the evidence the person just reviewed. Otherwise
 // a newer progress reply would keep reopening an already reviewed change.
 ;(s.followUps??={})[key]={key,account:m.account,kind:m.kind||'mail',thread:m.id,at:choice,stamp,version:uid()}
 delete s.handled[m.id]
 delete s.snoozed[m.id]
}
export function nextReminder(s){
 return Math.min(...Object.values(s.followUps||{}).filter(row=>!reminderDue(s,row)).map(row=>row.at),
  s.release.followUp&&!s.release.reminderDue?885:Infinity)
}
export function advanceReminders(s,at){
 if(!Number.isFinite(at)||nextReminder(s)!==at)return false
 if(at>=885)markDue(s)
 s.previewTime=Math.max(at,s.previewTime||555)
 return true
}
