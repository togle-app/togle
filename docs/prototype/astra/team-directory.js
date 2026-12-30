// The offline planner only suggests identities. A row is resolved against
// visible session IDs, and saveRoom rechecks those IDs before any work.
const noise=/[.,!?;:#@"“”()[\]]/g
const bare=w=>w.replace(/['’]s$/i,'')
const split=text=>text.normalize('NFKC').replace(noise,' ').trim().split(/\s+/).filter(Boolean).map(bare)
const norm=s=>split(s).join(' ').toLowerCase()
const acts=/^(?:(?:lead|review|implement|handle|build|own|test|coordinate)s?|will|should|fixes|writes|codes|develops|designs|advises|does|takes|runs|covers|maintains|manages|verifies|checks)$/
const does=/^(?:leads|reviews|implements|handles|builds|owns|tests|coordinates|will|should|fixes|writes|codes|develops|designs|advises|maintains|manages|verifies|audits|refactors|debugs|deploys|documents|drafts|prepares|researches)$/
// "Search takes two seconds" is about the product. "Nora takes the backend" is about Nora.
const covers=/^(?:does|takes|runs|covers|gets|makes|keeps|supports|helps|works|checks|updates|improves|ships|plans)$/
const area=/^(?:app|application|backend|back-end|frontend|front-end|ui|apis?|services?|server|design|copy|docs|documentation|database|data|tests?|testing|qa|implementation|code|release|deployment|infrastructure|website|rest)$/
const titleCase=s=>/^\p{Lu}/u.test(s||'')
const role=/^(?:(?:design |app |backend )?(?:reviewer|designer|developer|implementer|lead|engineer|tester)s?)$/
const joint=/^(?:and|or|&|\+|\/)$/
const clause=/(?:^|[.,;!?]|\band\b)\s*(?:and\s+)?([#@]?[\p{L}\p{N}][\p{L}\p{N}'& \-]{0,78}?)\s+(leads|reviews|implements|handles|owns|coordinates|tests|builds)\b/giu
const common=new Set(`create please start ask fix implement review build have make let add form work improve check ship plan assign tell my new use i the a an with and for on team
 by project can set give from split this discuss prepare it that these those they we you he she our your its what when where who which how why if then also only not no yes all both each every one two
 everyone everybody everything nobody nothing someone somebody something keep send open close move show hide run test write design lead leave stop don't do to in at as is are be
 users customers people visitors clients guests errors messages results changes
 inbox calendar today tasks devices teams settings geni togle search login checkout onboarding dashboard terminal chat phone desktop mobile computer pc remote sessions session
 app application backend frontend server service services api ui ux qa ci cd cli sdk mcp csv pdf html css sql sso pr url faq ai
 monday tuesday wednesday thursday friday saturday sunday january february march april may june july august september october november december
 windows mac macos ios iphone ipad android linux chrome safari firefox edge github gitlab gmail google outlook microsoft apple slack notion figma jira stripe paypal
 codex claude gemini grok antigravity react node python rust typescript javascript postgres sqlite redis english german`.split(/\s+/))
// Sentence breaks stay visible. "Improve Togle. Lead: Nora" does not contain "Togle lead".
function read(text){
 const words=[],at=[],gap=[],owns=[]
 let last='.'
 for(const m of text.matchAll(/([^\s.,!?;:#@"“”()[\]]+)|([.!?;]+(?=\s|$)|\n)|([,:])/gu)){
  if(m[1]){
   words.push(bare(m[1]));at.push(m.index);gap.push(last);owns.push(/['’]s$/i.test(m[1]));last=''
  }else last=m[2]||last==='.'?'.':m[3]
 }
 return {words,at,gap,owns}
}
export function namedMembers(prompt,directory,eligible,project,previous){
 const text=prompt.normalize('NFKC').replace(/(\p{L})\/(?=\p{Lu})/gu,'$1 / ')
 const {words,at,gap,owns}=read(text),tokens=words.map(s=>s.toLowerCase())
 const prev=i=>gap[i]==='.'?'':tokens[i-1]||''
 const next=i=>gap[i]==='.'?'':tokens[i]||''
 const projects=new Set([project,...directory.map(x=>x.project)].map(p=>norm(p||'')).filter(Boolean))
 const spans=[],maybe=[]
 function mark(i,n,entry,explicit=false,full=false){
  const end=i+n
  for(let k=i+1;k<end;k++)if(gap[k]==='.')return
  const name=words.slice(i,end).join(' '),key=name.toLowerCase()
  if(!explicit&&(key===norm(project||'')||!full&&projects.has(key))&&!does.test(next(end))){
   // A session can share the project's name. Its place in the sentence decides.
   if(!full||!titleCase(name))return
   if(!/^(?:have|let|ask|with|by|use|between|invite|tell)$/.test(prev(i))){maybe.push([i,n,entry]);return}
  }
  if(!explicit&&role.test(key)&&/^(?:a|an|one|two|the)$/.test(prev(i)))return
  const found=spans.find(h=>h.at===i&&h.end===end)
  if(found){if(entry&&!found.sessions.includes(entry))found.sessions.push(entry);return}
  spans.push({at:i,end,name,key,sessions:entry?[entry]:[]})
 }
 const beside=(i,end)=>spans.some(h=>h.end===i&&gap[i]===','||h.end===i-1&&joint.test(prev(i))||
  h.at===end&&gap[end]===','||h.at===end+1&&joint.test(next(end)))
 for(const x of directory){
  if(previous?.members.includes(x.id))continue
  const labels=new Set([x.title,...(x.teamAliases||[])].map(norm).filter(Boolean))
  const title=split(x.title)
  for(let i=0;i<tokens.length;i++){
   const explicit=['#','@'].some(prefix=>text.toLowerCase().includes(prefix+tokens[i]))
   for(const key of labels){
    const n=key.split(' ').length
    if(tokens.slice(i,i+n).join(' ')===key)mark(i,n,x,explicit,true)
   }
   // A generic noun in "the delivery of the checkout" is not a name.
   if(title.length<2)continue
   for(let start=0;start<title.length;start++){
    let n=0
    while(start+n<title.length&&title[start+n].toLowerCase()===tokens[i+n])n++
    if(!n||tokens[i]==='-'||tokens[i]==='&')continue
    const candidate=tokens.slice(i,i+n).join(' ')
    const distinctive=!/^(?:design|market|open|release|screen|continue|delivery|work|review|check|tests?)$/.test(candidate)
    if(!explicit&&!distinctive&&!titleCase(words[i]))continue
    if(!explicit&&!acts.test(next(i+n))&&!(titleCase(words[i])&&(n>1||distinctive||
      /^(?:and|with|by|ask|have|between)$/.test(prev(i)))))continue
    if(!explicit&&role.test(candidate)&&!acts.test(next(i+n)))continue
    mark(i,n,x,explicit)
   }
  }
 }
 for(const [i,n,x] of maybe)if(beside(i,i+n)||next(i+n)==='for'||/^(?:lead|leads)$/.test(next(i+n)))
  spans.push({at:i,end:i+n,name:words.slice(i,i+n).join(' '),key:tokens.slice(i,i+n).join(' '),sessions:[x]})
 for(const match of text.matchAll(clause)){
  const name=match[1].trim(),keys=split(name)
  if(!keys.length||keys.length>6||/^(?:the|a|an|create|build|have|ask|make|add|with|use|and|review|plan|run)\b/i.test(name))continue
  if(!titleCase(keys[0])&&keys.length>1||common.has(keys[0].toLowerCase()))continue
  const from=match.index+match[0].indexOf(match[1])
  const index=at.findIndex(p=>p>=from)
  if(!spans.some(h=>h.at>=index&&h.end===index+keys.length))mark(index,keys.length,null)
 }
 // Account for every other name. A person who gets work needs a choice. Any
 // other capitalized word is listed, so nothing in the request disappears.
 const inside=i=>spans.some(h=>h.at<=i&&i<h.end)
 const unknown=i=>titleCase(words[i])&&!inside(i)&&!common.has(tokens[i])&&!projects.has(tokens[i])&&
  !role.test(tokens[i])&&!area.test(tokens[i])&&!/\d/.test(words[i])
 const sentence=i=>{
  let from=i,to=i+1
  while(from&&gap[from]!=='.')from--
  while(to<tokens.length&&gap[to]!=='.')to++
  return [from,to]
 }
 const unused=[]
 for(let i=0;i<tokens.length;i++){
  if(gap[i]&&!titleCase(words[i])&&!inside(i)&&!common.has(tokens[i])&&/^(?:fixes|writes|codes|develops|designs|advises)$/.test(next(i+1))){mark(i,1,null);continue}
  if(!unknown(i))continue
  let end=i+1
  while(end<tokens.length&&!gap[end]&&unknown(end))end++
  const [from,to]=sentence(i),after=next(end),before=prev(i)
  const areaSoon=n=>tokens.slice(end+1,Math.min(to,end+1+n)).some(t=>area.test(t))
  const assigned=does.test(after)||covers.test(after)&&areaSoon(5)||after==='for'&&areaSoon(2)||
   owns[end-1]&&/^(?:job|work|part|task|role|area|side)s?$/.test(after)||
   gap[end]===':'&&(area.test(after)||role.test(after))||
   gap[i]&&gap[end]===','&&/^(?:please|you|can|could|do|fix|write|build|take|handle|review|test|lead|implement|own|design|check|run)$/.test(after)
  const asked=!gap[i]&&(/^(?:with|ask|have|add|between|let|invite|tell|give|assign|involve|include)$/.test(before)||role.test(before)||
   before==='by'&&/(?:ed|led|built|done|written|run)$/.test(tokens[i-2])||
   before==='to'&&tokens.slice(from,i).some(t=>/^(?:assign|give|hand|leave|delegate|goes|go|belongs|pass)$/.test(t))||
   before==='for'&&/^(?:is|are|stays)$/.test(tokens[i-2])&&tokens.slice(from,i).some(t=>area.test(t)))||
   gap[i]===':'&&(area.test(tokens[i-1])||role.test(tokens[i-1]))
  const listed=beside(i,end)&&(gap[i]||joint.test(before)||/^(?:with|by|ask|have|let|use|between|to|for|from|tell)$/.test(before))
  const name=words.slice(i,end).join(' ')
  if(assigned||asked||listed||text.includes('@'+words[i])||text.includes('#'+words[i]))mark(i,end-i,null)
  else if((!/[.:]/.test(gap[i])||owns[end-1]||/s$/.test(after)||joint.test(after)&&unknown(end+1))&&
   !/^(?:called|named)$/.test(before)&&!unused.includes(name))unused.push(name)
  i=end-1
 }
 const hits=[],unresolved=[],excluded=[]
 const kept=spans.sort((a,b)=>a.at-b.at||b.end-a.end)
  .filter(h=>!spans.some(full=>full.at<=h.at&&full.end>=h.end&&full.end-full.at>h.end-h.at))
 const left=[]
 for(const h of kept){
  const a=prev(h.at),b=gap[h.at-1]==='.'?'':tokens[h.at-2]
  // "Use Opensource, not Stu" must never add Stu.
  const out=/^(?:not|without|except|excluding|omit|exclude)$/.test(a)||a==='out'&&/^leav/.test(b||'')||a==='of'&&b==='instead'||
   /^leav/.test(a)&&next(h.end)==='out'||/^(?:include|use|add|ask|involve|with|invite)$/.test(a)&&/^(?:not|don['’]t|never)$/.test(b||'')||
   /^(?:and|or)$/.test(a)&&left.some(x=>x.end===h.at-1)&&!acts.test(next(h.end))
  if(out){left.push(h);excluded.push({name:h.name,ids:h.sessions.map(x=>x.id)});continue}
  const active=h.sessions.filter(x=>!x.archived)
  const x=active.length===1&&eligible.find(a=>a.id===active[0].id)
  if(x)hits.push({x,label:h.key,at:h.at})
  else if(!unresolved.some(u=>u.key===h.key)){
   const reason=active.length>1?'Two or more sessions have the same name.':active.length?'Unavailable':
    h.sessions.length?'Archived':'No matching session'
   const near=tokens.slice(h.end,Math.min(sentence(h.at)[1],...kept.filter(o=>o.at>=h.end).map(o=>o.at)))
   unresolved.push({key:h.key,name:h.name,reason,ids:h.sessions.map(x=>x.id),verb:next(h.end)==='will'?tokens[h.end+1]:next(h.end),
    area:near.find(t=>area.test(t))||(gap[h.at]===':'||/^(?:to|for|by)$/.test(a)?tokens.slice(sentence(h.at)[0],h.at).findLast(t=>area.test(t)):undefined)})
  }
 }
 return {hits,unresolved,unused,excluded:excluded.filter(x=>!hits.some(h=>x.ids.includes(h.x.id)))}
}
