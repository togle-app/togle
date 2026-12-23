import React,{useEffect,useRef,useState} from 'react'
import {accounts,agentPane,canWrite,hosts,states,visible} from './model'
import {folderKey,fullPath,labelOf,projectTree} from './projects'
import {useDesk,Btn,I,Status,Dot} from './ui'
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
 function pin({host,folder,account}){
  if(!canWrite(s,host,device))return
  const item={host,folder,account}
  setPins(old=>old.some(p=>folderKey(p)===folderKey(item))?old:[...old,item])
  notify(labelOf(folder)+' pinned to '+hosts[host].name)
 }
 function open(x){
  const args={agentId:x.id,paneId:v.lastPane?.[x.id]||x.tabs[0].id,detail:true,focusPrompt:x.id}
  if(compact&&v.page!=='agents')go('agents',x.id,args)
  else navigate(args)
 }
 const expand=key=>!hidden[key]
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
      {p.pinned?<Starters project={p}/>:<Btn className="pin-recent" icon="pin" label={'Pin '+p.folder+' on '+h.name} size={14} disabled={!canWrite(s,id,device)} onClick={()=>pin(p)}/>}
     </div>
     {opened&&<div className="branches">{p.sessions.map(x=>{
      const chosen=x.id===current?.id
      const state=s.tasks.find(t=>t.id===x.taskId)?.status||'idle'
      const agent=agentPane(x)
      const type=x.taskId?'Linked task':agent?'Agent':'Terminal'
      return <div data-node="" key={x.id}>
       <button data-main="" className={'row tree-session'+(chosen?' selected':'')} aria-current={chosen?'page':undefined} title={[x.title,type,agent?.profile||x.tool,accounts[x.account].name,states[state]].join(' · ')} onClick={()=>open(x)}>
        <I n={x.taskId?'tasks':agent?'bot':'terminal'} s={15}/><span className="ellipsis grow">{x.title}</span>
        {!compact&&<small>{accounts[x.account].name}</small>}{state!=='idle'&&<Status iconOnly value={state}/>}
       </button>
      </div>
     })}</div>}
    </div>
   })}</div>}
  </section>
 })}
 </div>
}
