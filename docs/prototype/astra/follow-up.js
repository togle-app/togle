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
 s.previewTime=885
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
