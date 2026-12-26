import React,{useState} from 'react'
import {accounts,people,niceDate,offsetDate,range,scheduleDefaults,time,times} from './model'
import {useDesk,Orb,I,Btn,Choice,Dot} from './ui'

const hours=Array.from({length:10},(_,i)=>i+8)
function place(at,duration){
 return {top:((at-480)/6)+'%',height:(duration/6)+'%'}
}
export function Week({days,rows,changeDay,cal,trouble,find,setFind,openDay,children}){
 const {s,v,go,show,ask}=useDesk()
 const [duration,setDuration]=useState(30)
 const [who,choose]=useState('none')
 const [picked,pick]=useState(null)
 const account=cal.includes('work')?'work':cal[0]
 React.useEffect(()=>{if(!find){choose('none');pick(null)}},[find,account])
 const available=account==='personal'?['avery']:['maya','leo','maya-leo','sofia','jo','mina']
 const guest=available.includes(who)?who:'none'
 const guests=guest==='none'?[]:guest==='maya-leo'?['maya','leo']:[guest]
 const invitees=guests.map(id=>people[id].name.split(' ')[0]).join(' and ')
 const span=days
 const candidates=span.filter(day=>day>=0&&day<=30).flatMap(day=>{
  const options=times(s,day,duration,null,guests).filter(t=>!t.reason)
  const at=options.find(o=>o.at>=600)||options[0]
  if(!at)return []
  return [{at:at.at,day,duration}]
 }).slice(0,3)
 const slot=candidates.find(o=>o.day===picked)||candidates[0]
 const current=rows.filter(e=>span.includes(e.day))
 function review(){
  if(!slot||!account)return
  const title=guests.length?'Meeting with '+invitees:'New event'
  show('invite',{event:{...scheduleDefaults(),title,account,guests,day:slot.day,at:slot.at,duration}})
 }
 return <section className="week-view grow">
 <div className="row wrap week-strip"><h3>{niceDate(span[0]).split(', ')[1]} – {niceDate(span.at(-1)).split(', ')[1]}</h3>
 <Btn icon="left" label="Previous week" disabled={v.day<=-13} onClick={()=>changeDay(v.day-7)}/><Btn icon="right" label="Next week" disabled={v.day>20} onClick={()=>changeDay(v.day+7)}/><Btn kind="quiet" onClick={()=>changeDay(0)}>Today</Btn>
 <span className="grow"/>{cal.map(k=><small key={k} className="inline"><Dot color={accounts[k].color}/>{accounts[k].name}</small>)}<small>Berlin</small></div>
 {trouble.map(r=><button className="warning box-link" key={r.account} onClick={()=>ask('Check the calendar connection',{intent:'connect',feature:'cal',account:r.account,resume:'agenda'})}>{accounts[r.account].name} availability is missing · Check connection<I n="right"/></button>)}
 <div className="week-body grow">
 <div className="scroller grow">
 <div className="week-grid">
 <div className="hours">{hours.map(h=><time key={h} style={place(h*60,0)}>{time(h*60).replace(':00','')}</time>)}</div>
 {span.map(day=><div className={'week-day '+(day===0?'current':'')} key={day}>
 <button className="date-label" onClick={()=>openDay(day)}>{niceDate(day).split(',')[0]} <b>{offsetDate(day).getUTCDate()}</b></button>
 <div className="day-lines">
 {day===0&&<i className="now-line"/>}
 {current.filter(e=>e.day===day).map(e=><button key={e.id} className={'event-tile '+e.account} onClick={()=>{setFind(false);go('meetings',e.id)}} style={place(e.at,e.duration)} title={e.title+' · '+range(e.at,e.duration)}>
 <b className="ellipsis">{e.title}</b>{e.duration>=45&&<small>{time(e.at)}</small>}</button>)}
 {find&&candidates.filter(o=>o.day===day).map(o=><button key={o.at} style={place(o.at,o.duration)} className={'event-tile slot-tile '+(o===slot?'picked':'')} onClick={()=>pick(day)}>{time(o.at)}</button>)}
 </div></div>)}
 </div>
 </div>
 {children}
 {find&&<aside className="finder scroller">
 <div className="row"><Orb s={21}/><h3 className="grow">Find a time</h3><Btn icon="smallX" label="Close time finder" onClick={()=>setFind(false)}/></div>
 <div className="row wrap"><Choice label="Meet with" options={[[ 'none','No guests'],...available.map(id=>[id,id==='maya-leo'?'Maya and Leo':people[id].name])]} value={guest} set={id=>{choose(id);pick(null)}}/>
 <Choice label="Meeting length" options={[15,30,45,60].map(n=>[String(n),n+' min'])} value={String(duration)} set={n=>setDuration(+n)}/></div>
 <p>I checked {s.access.work.cal&&s.access.personal.cal?'both calendars':accounts[account].name+' availability'}{guests.length?' and availability for '+invitees:''}.</p>
 {candidates.map(o=><button key={o.day} aria-pressed={slot===o} className={'slot-pick '+(slot===o?'selected':'')} onClick={()=>pick(o.day)}><b>{niceDate(o.day)}</b><small>{range(o.at,duration)}</small></button>)}
 {!slot&&<p>No matches this week. Try a different week or a shorter meeting.</p>}
 <div className="finder-foot"><small>Calendar · {accounts[account].name}</small>
 <Btn kind="primary wide-btn" onClick={review} disabled={!slot}>{guests.length?'Review invite':'Review event'}<I n="arrowRight" s={14}/></Btn></div>
 </aside>}
 </div>
 </section>
}
