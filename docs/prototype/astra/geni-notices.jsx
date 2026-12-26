import React,{useEffect,useRef,useState} from 'react'
import {assistantOverview,markNotices} from './geni-notices.js'
import {geniAccess,geniHost} from './host-geni.js'
import {useDesk,I,Modal,Seg} from './ui'

export function NoticeLinks(){
 const {s,device,show}=useDesk()
 const {decisions,unread}=assistantOverview(s,device)
 return <div className="notice-links row">
  <button onClick={()=>show('notices')} aria-label="Geni decisions" title={unread+' unseen'}>
   <I n="bell" s={14}/> Decisions <b className={unread?'new-items':''}>{decisions.length}</b>
  </button>
  <button onClick={()=>show('notices',{section:'activity'})} aria-label="Geni activity"><I n="history" s={14}/> Activity</button>
 </div>
}

export function NoticeList({section='decisions'}){
 const {s,device,go,show,change,close}=useDesk()
 const [tab,select]=useState(section)
 const list=useRef()
 const host=geniHost(s,device)
 const {decisions,activity,unread}=assistantOverview(s,device)
 const reviewing=tab==='decisions'
 const rows=reviewing?decisions:activity
 const pending=JSON.stringify(reviewing?decisions.filter(row=>!row.read).map(row=>row.key):[])
 // A notice below the fold, on a hidden device or in another tab stays new.
 useEffect(()=>{
  if(!list.current||!reviewing||!unread||!window.IntersectionObserver)return
  const observer=new IntersectionObserver(items=>{
   if(document.hidden)return
   const shown=items.filter(o=>o.isIntersecting&&o.intersectionRatio>=.5).map(o=>o.target.dataset.unread)
   if(shown.length)change(d=>markNotices(d,device,shown))
  },{threshold:.5})
  const watch=()=>{
   observer.disconnect()
   if(!document.hidden)list.current?.querySelectorAll('[data-unread]').forEach(el=>observer.observe(el))
  }
  watch()
  document.addEventListener('visibilitychange',watch)
  return()=>{observer.disconnect();document.removeEventListener('visibilitychange',watch)}
 },[device,host,pending,reviewing,change])
 function open({dialog,page,id,extra,...args}){
  if(dialog)show(dialog,args)
  else go(page,id,extra)
 }
 return <Modal title="Geni overview" close={close} className="geni-overview">
  {geniAccess(s,device)!=='online'?<p>This computer is unavailable. Reopen Geni after checking its connection and access.</p>:<>
   <Seg label="Geni overview" className="fill" value={tab} options={[['decisions','Decisions'],['activity','Activity']]} set={select}/>
   <p>{s.devices[host].name} · {reviewing?rows.length+' open'+(unread?' · '+unread+' unseen':''):'Running work, schedules and recent results'}</p>
   <div className="notice-list" ref={list}>
    {rows.map(row=><button key={row.key} data-unread={!row.read&&reviewing?row.key:undefined}
     onClick={()=>open(row.target)} aria-label={row.action+' · '+row.title}>
     <I n={row.icon} s={16}/><span className="grow"><b>{row.title}</b><small>{row.detail}</small></span>
     <span className="notice-action">{row.action}</span><I n="right" s={14}/>
    </button>)}
    {!rows.length&&<p>{reviewing?'You’re caught up.':'No shared activity yet.'}</p>}
   </div>
   <small>{reviewing?'Opening an item leaves it here until you resolve it.':'Based on current access. Open the original item for its full history.'}</small>
  </>}
 </Modal>
}
