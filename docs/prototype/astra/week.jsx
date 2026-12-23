import React,{useState} from 'react'
import {accounts,people,niceDate,offsetDate,range,scheduleDefaults,time,times} from './model'
import {useDesk,Orb,I,Btn,Choice,Seg,Dot} from './ui'
import {AgentTag} from './agents'

const hours=Array.from({length:10},(_,i)=>i+8)
function place(at,duration){
 return {top:((at-480)/6)+'%',height:(duration/6)+'%'}
}
export function Week({days,rows,changeDay,add,cal,trouble}){
 const {s,v,go,navigate,show,ask}=useDesk()
 const [find,setFind]=useState(false)
 const [duration,setDuration]=useState(30)
 const [who,choose]=useState('maya')
 const [picked,pick]=useState(null)
 const account=cal.includes('work')?'work':cal[0]
 const available=account==='personal'?['avery']:['maya','leo','sofia','jo','mina']
 const guest=available.includes(who)?who:available[0]
 const guests=guest==='maya'?['maya','leo']:[guest]
 const invitees=guests.map(id=>people[id].name.split(' ')[0]).join(' and ')
 const launch=guest==='maya'&&s.mail.find(m=>m.id==='launch'&&m.account===account)&&!s.events.some(e=>e.source==='launch'&&e.invited)
 const span=days.slice(0,5)
 const candidates=span.filter(day=>day>=0&&day<=30).flatMap(day=>{
  const options=times(s,day,duration,null,guests).filter(t=>!t.reason)
  const first=day===0?630:day===1?840:960
  const at=[first,840,630,960,780,600].map(time=>options.find(o=>o.at===time)).find(Boolean)||options[0]
  if(!at)return []
  return [{at:at.at,day,duration,why:day===0&&at.at+duration<=900?'Before the 3 PM call':day===1&&at.at===840&&launch?'Matches Maya’s request':at.at<720?'Keeps the afternoon open':'Leaves the morning free'}]
 }).slice(0,3)
 const slot=candidates.find(o=>o.day===picked)||(launch&&candidates.find(o=>o.day===1))||candidates[0]
 const current=rows.filter(e=>span.includes(e.day))
 function review(){
  if(!slot||!account)return
  const draft=launch&&slot.day===1&&slot.at>=720?scheduleDefaults(launch):{...scheduleDefaults(),title:'Meeting with '+invitees,account}
  show('invite',{event:{...draft,guests,day:slot.day,at:slot.at,duration}})
 }
 return <section className="week-view grow">
 <header className="row wrap"><h2>Calendar</h2><Choice icon="agents" label="Calendar account" options={[['all','All accounts'],['work','Work'],['personal','Personal']]} value={v.scope} set={scope=>{navigate({scope});pick(null)}}/>
 <div className="grow"/><Seg label="Calendar view" value="week" options={[['agenda','Agenda'],['week','Week']]} set={calMode=>navigate({calMode})}/>
 <Btn kind={find?'soft':'outline'} onClick={()=>setFind(!find)}><Orb s={18}/>Find a time</Btn><Btn kind="primary" icon="plus" label="New meeting" onClick={add}/></header>
 <div className="row wrap week-strip"><h3>{niceDate(span[0]).split(', ')[1]} – {niceDate(span.at(-1)).split(', ')[1]}</h3>
 <Btn icon="left" label="Previous week" disabled={v.day<=-13} onClick={()=>changeDay(v.day-7)}/><Btn icon="right" label="Next week" disabled={v.day>20} onClick={()=>changeDay(v.day+7)}/><Btn kind="quiet" onClick={()=>changeDay(0)}>Today</Btn>
 <span className="grow"/>{cal.map(k=><small key={k} className="inline"><Dot color={accounts[k].color}/>{accounts[k].name}</small>)}<small>Berlin</small></div>
 {trouble.map(r=><button className="warning box-link" key={r.account} onClick={()=>ask('Check the calendar agent',{intent:'connect',feature:'cal',account:r.account,resume:'agenda'})}>{accounts[r.account].name} availability is missing · Check agent<I n="right"/></button>)}
 <div className="week-body grow">
 <div className="scroller grow">
 <div className="week-grid">
 <div className="hours">{hours.map(h=><time key={h} style={place(h*60,0)}>{time(h*60).replace(':00','')}</time>)}</div>
 {span.map(day=><div className={'week-day '+(day===0?'current':'')} key={day}>
 <button className="date-label" onClick={()=>navigate({calMode:'agenda',day,eventId:null})}>{niceDate(day).split(',')[0]} <b>{offsetDate(day).getUTCDate()}</b></button>
 <div className="day-lines">
 {day===0&&<i className="now-line"/>}
 {current.filter(e=>e.day===day).map(e=><button key={e.id} className={'event-tile '+e.account} onClick={()=>go('meetings',e.id)} style={place(e.at,e.duration)} title={e.title+' · '+range(e.at,e.duration)}>
 <b className="ellipsis">{e.title}</b>{e.duration>=45&&<small>{time(e.at)}</small>}</button>)}
 {find&&candidates.filter(o=>o.day===day).map(o=><button key={o.at} style={place(o.at,o.duration)} className={'event-tile slot-tile '+(o===slot?'picked':'')} onClick={()=>pick(day)}>{time(o.at)}</button>)}
 </div></div>)}
 </div>
 </div>
 {find&&<aside className="finder scroller">
 <div className="row"><Orb s={21}/><h3 className="grow">Find a time</h3><Btn icon="smallX" label="Close time finder" onClick={()=>setFind(false)}/></div>
 <div className="row wrap"><Choice label="Meet with" options={available.map(id=>[id,id==='maya'?'Maya and Leo':people[id].name])} value={guest} set={id=>{choose(id);pick(null)}}/>
 <Choice label="Meeting length" options={[15,30,45,60].map(n=>[String(n),n+' min'])} value={String(duration)} set={n=>setDuration(+n)}/></div>
 <p>I checked {s.access.work.cal&&s.access.personal.cal?'both calendars':accounts[account].name+' availability'} and the guests’ free time.</p>
 {candidates.map(o=><button key={o.day} aria-pressed={slot===o} className={'slot-pick '+(slot===o?'selected':'')} onClick={()=>pick(o.day)}><b>{niceDate(o.day)} · {time(o.at)}</b><small>{o.why}</small></button>)}
 {!slot&&<p>No matches this week. Try a different week or a shorter meeting.</p>}
 <div className="finder-foot"><small>From {accounts[account].name}</small><AgentTag account={account} kind="cal"/>
 <Btn kind="primary wide-btn" onClick={review} disabled={!slot}>Review invite<I n="arrowRight" s={14}/></Btn></div>
 </aside>}
 </div>
 </section>
}
