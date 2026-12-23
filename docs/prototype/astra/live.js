// Desktop owns the sample call. Only the recap and suggested follow-up are shared.
export function startMeeting(s,event,device,now){
 if(device!=='desk'||!s.assistants.pc.enabled||s.call||!event?.id||s.recaps[event.id]||!s.live.pc)return false
 s.call={id:event.id,device,event:{...event},started:now,paused:null,offset:0,questions:[],draft:'',view:'transcript'}
 return true
}
export function elapsed(call,now){
 return Math.max(0,Math.floor(((call.paused??now)-call.started-call.offset)/1000))
}
export function pauseMeeting(s,device,now){
 const c=s.call
 if(!c||c.device!==device)return false
 if(c.paused==null)c.paused=now
 else {c.offset+=now-c.paused;c.paused=null}
 return true
}
export function scriptFor(e){
 const [a='maya',b='alex']=e.guests
 const release=e.source==='launch'||['standup','design'].includes(e.id)
 const personal=e.account==='personal'
 const topic=release?'the Storefront release':personal?'our plans for the week':e.title
 const issue=release?'the last export check':personal?'the timing':'the timeline'
 const action=release?'Confirm the final CSV export with Leo':personal?'Confirm the time with '+(e.guests.length?'the group':'the organizer'):'Send a follow-up for '+e.title
 const rows=[
  [0,a,'Can we start with '+topic+'? We need a decision today.'],
  [5,b,release?'The dates look right in Tokyo and Berlin. New York still needs a final check.':'The plan looks good. We still need to confirm '+issue+'.'],
  [12,a,'I can share an update this afternoon. What should I tell everyone?'],
  [20,b,release?'Let’s wait for the last result before we promise Friday.':'Let’s verify '+issue+' before we commit.'],
  [33,a,'Could we get that by two? I’d like a little time to prepare.'],
  [47,b,'I’ll check and post an update by two.'],
  [60,a,'Thanks. I’ll send the follow-up once I see your update.']
 ]
 return {rows,action,topic,issue}
}
export function liveAnswer(event,seconds,question){
 const {issue,topic,rows}=scriptFor(event)
 const recent=rows.filter(([at])=>at<=seconds).at(-1)
 if(/ask|say|clarify|question|suggest/i.test(question))return seconds>=47?'“Where will you post the update, and who needs to see it?”':'“Who can confirm '+issue+', and by what time?”'
 if(/action|follow.up|next|owner|decid/i.test(question))return seconds>=47?'Check for the update by 2 PM, then share the follow-up.':seconds>=5?'Confirm '+issue+' before making a commitment. Ask for an owner and a deadline.':'The group is still framing the decision. No action has been assigned.'
 if(/last|repeat|said/i.test(question))return '“'+recent[2]+'”'
 return seconds<5?'The group is discussing '+topic+'.':seconds<47?'The group is discussing '+topic+'. The open question is '+issue+'.':'The group agreed to confirm '+issue+' by 2 PM before sharing an update.'
}
export function finishMeeting(s,device,now){
 const call=s.call
 if(!call||call.device!==device)return false
 const {id,event}=call
 const seconds=elapsed(call,now)
 const {action}=scriptFor(event)
 s.recaps[id]={event,summary:liveAnswer(event,seconds,'Catch me up'),device,seconds,action}
 s.lastMeeting=id
 if(!s.suggestions.some(t=>t.meeting===id)&&!s.tasks.some(t=>t.meeting===id)){
  s.suggestions.unshift({id:'recap-'+id,meeting:id,account:event.account,title:action,detail:'From '+event.title})
 }
 s.call=null
 return true
}
