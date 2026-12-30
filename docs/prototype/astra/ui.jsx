import React,{useRef,useEffect,useState,useContext,createContext} from 'react'
import {Icon} from './Icon.tsx'
import {accounts,people,states} from './model'
export const Desk=createContext(null)
export const useDesk=()=>useContext(Desk)
export const art=__art
const icons={
 message:'M6 18H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2h-8l-5 4zM7 9h10m-10 4h6',
 pin:'M14 3l7 7-3 1-4 4v4l-9-9h4l4-4 1-3zM9 15l-6 6',
 folder:'M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM3 10h18',
 phone:'M7 2h10a2 2 0 0 1 2 2v16a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2Zm4 16.5h2',
 right:'m9 6 6 6-6 6',left:'m15 6-6 6 6 6',up:'m6 15 6-6 6 6',
 panel:'M4 4h16q1 0 1 1v14q0 1-1 1H4q-1 0-1-1V5q0-1 1-1ZM15 4v16',
 both:'M14 16H3a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1h15a1 1 0 0 1 1 1v2M9 16v4m-4 0h8M16 10h6v11h-6z',
 mail:'M4 5h16q1 0 1 1v12q0 1-1 1H4q-1 0-1-1V6q0-1 1-1ZM3 7l9 6 9-6',
 calendar2:'M5 5h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2Zm3-3v5m8-5v5M3 10h18m-13 4h2m4 0h2m-8 3h2',
 command:'M9 9H6a3 3 0 1 1 3-3v12a3 3 0 1 1-3-3h12a3 3 0 1 1-3 3V6a3 3 0 1 1 3 3H9',
 checkCircle:'M21 12a9 9 0 1 1-4-7.5M9 11l3 3 9-10',
 arrowNE:'M6 18 18 6M7 6h11v11',
 reply:'M9 5 2 12l7 7v-4c6 0 9 1 13 5-1-7-4-11-13-11z',
 compose:'M13 4H5a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2h13a2 2 0 0 0 2-2v-8M16 5l3 3M8 16l1-4L18 3q1-1 2 0l1 1q1 1 0 2l-9 9z',
 sun:'M17 12a5 5 0 1 1-10 0 5 5 0 0 1 10 0ZM12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5m11 11L19 19M5 19l1.5-1.5m11-11L19 5',
 moon:'M20.5 14.2A8.5 8.5 0 0 1 9.8 3.5a8.8 8.8 0 1 0 10.7 10.7Z',
 book:'M12 6c-2-2-6-2-10-1v14c4-1 8-1 10 1 2-2 6-2 10-1V5c-4-1-8-1-10 1Zm0 0v14',
 archive:'M3 4h18v5H3zM5 9v11h14V9M10 13h4',
 shield:'M12 2c3 2 5 3 9 3v6c0 5-5 9-9 11-4-2-9-6-9-11V5c4 0 6-1 9-3Zm-4 9 3 3 5-5',
 expand:'M3 9V3h6m6 0h6v6m0 6v6h-6m-6 0H3v-6',
 shrink:'M9 3v6H3M21 9h-6V3m0 18v-6h6m-18 0h6v6',
 split:'M4 4h16q1 0 1 1v14q0 1-1 1H4q-1 0-1-1V5q0-1 1-1ZM12 4v16',
 splitDown:'M4 4h16q1 0 1 1v14q0 1-1 1H4q-1 0-1-1V5q0-1 1-1ZM3 12h18',
 branch:'M8 5a2 2 0 1 1-4 0 2 2 0 1 1 4 0Zm0 14a2 2 0 1 1-4 0 2 2 0 1 1 4 0ZM6 7v10M20 6a2 2 0 1 1-4 0 2 2 0 1 1 4 0ZM18 8v1a5 5 0 0 1-5 5h-2a5 5 0 0 0-4 3',
 info:'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0Zm-9-1v5m0-9v.5',
 bell:'M3 17h18l-2-3v-4a7 7 0 0 0-14 0v4zM10 20q2 2 4 0',
 addTask:'M2 6l2 2 4-5m3 3h10M2 15l2 2 4-5m3 3h3m5-2v7m-3.5-3.5h7',
 enter:'M20 5v10H4m5-5-5 5 5 5',
 sliders:'M3 7h3m4 0h11M3 17h11m4 0h3M10 7a2 2 0 1 0-4 0 2 2 0 1 0 4 0Zm8 10a2 2 0 1 0-4 0 2 2 0 1 0 4 0Z',
 laptop:'M4 16V5h16v11M2 16h20l-2 3H4Z',
 video:'M4 5h11v14H4a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2Zm11 5 7-4v12l-7-4',
 coffee:'M3 9h14v6a5 5 0 0 1-5 5H8a5 5 0 0 1-5-5Zm14 1h2a3 3 0 0 1 0 6h-2M6 3v2m4-2v2m4-2v2',
 external:'M13 4h7v7M20 4 10 14m-1-9H4v15h15v-5',
 keyboard:'M2 5h20v14H2zM6 9h.1M10 9h.1M14 9h.1M18 9h.1M7 12h.1m4 0h.1m4 0h.1m-7 3h8',
 bolt:'M14 2 4 14h7l-1 8 10-13h-7z',
 paused:'M9 5v14M15 5v14',
 offline:'M2 2l20 20M5 9q-2 1-3 2m6 2-3 2m3 3q4-4 8 0m-4 3h.1M9 6a17 17 0 0 1 13 5m-9 0q3 0 6 4',
 smallX:'M6 6l12 12M18 6 6 18',
 person:'M16 8a4 4 0 1 1-8 0 4 4 0 0 1 8 0ZM4 20a8 7 0 0 1 16 0',
 retry:'M4 9V3m0 6h6M4 9a8.5 8.5 0 1 1 0 6',
 sort:'M4 6h16M4 12h11M4 18h6',
 team:'M12 8a3.5 3.5 0 1 1-7 0 3.5 3.5 0 0 1 7 0ZM2 20v-1.6a4 4 0 0 1 4-4h5a4 4 0 0 1 4 4V20M16 4.8a3.5 3.5 0 0 1 0 6.5M18 14.5a4.6 4.6 0 0 1 4 4.5v1',
 hash:'M9 3 5 21M19 3l-4 18M3 9h18M2 15h18',
 shell:'M4 4h16a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1Zm3 5 3 3-3 3m6 0h4',
}
export function I({n,s=17}){
 if(!icons[n])return <Icon name={n} size={s}/>
 return <svg width={s} height={s} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d={icons[n]}/></svg>
}
export function Orb({s=23}){
 return <span className="orb" aria-hidden="true" style={{width:s,height:s}}>{['geniBase','geniOrbit','geniInner','geniOuter','geniSpark'].map(key=><img key={key} draggable="false" className={key} alt="" src={art[key]}/>)}</span>
}
export function ToolMark({name,s=16}){
 const mark={'Codex':'codex','Claude Code':'claude','Antigravity':'agy','Grok Build':'grok','Hermes':'hermes','OpenCode':'opencode'}[name]
 return mark?<img className={'toolmark '+mark} src={art[mark]} width={s} height={s} alt=""/>:<I n="terminal" s={s}/>
}
export function Avatar({who,size=34}){
 const p=people[who]||people.alex
 return <span className={'avatar face-'+who} title={p.name} aria-hidden="true" style={{width:size,height:size,fontSize:size*.345,'--face':p.tone}}>{p.initial}</span>
}
export function People({ids,small=false}){
 return <div className="people">{ids.slice(0,4).map(w=><Avatar key={w} who={w} size={small?25:31}/>)}</div>
}
export function Dot({color='indigo'}){return <span aria-hidden className={'dot '+color}/>}
export function Badge({id,short=false}){
 return <span className="account"><Dot color={accounts[id].color}/>{short?accounts[id].name:accounts[id].address}</span>
}
export function Host({id}){
 const {s}=useDesk()
 return <span className="inline"><I n={s.devices[id].icon} s={15}/>{s.devices[id].name}</span>}
export function Status({value,iconOnly=false}){
 if(value==='offline'||value==='paused')return <span className={'status '+value} aria-label={iconOnly?states[value]:undefined}><I n={value} s={16}/>{!iconOnly&&states[value]}</span>
 return <span className={'status '+value} aria-label={iconOnly?states[value]:undefined}>{value==='working'?<span aria-hidden className="workingDots"><svg width="17" height="17" viewBox="0 0 20 20"><circle cx="10" cy="10" r="7.6" stroke="currentColor" fill="none" strokeWidth="2.2" strokeLinecap="round" strokeDasharray=".1 4.67" opacity=".38"/><path d="M10 2.4A7.6 7.6 0 0 1 17.6 10" stroke="currentColor" strokeLinecap="round" fill="none" strokeWidth="2.4"/></svg></span>:value==='ready'?<svg width="17" height="17" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="2.15" aria-hidden="true"><circle cx="10" cy="10" r="7.6" opacity=".25"/><circle cx="10" cy="10" r="7.6" strokeDasharray="37 48" strokeLinecap="round" transform="rotate(-8 10 10)"/></svg>:value==='done'?<I n="checkCircle" s={16}/>:<span className="ring"/>}{!iconOnly&&states[value]}</span>
}
export function Btn({icon,label,children,kind='',onClick,size=16,className='',...props}){
 return <button type="button" className={'btn '+kind+' '+className+(children?'':' icon-only')} onClick={onClick} title={label} aria-label={label} {...props}>{icon&&<I n={icon} s={size}/>}{children}</button>
}
export function Seg({options,value,set,label,className=''}){
 return <div role="group" aria-label={label} className={'seg '+className}>{options.map(([key,name,icon])=><button key={key} type="button" aria-pressed={key===value} className={key===value?'on':''} title={typeof name==='string'?name:undefined} aria-label={typeof name==='string'?name:undefined} onClick={()=>set(key)}>{icon&&<I n={icon} s={16}/>}<span>{name}</span></button>)}</div>
}
export function Choice({label,value,set,options,icon,small=false}){
 return <label className={'choice '+(small?'compact':'')}>{icon&&<I n={icon} s={15}/>}<span>{options.find(([v])=>v===value)?.[1]}</span><I n="chevron" s={14}/><select value={value} aria-label={label} onChange={e=>set(e.target.value)}>{options.map(([val,name])=><option value={val} key={val}>{name}</option>)}</select></label>
}
export function Toggle({on,onChange,label,disabled}){return <button type="button" role="switch" aria-label={label} aria-checked={on} className={'switch '+(on?'yes':'')} disabled={disabled} onClick={()=>onChange(!on)}><i/></button>}
export function Field({title,children,help}){return <label className="field"><span>{title}</span>{children}{help&&<small>{help}</small>}</label>}
export function Empty({icon='inbox',title,text,children}){
 return <div className="empty"><span className="empty-mark">{icon==='orb'?<Orb s={52}/>:<I n={icon} s={29}/>}</span><h2>{title}</h2><p>{text}</p>{children}</div>
}
export function MobileActions({sessions=false}){
 const {go,ask,narrow,mobile}=useDesk()
 if(!narrow)return null
 return <>
 {sessions&&<Btn icon="terminal" size={19} label="Browse sessions" onClick={()=>go('agents')}/>}
 {mobile&&<button type="button" className="mobile-geni" title="Ask Geni" aria-label="Ask Geni" onClick={()=>ask()}><Orb s={25}/></button>}
 </>
}
export function Top({children,detail=true,className=''}){
 const {navigate,v,narrow}=useDesk()
 return <div className={'top '+className}>{detail&&narrow&&<Btn icon="back" label="Back to list" onClick={()=>navigate({detail:false})}/>} {children}{(v.page==='inbox'||v.page==='tasks')&&<MobileActions/>}</div>
}
export function GeniPage({title,children,close,backLabel='Back to Ask Geni',className='',footer}){
 const {setGeni}=useDesk()
 return <aside className={'geni geni-page '+className} aria-label={title}>
  <header className="row">
   <Btn autoFocus icon="back" label={backLabel} onClick={close}/>
   <h2 className="grow ellipsis" title={title}>{title}</h2>
   <Btn icon="smallX" label="Close Ask Geni" onClick={()=>setGeni(false)}/>
  </header>
  <div className="scroller grow geni-page-body">{children}</div>
  {footer&&<footer className="row wrap">{footer}</footer>}
 </aside>
}
export function Modal({title,children,close,wide=false,className='',footer}){
 const ref=useRef()
 useEffect(()=>{
  const el=ref.current
  const prev=document.activeElement
  const initial=el.querySelector('[data-start]')||el.querySelector('button')
  initial?.focus({preventScroll:true})
  function keys(e){
   if(e.key==='Escape'){e.preventDefault();e.stopPropagation();close()}
   if(e.key!=='Tab')return
   const nodes=[...el.querySelectorAll('button:not(:disabled),a[href],input:not(:disabled),textarea:not(:disabled),select:not(:disabled)')].filter(t=>t.offsetWidth)
   if(e.shiftKey&&document.activeElement===nodes[0]){e.preventDefault();nodes.at(-1)?.focus()}
   if(!e.shiftKey&&document.activeElement===nodes.at(-1)){e.preventDefault();nodes[0]?.focus()}
  }
  el.addEventListener('keydown',keys)
  return ()=>{el.removeEventListener('keydown',keys);if(prev?.isConnected)prev.focus({preventScroll:true})}
 },[])
 return <div className="veil" onMouseDown={e=>{if(e.target===e.currentTarget)close()}}><section className={'modal '+className+(wide?' wide':'')} ref={ref} role="dialog" aria-modal="true" aria-label={title}>
 <header className="row"><h2 className="grow">{title}</h2><Btn label="Close dialog" icon="smallX" onClick={close} size={19}/></header>
 <div className="modalbody">{children}</div>
 {footer&&<footer>{footer}</footer>}</section></div>
}
export function useWidth(initial=1200){
 const el=useRef(null), [width,setWidth]=useState(initial)
 React.useLayoutEffect(()=>{const n=el.current;if(!n)return;const measure=()=>{if(n.clientWidth)setWidth(n.clientWidth)};measure();const ro=new ResizeObserver(measure);ro.observe(n);return()=>ro.disconnect()},[])
 return [el,width]
}
export const appThemes=[['dark','Dark'],['light','Light']]
export const keyName=typeof navigator!=='undefined'&&/Mac/.test(navigator.platform)?'⌘':'Ctrl'
