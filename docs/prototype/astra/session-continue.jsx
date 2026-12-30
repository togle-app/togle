import React from 'react'
import {useDesk,ToolMark,Btn} from './ui'
import {agentPane} from './model.js'
import {fullPath} from './projects.js'
import {resumeOffer,reopenRecipient} from './session-recovery.js'

export function SavedSession({x,onRead}){
 const {s,device}=useDesk()
 const offer=resumeOffer(s,device,x)
 const pane=agentPane(x)
 const profile=s.profiles.find(p=>p.id===pane?.profile&&p.host===x.host)
 if(!offer)return null
 const recovered=!!x.recovery
 const title=offer.problem?'Session stopped':recovered?'Conversation found':offer.count===1?'1 message waiting':offer.count?offer.count+' messages waiting':'Ready to continue'
 return <section className="first-turn" aria-label={'Saved session '+x.title}>
  <ToolMark name={x.tool} s={32}/>
  <strong>{title}</strong>
  <p>{offer.problem||(recovered?'Continue opens the original '+x.tool+' conversation without sending the task again.':
    x.tool+' hadn’t saved a conversation before the update. Continue opens this session with the same profile and folder.')}</p>
  <small>{x.tool}{profile?.label?' · '+profile.label:''} · {fullPath(x.host,x.project)}</small>
  {s.drafts[[device,x.id,pane.id].join(':')]?.trim()&&<small>Your draft is saved.</small>}
  <div className="saved-actions">
   <ContinueSession x={x}/>
   {recovered&&<Btn kind={offer.source?'text':'soft'} onClick={onRead}>Read the conversation</Btn>}
  </div>
 </section>
}

export function ContinueSession({x,onOpen,short=false,className=''}){
 const {s,device,change,notify}=useDesk()
 const offer=resumeOffer(s,device,x)
 if(!offer?.source)return null
 function start(){
  if(!change(d=>reopenRecipient(d,device,x.id,offer.source))){
   notify('The saved session changed. Check it again.')
   return
  }
  onOpen?.()
 }
 const name='Continue '+x.title
 return <button type="button" className={'continue-saved '+className} onClick={start}
  aria-label={short?name:undefined} title={name+' · '+(offer.first?'Start '+x.tool+' here':'Reopen the original conversation')+(offer.count?' · '+offer.count+' waiting':'')}>
  {short?'Continue':'Continue session'}
 </button>
}
