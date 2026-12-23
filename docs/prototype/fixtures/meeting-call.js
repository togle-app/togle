// Desktop-only adapters. The real renderer runs its consent and call lifecycle
// with these inert inputs. No browser media device or native audio service opens.
import { approvedReferences, availableHelper, calendarEvent, eligibleSources, liveAnswer, meetings, preparation, recallMeeting, reviewId, sampleTranscript, stageOf } from './meetings.mjs'
import { meetingPrompt } from './geni'

let capture
export class CallCapture {
  state={me:{state:'on'},them:{state:'on'}}
  levels={}
  speaking=false
  async start(_push,paused) {
    capture=this
    for(const speaker of paused) this.state[speaker]={state:'paused'}
    this.onState(this.state)
  }
  async setPaused(speaker,paused) {
    this.state={...this.state,[speaker]:{state:paused?'paused':'on'}}
    this.onState(this.state)
    if (speaker==='them') this.play()
  }
  // Give the last question the same partial and final events as a live caption.
  // A paused or stopped call cannot deliver it into the next meeting.
  play(turn=this.turn) {
    clearTimeout(this.timer)
    this.turn=turn
    if (!turn || this.state.them.state==='paused') return
    this.timer=setTimeout(()=>{
      const at=Date.now()
      const entry={...turn.line,segmentId:turn.line.id,at}
      turn.emit('onPartialTranscript',{...entry,text:entry.text.split(' ').slice(0,6).join(' ')+'…'})
      this.timer=setTimeout(()=>{
        this.turn=null
        turn.emit('onTranscript',{...entry,end:Date.now()})
      },1000)
    },900)
  }
  stop() {
    clearTimeout(this.timer)
    this.turn=null
    capture=null
  }
  takeNoiseReport() { return null }
}
export const warmUpAudio=async()=>{}
export const recordClip=()=>{throw Error('Recording is unavailable in the preview.')}

const preview=window.parent.preview
const listeners=new Set()
const records=new Map()
let current
let approved
export function approveLive(connection,event,keys) { approved={connection,event,keys} }
export function liveSnapshot() { return current }
export function subscribeLive(fn) { listeners.add(fn);return ()=>listeners.delete(fn) }
export function updateLive(patch) {
  current=patch && {...current,...patch}
  for(const fn of listeners) fn()
}
export function disableLive() {
  if (!current?.connection) return
  // Hiding live help ends access. The existing private thread stays on this desktop.
  updateLive({connection:null,references:[],questions:current.questions.map(q=>q.waiting?
    {...q,waiting:false,failed:true,answer:'Geni live was turned off before the check finished.'}:{...q,used:false})})
}
export function meetingForCall(callId) { return records.get(callId)?.event }
export function savedTranscript(id) {
  return [...records.values()].find(row=>row.event===id)
}
export function followUp(id,question) {
  if (stageOf(id,preview.get().work)!=='ended') return false
  const {start,call}=calendarEvent(id,preview.get().work)
  const record=savedTranscript(id) || {id:call,event:id,startedAt:start,transcript:sampleTranscript(id,start),marks:[]}
  meetingPrompt(id,question,{after:record.id})
  const details=meetings[id]
  const prior=recallMeeting(question,preparation(id,preview.get().work).log,record.questions)
  const answer=prior ?? (/\b(send|post|forward)\b/i.test(question)?'Your notes are private. Nothing was sent.':
    /\b(did .+ ask|last question|repeat)\b/i.test(question)?liveAnswer(question,record.transcript):
    details?[details.decision,details.owner,details.followUp && 'Your next step is to '+details.followUp[0].toLowerCase()+details.followUp.slice(1)+'.'].filter(Boolean).join(' '):
      'No owner was assigned. Confirm the next step and its due date.')
  records.set(record.id,{...record,after:[...record.after || [],{question,answer}]})
  for(const fn of listeners) fn()
  return true
}

export function installCalls(api,fixture) {
  preview.subscribe(()=>{
    if (!current?.connection) return
    const state=preview.get()
    if (current.connection!==state.connection) return disableLive()
    // A session that stops being shared loses access immediately. Showing
    // the session again does not silently restore its previous approval.
    const choices=eligibleSources(current.event,state.work)
    const references=current.references.filter(ref=>choices.includes(ref.key) && availableHelper(ref.key,state))
    if (references.length!==current.references.length) updateLive({references,
      questions:current.questions.map(q=>q.used && !references.some(ref=>ref.key===q.key)?{...q,used:false}:q)})
  })
  const listen=api.setListening
  const list=api.callSessions
  const search=api.searchCalls
  // Calendar meetings appear once in the calendar list. Leave the native
  // history and search actions available for ad hoc calls.
  api.callSessions=async()=> (await list()).filter(row=>!meetingForCall(row.id))
  api.searchCalls=async query=>(await search(query)).filter(row=>!meetingForCall(row.id))
  api.setListening=async (active,id)=>{
    const info=calendarEvent(id,preview.get().work)
    const event=active?info?.id:current?.event
    if (active && id && (!event || stageOf(id,preview.get().work)!=='upcoming')) throw Error('The meeting changed. Please reopen it.')
    const call=await listen(active,id)
    if (!call) return call
    if (active) {
      const since=Date.now()-(event===reviewId?44000:52000)
      const transcript=sampleTranscript(event,since)
      const next=event===reviewId?transcript.pop():null
      const connection=approved?.event===event?approved?.connection:null
      const references=connection?approvedReferences(event,preview.get(),approved.keys):[]
      approved=undefined
      updateLive({event,callId:call.id,connection,references,questions:[],since})
      if (event) {
        records.set(call.id,{id:call.id,event,startedAt:since,transcript,marks:[]})
        preview.callPhase(event,call.id,'start')
      }
      for (const entry of transcript) fixture.emit('onTranscript',entry)
      if (next) capture.play({line:next,emit:fixture.emit})
      return {...call,startedAt:since,meeting:{title:info?.title || 'Quick meeting'}}
    }
    if (event) {
      const saved=records.get(call.id)
      const final=await api.currentCall()
      const questions=current.questions.map(item=>item.waiting?{...item,waiting:false,answer:'The call ended before the check finished.'}:item)
      records.set(call.id,{...saved,questions,marks:final.marks,transcript:final.transcript})
      preview.callPhase(event,call.id,'end')
    }
    updateLive(null)
    return call
  }
}
