import {calendarVersion,readFeed} from './mcp.js'
import {hasPro,serviceReady} from './plans.js'
import {releaseState} from './attention.js'
import {agentPane} from './model.js'

// Desktop owns the sample call. Only the recap and suggested follow-up are shared.
export const sampleMeetingAI=()=>({id:'sample-openai',name:'OpenAI',label:'Work'})
// A live call pins its reviewed input. Changing the default device during
// a connection failure cannot silently substitute a physical microphone.
export const meetingInput=s=>s.prefs.desk?.studioMeetings?'Togle Microphone':s.prefs.desk?.microphone
export const studioUnavailable=(s,input)=>input==='Togle Microphone'&&(!hasPro(s)||!s.studioReady||!s.prefs.shared.studio)
export function setMeetingAI(s,device,connect){
 if(device!=='desk'||s.viewer==='phone'||s.call||typeof connect!=='boolean')return false
 s.liveAI=connect?sampleMeetingAI():null
 return true
}
// The person starting a call chooses whether to share a single release result.
// A new turn rechecks its source. Neither the transcript nor the shared recap
// incorporates the answer or the project evidence.
export function meetingRelease(s,event){
 if(s.viewer==='phone'||!serviceReady(s)||event?.account!=='work'||!(event.source==='launch'||['standup','design'].includes(event.id)))return null
 const check=releaseState(s,'desk')
 if(!check?.available)return null
 const {id,host,project}=check.session
 const route=s.bindings.work.mail
 const key=JSON.stringify([id,host,project,check.task.id,agentPane(check.session)?.profile,route.source,route.version,check.revision])
 const status=check.deployment?'Agent report · '+check.deployment.title:
   check.online?'Staging · '+check.summary+'. Production deployment is unconfirmed.':'The checks are offline. Production deployment is unconfirmed.'
 return {key,text:'Friday release · '+check.revision+' · '+status}
}
export function meetingStartProblem(s,event,device,mode='live',release=''){
 if(device!=='desk'||s.viewer==='phone')return 'Start the meeting on your desktop.'
 if(mode!=='notes'&&mode!=='live')return 'Choose how to start the meeting.'
 if(!s.live.pc)return 'Reconnect your computer to continue.'
 if(mode==='live'){
  if(!serviceReady(s))return 'Live answers are unavailable. You can still start notes.'
  if(!s.assistants.pc.enabled)return 'Enable Geni to continue.'
  if(!s.liveAI?.id)return 'Connect a live AI account to continue.'
 }
 if(release&&(mode!=='live'||meetingRelease(s,event)?.key!==release))return 'Release access changed. Review the sources again.'
 if(s.call)return 'Finish the current meeting before starting another.'
 if(studioUnavailable(s,meetingInput(s)))return 'Togle Microphone is unavailable. Reconnect Studio or review the input in Voice & meetings before starting.'
 if(!event?.id||!event.title?.trim()||!Array.isArray(event.guests))return 'Choose a meeting to continue.'
 if(s.recaps[event.id])return 'This meeting already has a recap.'
 const current=readFeed(s,'cal').find(e=>e.id===event.id)
 if(event.adhoc&&!current)return ''
 if(!current||current.routeVersion!==event.routeVersion||calendarVersion(current)!==calendarVersion(event))
  return 'The invitation or calendar connection changed. Reopen the meeting to review it.'
 return ''
}
export function startMeeting(s,event,device,now,mode='live',release=''){
 if(!Number.isFinite(now)||meetingStartProblem(s,event,device,mode,release))return false
 const input=meetingInput(s)
 const provider=mode==='notes'?{id:'local',name:'Local notes'}:{...s.liveAI}
 s.call={id:event.id,device,mode,release,event:structuredClone(event),provider,input,studioAttached:input==='Togle Microphone',started:now,paused:null,offset:0,questions:[],draft:'',view:'transcript'}
 return true
}
export function elapsed(call,now){
 return Math.max(0,Math.floor(((call.paused??now)-call.started-call.offset)/1000))
}
// Keep the call moving if the wall clock is set back. A later tick advances
// from the last displayed point, including while the support panel is paused.
export function meetingClock(call,wall,previous){
 const floor=call.paused??call.started+call.offset
 if(!Number.isFinite(wall))return previous||{wall:floor,at:floor}
 const advanced=previous?previous.at+Math.max(0,wall-previous.wall):wall
 return {wall,at:Math.max(floor,advanced)}
}
export function pauseMeeting(s,device,now){
 const c=s.call
 if(!c||device!=='desk'||s.viewer==='phone'||c.device!==device||!Number.isFinite(now)||now<(c.paused??c.started+c.offset))return false
 if(c.paused==null){c.paused=now;c.studioAttached=false}
 else {
  if(!canSupportMeeting(s))return false
  c.offset+=now-c.paused;c.paused=null;c.studioAttached=c.input==='Togle Microphone'
 }
 return true
}
export function canSupportMeeting(s){
 if(!s.call||!s.live.pc||studioUnavailable(s,s.call.input))return false
 return s.call.mode==='notes'||!!(serviceReady(s)&&s.assistants.pc.enabled&&s.liveAI?.id&&s.liveAI.id===s.call.provider?.id)
}
export function continueWithNotes(s,device,now){
 const c=s.call
 if(!c||c.mode!=='live'||c.paused==null||!s.live.pc||device!=='desk'||s.viewer==='phone'||c.device!==device||
    !Number.isFinite(now)||now<c.paused||studioUnavailable(s,c.input))return false
 c.mode='notes'
 c.release=''
 c.view='transcript'
 return pauseMeeting(s,device,now)
}
export function settleMeeting(s,now=Date.now()){
 if(!s.call||s.call.paused!=null||canSupportMeeting(s)||!Number.isFinite(now))return false
 return pauseMeeting(s,'desk',meetingClock(s.call,now).at)
}
export function scriptFor(e){
 const [a='maya',b='alex']=e.guests
 const release=e.source==='launch'||['standup','design'].includes(e.id)
 const personal=e.account==='personal'
 const topic=release?'the Storefront release':personal?'our plans for the week':e.title
 const issue=release?'the last export check':personal?'the timing':'the timeline'
 const action=release?'Confirm the final CSV export with Leo · New York on staging':personal?'Confirm the time with '+(e.guests.length?'the group':'the organizer'):'Send a follow-up for '+e.title
 const rows=[
  [0,a,'Can we start with '+topic+'? We need a decision today.'],
  [5,b,release?'The dates look right in Tokyo and Berlin. New York still needs a final check on staging.':'The plan looks good. We still need to confirm '+issue+'.'],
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
export function askMeeting(s,device,seconds,question){
 const c=s.call
 if(device!=='desk'||s.viewer==='phone'||c?.device!==device||c.mode!=='live'||!canSupportMeeting(s)||typeof question!=='string'||!question.trim())return false
 const text=question.trim()
 let reply
 if(/\b(release|ship|shipped|deploy(?:ed|ment)?|production|staging|revision|commit|friday)\b/i.test(text)){
  const result=c.release&&meetingRelease(s,c.event)
  reply=!c.release?'Only the transcript is in scope. No project checks were shared for this meeting.':
   result?.key===c.release?result.text:'Release access changed. I can’t verify the deployment.'
 }else reply=liveAnswer(c.event,seconds,text)
 c.questions.push({text,reply})
 if(question===c.draft)c.draft=''
 c.view='ask'
 return true
}
export function finishMeeting(s,device,now){
 const call=s.call
 if(!call||device!=='desk'||s.viewer==='phone'||!call.provider||call.device!==device||!Number.isFinite(now)||now<(call.paused??call.started+call.offset))return false
 const {id,event}=call
 const seconds=elapsed(call,now)
 const {action}=scriptFor(event)
 s.recaps[id]={event,summary:liveAnswer(event,seconds,'Catch me up'),device,seconds,action}
 s.meetingHistory.unshift({id,device,seconds,provider:call.provider,questions:call.questions})
 s.lastMeeting=id
 // A meeting recap replaces a pending preparation idea for that event.
 s.suggestions=s.suggestions.filter(t=>!t.prep||t.meeting!==id)
 if(!s.suggestions.some(t=>t.meeting===id)&&!s.tasks.some(t=>t.meeting===id)){
  s.suggestions.unshift({id:'recap-'+id,meeting:id,account:event.account,title:action,detail:'From '+event.title})
 }
 s.call=null
 return true
}
