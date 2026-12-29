// A readable archive inside the same file for reviewers with scripts disabled.
// Use the exact same decisions and steps as the interactive reader.
import {areas,cases,caseDecision,kindName,deviceName,reviewName} from './cases.js'
import {decisionHTML} from './design-decisions.js'

const escape=text=>text.replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;')
export function staticCases(notes={}){
 const result=['<main class="static-reader scroller"><div><h1>Togle Astra · Product decisions and cases</h1>',
  '<p>'+cases.length+' cases across '+areas.length+' areas. Enable JavaScript to try the sample workspaces, filter cases and export your review.</p>',decisionHTML(cases)]
 for(const group of areas){
  result.push('<section><h2>'+escape(group.title)+'</h2>',
   '<p><strong>'+escape(group.rule)+'</strong></p><p>'+escape(group.reason)+'</p>',
   '<small>'+escape(group.basis)+' · '+escape(group.source)+'</small>')
  for(const c of cases.filter(item=>item.area===group.key)){
   result.push('<details id="record-'+c.id+'"><summary>'+c.code+' · '+escape(c.title)+'</summary>',
    '<small>'+escape(kindName[c.type])+' · #cases/'+c.id+(c.playable?' · '+deviceName[c.layout]+' · #try/'+c.id:'')+'</small>',
    '<p>'+escape(c.given)+'</p>',...caseDecision(c,group).map(text=>'<p>'+escape(text)+'</p>'),
    '<ol>',...c.steps.map(step=>'<li>'+escape(step)+'</li>'),'</ol>',
    '<h3>'+(c.type==='open'?'Until decided':'Expected result')+'</h3><p>'+escape(c.outcome)+'</p>',
    '<h3>'+(c.playable?'Recovery':'Next check')+'</h3><p>'+escape(c.recovery)+'</p>')
   const note=notes[c.id]
   if(note)result.push('<h3>Review · '+reviewName[note.status]+'</h3><p class="static-note">'+escape(note.text)+'</p>')
   result.push('</details>')
  }
  result.push('</section>')
 }
 return result.join('\n')+'</div></main>'
}
