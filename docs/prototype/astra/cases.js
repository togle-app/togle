// The case record is data shared by the reader, the preview, exports and tests.
// Slugs remain stable when a case is reordered. The code is a short reading aid.
import {decisionText} from './design-decisions.js'
import {sessionCases} from './cases-sessions.js'
import {teamChatCases} from './cases-team-chat.js'
import {workCases} from './cases-work.js'
import {sourceCases} from './cases-sources.js'
import {statusCases} from './cases-status.js'
import {platformCases} from './cases-platform.js'
import {assistantCases} from './cases-assistant.js'
import {followCases} from './cases-follow.js'
import {planCases} from './cases-plans.js'
import {roadmapCases} from './cases-roadmap.js'
import {controlCases} from './cases-control.js'

export const kindName={flow:'Workflow',guard:'Access & recovery',reference:'Implementation note',open:'Decision needed'}
export const deviceName={desk:'Desktop',phone:'Phone',both:'Both devices'}
export const reviewName={pending:'Unreviewed',reviewed:'Reviewed',issue:'Needs work'}
export const areas=[...sessionCases,...teamChatCases,...workCases,...sourceCases,...followCases,...statusCases,...assistantCases,...planCases,...platformCases,...roadmapCases,...controlCases]
export const cases=areas.flatMap(({key,code,title,basis,rule,reason,source,items})=>items.map(([slug,name,trial,given,steps,outcome,recovery],i)=>{
 const {type='flow',layout='desk',...options}=trial
 const id=key+'-'+slug
 return {
  id,area:key,category:title,code:code+'-'+String(i+1).padStart(2,'0'),title:name,
  basis,rule,reason,source,type,given,steps:steps.split('|'),outcome,recovery,
  playable:!!options.entry,layout,...options,
 }
}))
export function caseRoute(hash){
 const [route,...rest]=hash.replace(/^#/,'').split(/[&?]/)[0].toLowerCase().split('/')
 if(route!=='cases'&&route!=='try')return null
 return {id:rest.join('/'),run:route==='try'}
}
export function findCases(query='',area='',type='',status='',notes={}){
 const parts=query.toLowerCase().trim().replace(/\broom-(?=\d)/g,'team-').split(/\s+/)
 return cases.filter(c=>{
  if(area&&area!==c.area||type&&type!==c.type&&!(type==='play'&&c.playable))return false
  if(status&&status!==(notes[c.id]?.status||'pending'))return false
  const text=[c.code,c.id,c.category,c.title,c.rule,c.basis,c.reason,c.source,c.given,...c.steps,c.outcome,c.recovery,c.playable&&deviceName[c.layout],notes[c.id]?.text].join(' ').toLowerCase()
  return parts.every(p=>text.includes(p))
 })
}
// Both exports already show the area rule once. Keep each case's own
// evidence and decision wherever it differs from that shared rule.
export function caseDecision(c,group){
 const lines=[]
 if(c.rule!==group.rule)lines.push(c.rule)
 if(c.reason!==group.reason)lines.push(c.reason)
 if(lines.length||c.basis!==group.basis||c.source!==group.source)
  lines.push(c.basis+' · '+c.source)
 return lines
}
export function reviewText(notes={}){
 const result=['# Togle Astra · Business rules and cases','',
  cases.length+' cases · '+cases.filter(c=>c.playable).length+' interactive examples · '+cases.filter(c=>c.type==='open').length+' open decisions','',
  'Open togle-astra-design.html and append the case fragment to its address. Examples use sample data. Review marks reflect the reviewer’s assessment. They are independent of test results.','',decisionText(cases),'']
 for(const group of areas){
  result.push('## '+group.title,'',group.rule,'',group.reason,'',group.basis+' · '+group.source,'')
  for(const c of cases.filter(c=>c.area===group.key)){
   const note=notes[c.id]||{}
   result.push('### '+c.code+' · '+c.title,'',kindName[c.type]+' · '+reviewName[note.status||'pending']+' · #cases/'+c.id+(c.playable?' · '+deviceName[c.layout]+' · #try/'+c.id:''),'',c.given,'',
    ...caseDecision(c,group).flatMap(text=>[text,'']),
    ...c.steps.map((line,i)=>(i+1)+'. '+line),'','**'+(c.type==='open'?'Until decided':'Expected result')+'**  ',c.outcome,'','**'+(c.playable?'Recovery':'Next check')+'**  ',c.recovery,'')
   if(note.text?.trim())result.push('**Review notes**','',...note.text.trim().split('\n').map(t=>'> '+t.replace(/[<>&]/g,ch=>({'<':'&lt;','>':'&gt;','&':'&amp;'}[ch]))),'')
  }
 }
 return result.join('\n')
}
