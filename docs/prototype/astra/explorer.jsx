import React,{useEffect,useRef,useState} from 'react'
import {computers,accounts,agentPane,states,visible} from './model'
import {folderKey,fullPath,labelOf,projectTree} from './projects'
import {useDesk,Btn,I,Status,Dot} from './ui'
import {Starters} from './project-ui'
import {coordinatorTitle,sessionStatus,sessionVisible} from './coordination.js'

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
 const {pins,s,v,show,go,navigate,device,narrow,panel,small,openedSession,setGeni}=useDesk()
 const root=useRef(null)
 const [hidden,setHidden]=useState({})
 const current=v.page==='agents'&&(!narrow||v.detail)?s.sessions.find(x=>x.id===v.agentId&&sessionVisible(s,device,x)):null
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
 function open(x){
  const args={agentId:x.id,paneId:v.lastPane?.[x.id]||x.tabs[0].id,detail:true,focusPrompt:x.id}
  // The project tree spans all computers, even when the full browser was
  // last filtered to a single computer. Honor the row selected in the tree.
  if(compact&&v.host!=='all'&&v.host!==x.host)args.host='all'
  if(openedSession===x.id)setGeni(false)
  if(compact&&v.page!=='agents')go('agents',x.id,{...args,named:false})
  else navigate(args)
 }
 const expand=key=>!hidden[key]
 const flip=(key,open)=>setHidden(h=>({...h,[key]:open}))
 const arrow=open=><I n={open?'chevron':'right'} s={13}/>
 return <div ref={root} className={'explorer '+(compact?'compact':'roomy')} onKeyDown={keys} aria-label="Session explorer" role="group">
 {computers(s).map(id=>{
  if(!visible(s,device,id)||!compact&&v.host!=='all'&&v.host!==id)return null
  const h=s.devices[id],expanded=expand(id)
  const folders=projectTree(pins,rows||s.sessions.filter(x=>sessionVisible(s,device,x)),id).filter(g=>!filtering||g.sessions.length)
  if(filtering&&!folders.length)return null
  return <section data-node="" key={id}>
   <div className="row tree-machine"><button data-main="" className="grow" aria-expanded={expanded} onClick={()=>flip(id,expanded)}>{arrow(expanded)}<I n={h.icon} s={15}/>{h.name}<Dot color={s.live[id]?'teal':'grey'}/></button>
   <Btn icon="sliders" label={h.name+' device settings'} size={14} onClick={()=>show('settings',{tab:'devices',host:id})}/></div>
   {expanded&&<div className="branches">{folders.map(p=>{
    const opened=expand(p.key)
    return <div data-node="" key={p.key}>
     <div className={'row tree-folder'+(p.pinned?' pinned':'')}>
      <button data-main="" className="grow" aria-label={p.folder+' on '+h.name} aria-expanded={p.sessions.length?opened:undefined} title={fullPath(id,p.folder)+' · '+accounts[p.account].name+(p.pinned?' · Pinned':'')} onClick={()=>p.sessions.length?flip(p.key,opened):show('folders',{host:id,folder:p.folder})}>
       {!!p.sessions.length&&arrow(opened)}<I n="folder" s={15}/><span className="ellipsis">{labelOf(p.folder)}</span>
      </button>
      {p.pinned&&<Starters project={p}/>}
     </div>
     {opened&&<div className="branches">{p.sessions.map(x=>{
      const chosen=x.id===current?.id
      const state=sessionStatus(s,device,x)
      const agent=agentPane(x)
      const title=coordinatorTitle(x)
      const type=x.geni?'Geni · Can coordinate linked sessions':x.taskId?'Linked task':agent?'Agent':'Terminal'
      return <div data-node="" key={x.id}>
       <button data-main="" className={'row tree-session'+(chosen?' selected':'')} aria-current={chosen?'page':undefined} title={[title,type,agent?.profile||x.tool,accounts[x.account].name,states[state]].join(' · ')} onClick={()=>open(x)}>
        <I n={x.taskId?'tasks':agent?'bot':'terminal'} s={15}/><span className="ellipsis grow">{title}</span>
        {x.geni?<span className="geni-tag">Geni</span>:!compact&&<small>{accounts[x.account].name}</small>}{state!=='idle'&&<Status iconOnly value={state}/>}
       </button>
      </div>
     })}</div>}
    </div>
   })}</div>}
  </section>
 })}
 </div>
}
