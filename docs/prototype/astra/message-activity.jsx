import React,{useState} from 'react'
import {I,ToolMark,useDesk} from './ui'
import {accounts} from './model.js'
import {ContinueSession} from './session-continue'
import {recordTalk,answerUnconfirmed,interruptMessages,channelMode,sampleAgentCheck,canMessage,continueMessages,copyMessage,deliverNow,deliveryText,reloadTalk,resolveMessage,sessionMessages,stopMessage,waitReason,previewEditor,reconcileMail} from './terminal-talk.js'
import {sessionById,sessionVisible} from './session-state.js'
import {assignmentMode,workLabel} from './delegation.js'

const waitLabel={closed:'Waiting for session',busy:'Finishing a turn',paused:'Paused after Stop',draft:'Your draft goes first',editor:'Waiting for a clear prompt',notified:'Waiting for confirmation',unread:'Waiting for next check',offline:'Waiting for connection',cancelling:'Cancel requested',confirming:'Checking delivery'}

// Only show a personal delivery control when the person has something
// outstanding. A normal CLI turn never becomes an agent conversation.
export function MessageActivity({x,editing}) {
 const {s,v}=useDesk()
 const [which,show]=useState(()=>v.openMail===x.id?'peers':'')
 const receipts=sessionMessages(s,x)
 const peers=receipts.filter(m=>!m.user)
 const personal=receipts.filter(m=>m.user)
 return <>{peers.length>0&&<Channel {...{x,editing,show,which}} rows={peers}/>}
  {(which==='user'||personal.some(m=>m.state!=='done'))&&<Channel {...{x,editing,show,which}} rows={personal} own/>}
 </>
}

function Channel({x,editing,rows,which,show,own=false}){
 const {s,device,change,go,trial}=useDesk()
 const [repeat,confirm]=useState(null)
 const key=own?'user':'peers'
 const open=which===key
 const expand=on=>{show(on?key:'');confirm(null)}
 const title=own?'Your messages':'Agent messages'
 const recovery=!own&&s.deliveryExample==='recovery'&&device==='desk'&&x.id==='store'
 const wait=rows.filter(m=>['queued','offline'].includes(m.state))
 const withdrawn=rows.some(m=>m.state==='withdrawn'&&!m.recovered)
 const interrupted=withdrawn||rows.some(m=>m.state==='check'||m.state==='held')
 const running=rows.find(m=>m.state==='running')
 const local=!own&&wait.some(m=>m.to===x.id&&m.state==='queued')
 const held=!own&&!x.closed&&s.talkHold?.[x.id]
 const agentPreview=trial&&device==='desk'&&['pull','paused','idle','providers'].includes(s.deliveryExample)
 const pull=local&&channelMode(x)==='pull'&&!running&&!held&&!x.closed&&!wait.some(m=>m.to===x.id&&m.offer)
 const weekend=!own&&trial&&s.deliveryExample==='pickup'&&x.id==='store'&&rows.find(m=>m.id==='weekend-layout')
 const draft=local&&!pull&&!x.closed&&!running&&wait.some(m=>m.to===x.id&&!m.keepDraft)&&(editing||s.draftHolds?.includes(x.id))
 const first=new Map()
 for(const row of wait)if(!first.has(row.to))first.set(row.to,row)
 const blocked=!own&&wait.map(m=>waitReason(s,m)).find(r=>['editor','closed','paused'].includes(r))
 const repair=local&&!held&&!draft&&trial&&s.deliveryExample==='stalled'&&device==='desk'&&x.checkEditor
 const savedCount=wait.filter(m=>m.to===x.id).length
 const hint=withdrawn&&!running&&!wait.length?'Not delivered':interrupted?'Check delivery':held?'Paused after Stop'+(savedCount?' · '+savedCount+' waiting':''):draft?(editing?'Your draft goes first':device==='desk'?'Waiting for your phone draft':'Waiting for your desktop draft'):
  blocked?waitLabel[blocked]:
  running?(!own&&running.to===x.id?'Working for '+running.sender:'Working'):wait.length?wait.length+' waiting':rows.length
 return <div className="delivery" onClick={e=>e.stopPropagation()} onKeyDown={e=>{if(e.key==='Escape'&&open){e.stopPropagation();expand(false)}}}>
  <button className={'peer-summary'+(interrupted||blocked?' attention':'')} aria-label={title}
   aria-expanded={open} onClick={()=>expand(!open)}>
   <I n={interrupted?'info':wait.length||running?'clock':'message'} s={13}/>
   <span role="status">{title} · {hint}</span><I n={open?'up':'chevron'} s={12}/>
  </button>
  {open&&<section className="peer-list delivery-list scroller" aria-label={own?'Your delivery history':'Saved agent messages'}>
   <div className="row channel-top"><b className="grow">{title}</b>
    <button aria-label={'Close '+title.toLowerCase()} onClick={()=>expand(false)}><I n="smallX" s={15}/></button>
   </div>
   {!own&&Array.from(first.values()).map(m=>{
    const target=sessionById(s,m.to),reason=waitReason(s,m)
    if(!target||!reason||reason==='offline'||target===x&&reason!=='editor')return null
    const open=target!==x&&sessionVisible(s,device,target)
    return <div className="delivery-example" key={target.id}>
     <small>{reason==='editor'?'Saved for '+target.title+'. Togle can’t verify an empty prompt. Delivery resumes when it’s safe.':
      reason==='draft'?'A draft in '+target.title+' goes first.':reason==='busy'?target.title+' is finishing a turn.':
      reason==='closed'?'Saved for '+target.title+'. Continue the original session to deliver this message.':
      reason==='paused'?'Work in '+target.title+' was stopped. Your message is saved.':
      reason==='unread'?target.title+' can check messages during its next turn.':
      reason==='cancelling'?'Waiting for '+target.title+' to confirm cancellation.':
      target.title+' hasn’t confirmed receipt yet.'}</small>
     {open&&<div className={reason==='closed'?'delivery-resume':'row'}>
      {reason==='closed'&&device==='desk'&&<ContinueSession x={target}/>}
      <button onClick={()=>go('agents',target.id,{terminalOnly:true,host:'all'})}>Open receiving session</button>
     </div>}
    </div>
   })}
   {repair&&<div className="delivery-example">
    {x.promptState==='empty'?<><small>Checking the prompt. The example agent will read the saved messages.</small>
     <button onClick={()=>change(d=>previewEditor(d,x.id,'approval'))}>Simulate a pending decision</button></>:
     <button onClick={()=>change(d=>previewEditor(d,x.id,'empty'))}>Simulate a clear prompt</button>}
   </div>}
   {pull&&<div className="delivery-example">
    <small>{wait.some(m=>m.to===x.id&&m.notified)?
     'Waiting for '+x.title+' to check its messages.':
     'Saved for '+x.title+'. This session can check for messages when it’s active again.'}</small>
    {agentPreview&&<button onClick={()=>change(d=>sampleAgentCheck(d,x.id))}>Simulate agent check</button>}
   </div>}
   {local&&x.closed&&<div className="delivery-example">
    <small>This session is closed. The request is saved. The earlier stopped turn will stay stopped.</small>
    {device!=='desk'&&<small>Continue it on {s.devices[x.host].name}.</small>}
   </div>}
   {held&&<div className="delivery-example">
    <small>You stopped a turn. Send a new prompt or choose Continue messages. The stopped work won’t restart.</small>
    <div className="delivery-resume">
     <button onClick={()=>change(d=>continueMessages(d,device,x.id))}>Continue messages</button>
    </div>
   </div>}
   {!held&&draft&&!pull&&<div className="delivery-example">
    <small>Keep your draft and let the waiting agents take their turns.</small>
    <button onClick={()=>change(d=>deliverNow(d,device,x.id))}>Deliver now</button>
   </div>}
   {recovery&&!s.live.vps&&<div className="delivery-example">
    <small>{s.reloaded?'Sample host restarted. Both messages are saved.':'Remote PC is offline. One receipt needs checking.'}</small>
    <div className="row wrap">
     <button disabled={s.reloaded} onClick={()=>change(d=>{reloadTalk(d);d.reloaded=true})}>Restart sample host</button>
     <button onClick={()=>change(d=>{d.live.vps=true})}>Reconnect Remote PC</button>
    </div>
   </div>}
   {weekend&&!s.live.vps&&<div className="delivery-example">
    <small>{s.reloaded?'Request restored. ':''}Remote PC is not connected. Saved 3 days ago.</small>
    <small>{weekend.cancelAsked?'Reviewer may already have started. We’ll check before closing this request.':'Togle will check the original request when Remote PC reconnects.'}</small>
    {device==='desk'&&<div className="row wrap">
     <button disabled={s.reloaded} onClick={()=>change(d=>{reloadTalk(d);d.reloaded=true})}>Restart sample host</button>
     <button onClick={()=>change(d=>{
      d.live.vps=true
      // Simulated authoritative answer from the original host. An ordinary
      // network reconnect alone cannot establish that an attempt was unused.
      const proof={id:weekend.id,to:weekend.to,offer:weekend.offer}
      if(!reconcileMail(d,proof,'never-started'))return false
      const y=sessionById(d,proof.to)
      Object.assign(y,{quietBridge:true,channelMode:'checking',promptState:'empty',checkEditor:true})
     })}>Reconnect Remote PC</button>
    </div>}
   </div>}
   {rows.map((m,index)=>{
    const target=sessionById(s,m.to),sender=sessionById(s,m.from)
    const connected=target&&sender&&s.live[target.host]&&s.live[sender.host]
    const again=m.user||canMessage(s,device,sender,target)
    const reason=waitReason(s,m)
    const prev=rows[index-1]
    const grouped=reason&&prev?.to===m.to&&prev.from===m.from&&waitReason(s,prev)===reason
    const peer=m.to===x.id?sender:target
    const decide=action=>{
     if(!change(d=>resolveMessage(d,device,m.id,action)))return confirm('blocked')
     confirm(null)
    }
    return <article key={m.id} aria-label={m.sender+' → '+m.target}>
     <div className="row wrap channel-author" hidden={!!grouped}>
      {peer&&<ToolMark name={peer.tool} s={15}/>}
      {!own&&peer&&!peer.archived&&sessionVisible(s,device,peer)?
       <button className="grow channel-link" aria-label={'Open session '+peer.title} onClick={()=>go('agents',peer.id,{terminalOnly:true,host:'all'})}>
        <b>{m.sender} → {m.target} <I n="arrowNE" s={12}/></b>
        <small>{s.devices[peer.host].name} · {accounts[peer.account]?.name} · {peer.project}{!s.live[peer.host]?' · Offline':''}</small>
       </button>:<b className="grow">{m.sender} → {m.target}</b>}
      <small className={m.state}>{waitLabel[reason]||deliveryText(m)}</small>
     </div>
     {m.earlier?<small>{m.state==='done'?'Reply to an earlier request':'Earlier request · Text no longer in recent history'}</small>:<p>{m.request}</p>}
     {m.assignment&&!m.earlier&&<small className="work-origin">{workLabel(m.assignment,
      ['done','stopped'].includes(m.state)&&m.mode||assignmentMode(s,m.assignment))}</small>}
     {m.action==='discuss'&&!m.earlier&&<small className="work-origin">Discussion only</small>}
     {m.holdReason&&<small>{m.holdReason}</small>}
     {m.clarification&&<div className="work-exchange">
      <p><b>{m.target}</b> {m.clarification.question}</p>
      <p><b>{m.sender}</b> {m.clarification.answer}</p>
     </div>}
     {m.state==='done'&&<div className="channel-reply"><b>{m.target}</b>{m.reply}</div>}
     {trial&&m.state==='awaitingReply'&&s.deliveryExample==='late-reply'&&m.to===x.id&&device==='desk'&&
      <button onClick={()=>change(d=>answerUnconfirmed(d,m.id,x.id,'The Tokyo date matches the local CSV on build 3bf18a2.'))}>Simulate late reply</button>}
     {trial&&m.state==='done'&&index===0&&!own&&device==='desk'&&!m.duplicate&&!m.earlier&&<details className="rmp-info"><summary>Preview a duplicate</summary>
      <button onClick={()=>change(d=>!!recordTalk(d,m))}>Receive the same message again</button></details>}
     {m.state==='running'&&!own&&m.to===x.id&&<button onClick={()=>change(d=>interruptMessages(d,device,x.id))}>Stop turn</button>}
     {m.state==='check'&&!own&&trial&&device==='desk'&&m.to===x.id&&<button onClick={()=>change(d=>answerUnconfirmed(d,m.id,x.id,m.reply))}>Simulate reply from {x.title}</button>}
     {m.state==='check'&&<small>Waiting for proof from the original session. No automatic resend.</small>}
     {m.state==='check'&&sessionVisible(s,device,target)&&s.live[target.host]&&target.id!==x.id&&
      <button onClick={()=>go('agents',target.id,{terminalOnly:true,host:'all'})}>Open original session</button>}
     {m.state==='check'&&connected&&<div className="delivery-example">
      <small>Check the original session first. Confirming sends nothing. The next turn waits until the terminal is ready.</small>
      {repeat===m.id?<><small>Sending again could repeat work that already happened.</small><div className="row wrap">
       <button onClick={()=>decide('again')}>Send again anyway</button><button onClick={()=>confirm(null)}>Back</button>
      </div></>:<div className="row wrap"><button onClick={()=>decide('arrived')}>It arrived</button>
       {again&&<button onClick={()=>confirm(m.id)}>Send again…</button>}</div>}
      {repeat==='blocked'&&<small>Check the original session and finish the current turn first. Your message is saved.</small>}
     </div>}
     {m.state==='withdrawn'&&<small>{m.target} became unavailable before reading this. It won’t be sent again. You can copy the text and choose a recipient.</small>}
     {!m.earlier&&['cancelled','held','stopped','withdrawn'].includes(m.state)&&<button onClick={()=>{if(change(d=>copyMessage(d,device,m.id,x.id)))expand(false)}}>Copy to draft</button>}
     {!m.checked&&!m.cancelAsked&&['queued','offline'].includes(m.state)&&<button onClick={()=>change(d=>stopMessage(d,device,m.id))}>Cancel delivery</button>}
    </article>
   })}
   <small>{own?'Only your own messages appear here.':'Assignments follow the original task’s settings. Personal work stays separate.'}</small>
  </section>}
 </div>
}
