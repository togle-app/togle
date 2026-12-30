import React,{useEffect,useRef,useState} from 'react'
import {computers,accounts,agentPane,states,visible,canWrite} from './model'
import {projectKey,fullPath,labelOf,projectTree} from './projects'
import {useDesk,Btn,I,Status,Dot,ToolMark,Modal} from './ui'
import {forkTitle,forkTerminal,sessionEntries,sessionStatus,archivedOn} from './session-state.js'
import {ContinueSession} from './session-continue'
import {resumeOffer,restoreOffer,restoreSavedSession} from './session-recovery.js'

function keys(e){
 const node=e.target.closest('[data-node]')
 if(!node||!e.target.matches('button[data-main]'))return
 const items=[...e.currentTarget.querySelectorAll('button[data-main]')]
 const main=n=>n?.querySelector('button[data-main]')
 const caret=node.querySelector('button[aria-expanded]')
 const index=items.indexOf(e.target)
 switch(e.key){
  case 'ArrowDown':items[index+1]?.focus();break
  case 'ArrowUp':items[index-1]?.focus();break
  case 'Home':items[0]?.focus();break
  case 'End':items.at(-1)?.focus();break
  case 'ArrowRight':
   if(caret?.getAttribute('aria-expanded')==='false')caret.click()
   else main(node.querySelector('[data-node]'))?.focus()
   break
  case 'ArrowLeft':
   if(caret?.getAttribute('aria-expanded')==='true')caret.click()
   else main(node.parentElement.closest('[data-node]'))?.focus()
   break
  default:return
 }
 e.preventDefault()
}
export function Explorer({compact=false,rows}){
 const {s,v,show,go,navigate,device,narrow,panel,small}=useDesk()
 const root=useRef(null)
 const [hidden,setHidden]=useState({})
 const entries=sessionEntries(s,device)
 const target=v.page==='agents'&&(!narrow||v.detail)?entries.find(x=>x.id===v.agentId):null
 const current=target?.readOnly?forkTerminal(s,device,target)||target:target
 const filtering=!compact&&(v.agentQuery||v.agentFilter!=='all')
 useEffect(()=>{
  if(!current)return
  const project=projectKey({host:current.host,folder:current.project,account:current.account})
  setHidden(h=>({...h,[current.host]:false,[project]:false}))
 },[current?.id])
 useEffect(()=>{
  if(!current||!root.current?.offsetWidth)return
  const frame=requestAnimationFrame(()=>{
   const active=root.current?.querySelector('.tree-session.selected')
   const scroll=root.current?.closest('.scroller')
   if(!active||!scroll)return
   const bounds=scroll.getBoundingClientRect(),row=active.getBoundingClientRect()
   if(row.bottom>bounds.bottom||row.top<bounds.top)scroll.scrollTop+=row.top-bounds.top-scroll.clientHeight/2
  })
  return ()=>cancelAnimationFrame(frame)
 },[current?.id,panel,small])
 function open(x){
  const args={agentId:x.id,paneId:v.lastPane?.[x.id]||x.tabs[0]?.id,detail:true,focusPrompt:x.readOnly?null:x.id}
  // The project tree spans all computers, even when the full browser was
  // last filtered to a single computer. Honor the row selected in the tree.
  if(compact&&v.host!=='all'&&v.host!==x.host)args.host='all'
  if(compact&&v.page!=='agents')go('agents',x.id,args)
  else navigate(args)
 }
 const expand=key=>!hidden[key]
 const flip=(key,open)=>setHidden(h=>({...h,[key]:open}))
 const arrow=open=><I n={open?'chevron':'right'} s={13}/>
 return <div ref={root} className={'explorer '+(compact?'compact':'roomy')} onKeyDown={keys} aria-label="Session explorer" role="group">
 {computers(s).map(id=>{
  if(!visible(s,device,id)||!compact&&v.host!=='all'&&v.host!==id)return null
  const h=s.devices[id],expanded=expand(id)
  const folders=projectTree((rows||entries).filter(x=>!x.readOnly||!forkTerminal(s,device,x)),id)
  const archive=filtering?[]:archivedOn(s,device,id)
  const archiveKey='archive/'+id,openedArchive=hidden[archiveKey]===false
  if(filtering&&!folders.length)return null
  return <section data-node="" key={id}>
   <div className="row tree-machine"><button data-main="" className="grow" aria-expanded={expanded} onClick={()=>flip(id,expanded)}>{arrow(expanded)}<I n={h.icon} s={15}/>{h.name}<Dot color={s.live[id]?'teal':'grey'}/></button>
   <Btn icon="sliders" label={h.name+' device settings'} size={14} onClick={()=>show('settings',{tab:'devices',host:id})}/></div>
   {expanded&&<div className="branches">{folders.map(p=>{
    const opened=expand(p.key)
    return <div data-node="" key={p.key}>
     <div className="row tree-folder">
      <button data-main="" className="grow" aria-label={p.folder+' on '+h.name} aria-expanded={opened} title={fullPath(id,p.folder)+' · '+accounts[p.account].name} onClick={()=>flip(p.key,opened)}>
       {arrow(opened)}<I n="folder" s={15}/><span className="ellipsis">{labelOf(p.folder)}</span>
      </button>
      {canWrite(s,id,device)&&<Btn className="folder-add" label={'New session in '+p.folder+' on '+h.name} icon="plus" size={15} onClick={()=>show('newSession',{project:p})}/>}
     </div>
     {opened&&<div className="branches">{p.sessions.map(x=>{
      const chosen=x.id===current?.id
      if(x.readOnly)return <div data-node="" key={x.id}>
       <button data-main="" className={'row tree-session'+(chosen?' selected':'')} aria-current={chosen?'page':undefined}
        title={forkTitle(x)+' · '+x.tool+' · Read only'} onClick={()=>open(x)}>
        <ToolMark name={x.tool} s={15}/><span className="ellipsis grow">{forkTitle(x)}</span>{!compact&&<small>Read only</small>}
       </button>
      </div>
      const state=x.closed?'stopped':sessionStatus(s,device,x)
      const agent=agentPane(x)
      const title=!compact&&x.setupLaunch&&x.title===x.tool+' · '+accounts[x.account].name?x.tool:x.title
      const profile=agent&&s.profiles.find(a=>a.id===agent.profile&&a.host===id)
      const type=x.taskId?'Linked task':agent?'Agent':'Terminal'
       const resume=resumeOffer(s,device,x)
       return <div data-node="" key={x.id} className={resume?.source?'tree-recovery':undefined}>
       <button data-main="" className={'row tree-session'+(chosen?' selected':'')} aria-current={chosen?'page':undefined} title={[title,type,agent?.profile||x.tool,accounts[x.account].name,states[state]].join(' · ')} onClick={()=>open(x)}>
        {agent?<ToolMark name={agent.type} s={15}/>:<I n="terminal" s={15}/>}<span className="ellipsis grow">{title}</span>
        {!compact&&!resume?.source&&<small>{profile?.label||accounts[x.account].name}</small>}
        {!resume?.source&&state!=='idle'&&<Status iconOnly value={state}/>}
       </button>
       {resume?.source&&<ContinueSession x={x} short onOpen={()=>open(x)}/>}
      </div>
     })}</div>}
    </div>
   })}</div>}
   {expanded&&!folders.length&&!archive.length&&!filtering&&canWrite(s,id,device)&&<Btn kind="text" icon="plus" label={'New session on '+h.name} onClick={()=>show('newSession',{host:id})}>Start a session</Btn>}
   {expanded&&device==='desk'&&id==='pc'&&!filtering&&!!s.earlier?.length&&
    <button className="row tree-session" onClick={()=>show('recentWork')}><I n="history" s={15}/>Earlier · {s.earlier.length}</button>}
   {expanded&&archive.length>0&&<div className="branches" data-node="">
    <div className="row tree-folder"><button data-main="" className="grow" aria-label={'Archived on '+h.name+' · '+archive.length} aria-expanded={openedArchive} onClick={()=>flip(archiveKey,openedArchive)}>
     {arrow(openedArchive)}<I n="archive" s={15}/>Archived · {archive.length}
    </button></div>
    {openedArchive&&<div className="branches">{archive.map(x=><div key={x.id} data-node="">
     <button data-main="" className="row tree-session" title={[x.title,x.tool,accounts[x.account].name,x.project].join(' · ')} onClick={()=>show('archivedSession',{host:id,id:x.id})}>
      {agentPane(x)?<ToolMark name={x.tool} s={15}/>:<I n="terminal" s={15}/>}<span className="ellipsis grow">{x.title}</span>
      {!compact&&<small>{x.project}</small>}
     </button>
    </div>)}</div>}
   </div>}
  </section>
 })}
 </div>
}

export function ArchivedSession({host,id}){
 const {s,device,change,notify,close}=useDesk()
 // Recheck the identity and sharing on every draw, including reconnects.
 const x=archivedOn(s,device,host).find(row=>row.id===id)
 if(!x)return <Modal title="Session unavailable" close={close}><p>Check the current session list on this computer.</p></Modal>
 const log=x.tabs[0].log
 const offer=restoreOffer(s,device,x)
 function restore(){
  if(!change(d=>restoreSavedSession(d,device,id,offer))){
   notify('The saved session changed. Check it again.')
   return
  }
  close()
 }
 return <Modal title={x.title} close={close} footer={offer&&<Btn kind="primary" onClick={restore}>Restore session</Btn>}>
  <div className="rows">
   <div className="row"><I n="archive"/><b>Archived on {s.devices[host].name}</b></div>
   <div className="meta">{x.tool} · {accounts[x.account].name} · {x.project}</div>
   {log.length?log.map((turn,i)=><div key={i}><b>{turn.cmd}</b><p>{turn.lines.join('\n')}</p></div>):<p>No saved output.</p>}
   {offer&&<p>Restore returns this session to its project. Choose Continue there when you’re ready. Withdrawn requests stay unsent.</p>}
  </div>
 </Modal>
}
