import React,{useEffect,useRef,useState} from 'react'
import {accounts,agentPane,convertSession,hosts,states,tabName,visible} from './model'
import {canLaunch,folderKey,fullPath,labelOf,projectTree} from './projects'
import {useDesk,Btn,Modal,I,ToolMark,Status,Dot} from './ui'
import {Starters} from './project-ui'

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
 const {pins,setPins,s,v,show,go,navigate,device,narrow,panel,small,notify}=useDesk()
 const root=useRef(null)
 const [hidden,setHidden]=useState({})
 const current=v.page==='agents'&&(!narrow||v.detail)?s.sessions.find(x=>x.id===v.agentId):null
 const filtering=!compact&&(v.agentQuery||v.agentFilter!=='all')
 useEffect(()=>{
  if(!current)return
  const project=folderKey({host:current.host,folder:current.project})
  setHidden(h=>({...h,[current.host]:false,[project]:false,[current.id]:false}))
 },[current?.id,current?.tabs.length])
 useEffect(()=>{
  if(!current||!root.current?.offsetWidth)return
  const frame=requestAnimationFrame(()=>{
   const active=root.current?.querySelector('.tree-tab.active')
   const scroll=root.current?.closest('.scroller')
   if(!active||!scroll)return
   const bounds=scroll.getBoundingClientRect(),row=active.getBoundingClientRect()
   if(row.bottom>bounds.bottom||row.top<bounds.top)scroll.scrollTop+=row.top-bounds.top-scroll.clientHeight/2
  })
  return ()=>cancelAnimationFrame(frame)
 },[current?.id,current?.tabs.length,v.paneId,panel,small])
 function pin({host,folder,account}){
  if(!canLaunch(s,host,device))return
  const item={host,folder,account}
  setPins(old=>old.some(p=>folderKey(p)===folderKey(item))?old:[...old,item])
  notify(labelOf(folder)+' pinned to '+hosts[host].name)
 }
 function open(x,pane){
  const args={agentId:x.id,paneId:pane?.id??x.tabs[0].id,detail:true,focusPrompt:x.id}
  if(compact&&v.page!=='agents')go('agents',x.id,args)
  else navigate(args)
  setHidden(h=>({...h,[x.id]:false}))
 }
 const expand=(key,defaultHidden=false)=>!(hidden[key]??defaultHidden)
 const flip=(key,open)=>setHidden(h=>({...h,[key]:open}))
 const arrow=open=><I n={open?'chevron':'right'} s={13}/>
 return <div ref={root} className={'explorer '+(compact?'compact':'roomy')} onKeyDown={keys} aria-label="Session explorer" role="group">
 {['pc','vps'].map(id=>{
  if(!visible(s,device,id)||!compact&&v.host!=='all'&&v.host!==id)return null
  const h=hosts[id],expanded=expand(id)
  const folders=projectTree(pins,rows||s.sessions,id).filter(g=>!filtering||g.sessions.length)
  if(filtering&&!folders.length)return null
  return <section data-node="" key={id}>
   <div className="row tree-machine"><button data-main="" className="grow" aria-expanded={expanded} onClick={()=>flip(id,expanded)}>{arrow(expanded)}<I n={h.icon} s={15}/>{h.name}<Dot color={s.live[id]?'teal':'grey'}/></button>
   <Btn icon="folderPlus" label={'Pin folders on '+h.name} size={15} onClick={()=>{flip(id,false);show('folders',{host:id})}}/>
   <Btn icon="sliders" label={h.name+' device settings'} size={14} onClick={()=>show('settings',{tab:'devices',host:id})}/></div>
   {expanded&&<div className="branches">{folders.map(p=>{
    const opened=expand(p.key)
    return <div data-node="" key={p.key}>
     <div className={'row tree-folder'+(p.pinned?' pinned':'')}>
      <button data-main="" className="grow" aria-label={p.folder+' on '+h.name} aria-expanded={p.sessions.length?opened:undefined} title={fullPath(id,p.folder)+' · '+accounts[p.account].name+(p.pinned?' · Pinned':'')} onClick={()=>p.sessions.length?flip(p.key,opened):show('folders',{host:id,folder:p.folder})}>
       {p.sessions.length?arrow(opened):<I n="pin" s={12}/>}<I n="folder" s={15}/><span className="ellipsis">{labelOf(p.folder)}</span>
      </button>
      {p.pinned?<Starters project={p}/>:<Btn className="pin-recent" icon="pin" label={'Pin '+p.folder+' on '+h.name} size={14} disabled={!canLaunch(s,id,device)} onClick={()=>pin(p)}/>}
     </div>
     {opened&&<div className="branches">{p.sessions.map(x=>{
      const chosen=x.id===current?.id
      const state=s.tasks.find(t=>t.id===x.taskId)?.status||'idle'
      const unfolded=expand(x.id,!chosen)
      const type=x.mode==='agent'?'Master agent':'Terminal group'
      return <div data-node="" key={x.id}>
       <div className={'row tree-session'+(chosen?' selected':'')}>
        <button aria-label={x.title+' terminals'} aria-expanded={unfolded} onClick={()=>flip(x.id,unfolded)}>{arrow(unfolded)}</button>
        <button data-main="" className="grow" aria-current={chosen?'page':undefined} title={[x.title,type,x.tool,accounts[x.account].name,states[state]].join(' · ')} onClick={()=>open(x)}>
         <ToolMark name={x.tool} s={15}/><span className="ellipsis grow">{x.title}</span>
         {!compact&&<small>{accounts[x.account].name}</small>}{state!=='idle'&&<Status iconOnly value={state}/>}
        </button>
       </div>
       {unfolded&&<div className="branches">{x.tabs.map((t,i)=><div key={t.id} data-node="">
        <button data-main="" className={'tree-tab '+(chosen&&(v.paneId||x.tabs[0].id)===t.id?'active':'')} onClick={()=>open(x,t)} title={x.title+' · '+fullPath(id,t.cwd)} aria-current={chosen&&(v.paneId||x.tabs[0].id)===t.id?'true':undefined}>
         <I n={i===0&&x.mode==='agent'?'agents':'terminal'} s={14}/><span className="ellipsis">{tabName(x,t)}</span>{i===0&&x.mode==='agent'&&<small>Master</small>}
        </button></div>)}</div>}
      </div>
     })}</div>}
    </div>
   })}</div>}
  </section>
 })}
 </div>
}

export function SessionType({id}){
 const {s,change,close,navigate,notify,device}=useDesk()
 const x=s.sessions.find(x=>x.id===id)
 const master=x.mode==='agent',existing=agentPane(x)
 const [choice,set]=useState(existing?.type||'Codex')
 const canEdit=canLaunch(s,x.host,device)&&x.owner===device
 function apply(){
  if(!canEdit)return
  change(d=>convertSession(d,id,device,master?'group':'agent',choice))
  navigate({paneId:null,focusPrompt:id})
  close()
  notify(master?'Terminal group ready. '+existing.type+' is still running.':choice+' is the master agent.')
 }
 return <Modal title={master?'Switch to a terminal group?':'Add a master agent'} close={close} footer={<><Btn onClick={close}>Cancel</Btn><Btn kind="primary" disabled={!canEdit} onClick={apply}>{master?'Switch to terminal group':existing?'Restore master agent':'Add master agent'}</Btn></>}>
 <div className="rows session-type"><div className="reviewbox"><b>{x.title}</b><small>{hosts[x.host].name} · {accounts[x.account].name} · {fullPath(x.host,x.project)}</small></div>
 {master?<p>{existing.type} will keep running in a regular tab. Your shell opens first. You can restore the master agent at any time.</p>:existing?<p>Make the running {existing.type} tab the master again. It opens first and stays visible in a split.</p>:<>
 <p>Choose the agent to open first and keep alongside your shells in a split.</p>
 <div className="row wrap">{['Codex','Claude Code','Antigravity'].map(tool=><Btn key={tool} kind={choice===tool?'soft':'outline'} aria-pressed={choice===tool} onClick={()=>set(tool)}><ToolMark name={tool}/>{tool}</Btn>)}</div></>}
 <p className="note"><I n="checkCircle"/>All open terminals, history and {x.taskId?'the linked task':'drafts'} stay in this session.</p>
 {!canEdit&&<p className="warning">Take control on a connected device to switch session type.</p>}</div></Modal>
}
