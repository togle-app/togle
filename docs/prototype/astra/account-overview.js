// Derive the same counts as Today and Devices. A connected mailbox is not
// evidence that a CLI is signed in to that address.
import {accounts,agentPane,computers,visible} from './model.js'
import {attention,dependencies} from './attention.js'
import {sessionStatus} from './session-state.js'
import {checkMeter,checkReserve} from './task-checks.js'

export function accountOverview(s,device,requests=attention(s,device)){
 const hosts=computers(s).filter(h=>visible(s,device,h))
 const sessions=hosts.flatMap(h=>dependencies(s,h,device).sessions)
 const updates=Object.values(s.followUps||{})
 const rows=[]
 for(const account of Object.keys(accounts)){
  const turns=requests.filter(e=>(e.mail||e.task||e.route)?.account===account)
  const mail=s.access?.[account]?.mail
  const items=sessions.filter(x=>x.account===account&&!x.closed&&agentPane(x)).map(x=>{
   const pane=agentPane(x),status=sessionStatus(s,device,x)
   const p=s.profiles.find(p=>!p.hidden&&p.account===account&&p.host===x.host&&p.id===pane.profile&&p.tool===pane.type)
   const hidden=device==='phone'&&!s.grants[x.host]?.usage
   const meter=hidden||status==='offline'||p?.needsLogin?null:checkMeter(s,p)
   const valid=meter?.fresh&&meter.signedIn!==false&&meter.subscribed!==false&&
    Number.isFinite(meter.remaining)&&meter.remaining>=0&&meter.remaining<=100
   const allowance=hidden?'Usage private':p?.needsLogin?'Sign in needed':status==='offline'?'Offline':
    valid?meter.remaining+'% remaining':p?.tool==='Codex'?'No recent reading':''
   return {id:x.id,title:x.title,host:x.host,tool:pane.type,profile:p?.label,
    identity:device==='desk'?p?.hint:'',allowance,status,low:!!valid&&meter.remaining<=checkReserve(s)}
  })
  const active=items.filter(x=>x.status==='working').length
  const reminders=updates.filter(r=>r.account===account&&!turns.some(t=>t.mail?.id===r.thread)).length
  if(!items.length&&!turns.length&&!reminders&&!Object.values(s.access?.[account]||{}).some(Boolean))continue
  const selected=mail?.tool?.links?.find(l=>l.id===mail.tool.link)
  const address=device==='desk'&&mail&&!mail.summaryOnly?(selected?.address||accounts[account].address):''
  rows.push({account,active,items,needs:turns.length,reminders,address})
 }
 return {rows,hosts,active:rows.reduce((sum,row)=>sum+row.active,0)}
}
