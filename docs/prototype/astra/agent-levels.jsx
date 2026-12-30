import {ModelLine,ModelFields} from './team-models.jsx'
import React,{useState} from 'react'
import {agentPane,accounts} from './model.js'
import {selectedTeam,setTeam} from './delegation.js'
import {rolePrompt,readLevel} from './team-policy.js'
import {channelMode} from './terminal-talk.js'
import {Btn,Modal,ToolMark,useDesk,I} from './ui'

// Same agent, independent memberships. Selecting a context only affects
// new goals. It cannot redirect replies from a running task.
export function AgentLevels({id}){
 const {s,device,change,close,show,go}=useDesk()
 const x=s.sessions.find(t=>t.id===id)
 const active=x&&selectedTeam(s,x)
 const choose=t=>{if(change(d=>setTeam(d,device,id,t)))close()}
 return <Modal title={x?.title+' · Teams'} close={close} className="team-picker" footer={<>
  <Btn icon="plus" kind="soft" onClick={()=>show('roomSetup',{lead:id})}>New team</Btn>
  {s.rooms.some(r=>!r.members.includes(id))&&<Btn kind="text" onClick={()=>show('roomSetup',{invite:id})}>Add to team</Btn>}
  <span className="grow"/><Btn onClick={close}>Done</Btn></>}>
  <p>Choose who your next request is for. Opening a team leaves this session unchanged.</p>
  <div className="team-contexts">
   <button aria-pressed={!active} onClick={()=>choose('')}>Personal session<small>Discuss with agents outside a team</small></button>
   {s.rooms.filter(t=>t.members.includes(id)).map(t=><div className="row" key={t.id}>
    <button className="grow" aria-pressed={t===active} onClick={()=>choose(t.id)}>
     <b>#{t.name}</b><small>{t.roles[id]} · Level {t.levels[id]}</small>
    </button>
    <div className="row team-links">
     <Btn kind="text" label={'Edit '+t.name+' team'} onClick={()=>show('roomSetup',{id:t.id,inspect:id})}>Edit role</Btn>
     <Btn kind="outline" label={'Open team '+t.name} onClick={()=>go('rooms',t.id)}>Open<I n="arrowRight" s={13}/></Btn>
    </div>
   </div>)}
  </div>
 </Modal>
}

export function TeamRoster({spec,find,remove,update,inspect,fixed,locked}){
 const {s}=useDesk()
 const [expanded,expand]=useState(inspect||'')
 const [backup,keep]=useState({})
 function restore(k){
  if(prompts[k]!==undefined){keep({...backup,[k]:prompts[k]});update('prompts',k,undefined)}
  else if(backup[k]!==undefined){update('prompts',k,backup[k]);keep({...backup,[k]:undefined})}
 }
 const {levels,prompts,roles,members,names}=spec
 const present=members.find(k=>k===expanded)
 return <div className="team-roster">
  <div className="roster-labels"><span>Agent</span><span>Role</span><span>Level</span></div>
  {members.map(k=>{
   const x=find(k),who=names[k],open=k===present
   const prompt=prompts[k]??fixed?.suggest(k)??rolePrompt(spec,k)
   const teammates=members.filter(key=>key!==k&&readLevel(levels[k])!==null&&readLevel(levels[key])!==null&&Number(levels[k])<Number(levels[key])).map(key=>names[key])
   const reused=s.rooms.filter(t=>t.id!==spec.id&&t.members.includes(k))
   const detail=!x?'Unavailable':fixed?[accounts[x.account].name,x.hint||x.label||x.id].join(' · '):
    [x.folder?'New session · '+x.tool:agentPane(x)?.type,accounts[x.account].name,s.devices[x.host].name,x.folder||x.project].join(' · ')
   return <section key={k} className={'team-person'+(open?' expanded':'')}>
    <div className="roster-line">
     <button type="button" aria-label={'Role instructions for '+who} title={detail} aria-expanded={open} onClick={()=>expand(open?'':k)}>
      {x&&<ToolMark name={x.tabs?agentPane(x)?.type:x.tool} s={19}/>}
      <span className="grow"><b className="ellipsis">{fixed?x?.tool||'Select a profile':who}</b><small className="ellipsis">{detail}</small><ModelLine spec={spec} id={k} x={x}/>
       {!fixed&&x?.tabs&&channelMode(x)==='pull'&&<small>Needs a turn to read messages</small>}</span>
      <I n={open?'up':'chevron'} s={14}/>
     </button>
     {fixed?<b className="verified-role">{roles[k]}</b>:<label><span>Role</span><input aria-label={'Role for '+who} placeholder="Member" maxLength={40} value={roles[k]||''} onChange={e=>update('roles',k,e.target.value)}/></label>}
     {fixed?<b className="verified-level">0</b>:<label><span>Level</span><input aria-label={'Level for '+who} type="text" inputMode="numeric" value={levels[k]??''} aria-invalid={readLevel(levels[k])===null} onChange={e=>update('levels',k,e.target.value)}/></label>}
     {!fixed&&<Btn disabled={locked} label={'Remove '+who} icon="smallX" onClick={()=>remove(k)}/>}
    </div>
    {open&&<div className="role-detail">
     {fixed&&fixed.choose(k)}
     <ModelFields spec={spec} id={k} x={x} update={v=>update('models',k,v)}/>
     <div className="row"><strong className="grow">Role instructions</strong>
      {prompts[k]!==undefined||backup[k]!==undefined?<Btn kind="text" onClick={()=>restore(k)}>{prompts[k]!==undefined?'Use suggested prompt':'Undo reset'}</Btn>:<small>Suggested</small>}</div>
     {prompts[k]!==undefined&&<small>Edited by you. Check these instructions if the team changes.</small>}
     <textarea rows={6} aria-label={fixed?(k==='implement'?'Implementation':'Review')+' instructions':'Prompt for '+who} maxLength={fixed?800:8000} value={prompt} onChange={e=>update('prompts',k,e.target.value)}/>
     <small>{teammates.length?'Can assign work to '+teammates.join(', ')+'.':'Discussion only with these teammates.'} The prompt applies only to this team.</small>
     {reused.length>0&&<small>{who} also works in {reused.map(t=>'#'+t.name).join(', ')}. This session may remember its other work.</small>}
    </div>}
   </section>
  })}
 </div>
}
