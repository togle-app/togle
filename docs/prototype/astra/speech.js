// Text-only rehearsal of native/session/src/voice/words.rs. Never capture
// speech, ask a provider, inspect another field or write to the clipboard.
export const entryLimit={names:100,snippets:50}
const phrase=s=>s.normalize('NFC').trim().replace(/\s+/gu,' ')
const key=s=>phrase(s).toLowerCase()
const valid=s=>[...s].length<=80&&/[\p{L}\p{N}]/u.test(s)&&!/\p{Cc}/u.test(s)
const aliases=(group,item)=>group==='names'?[item.word,item.heardAs].filter(Boolean):[item.phrase]

export function vocabularyEdit(local,group,first,value,index=-1){
 const terms=group==='names',rows=local[group]
 if(!['names','snippets'].includes(group)||!Number.isInteger(index)||index< -1||index>=rows.length)
  return {error:'Reopen this entry to edit it.'}
 if(!valid(first)||terms&&value.trim()&&!valid(value))return {error:'Use a word or phrase of up to 80 characters.'}
 if(!terms&&(!value.trim()||[...value].length>4000||/\p{Cc}/u.test(value.replace(/[\r\n\t]/g,''))))
  return {error:'Enter the text to insert, up to 4,000 characters.'}
 const item=terms?{word:phrase(first),heardAs:phrase(value)}:{phrase:phrase(first),text:value}
 const keys=aliases(group,item).map(key)
 for(const id of ['names','snippets']){
  if(local[id].some((row,i)=>(id!==group||index!==i)&&aliases(id,row).some(p=>keys.includes(key(p)))))
   return {error:'That word or phrase already exists. Edit its entry to change it.'}
 }
 if(index===-1&&rows.length>=entryLimit[group])return {error:terms?'You can save up to 100 terms.':'You can save up to 50 snippets.'}
 const items=rows.slice()
 items[index===-1?rows.length:index]=item
 return {items}
}

// Match the longest whole phrase first. Whitespace can vary. A snippet is
// inserted literally in one pass, even when it contains another trigger.
function expand(local,raw){
 const alone=key(raw.replace(/^[\s.,!?;:]+|[\s.,!?;:]+$/gu,''))
 const snippet=local.snippets.find(row=>key(row.phrase)===alone)
 if(snippet)return snippet.text
 const rules=new Map()
 for(const row of local.names)for(const p of aliases('names',row))rules.set(key(p),row.word)
 for(const row of local.snippets)rules.set(key(row.phrase),row.text)
 if(!rules.size)return raw
 const pattern=[...rules.keys()].sort((a,b)=>b.length-a.length)
  .map(p=>p.replace(/[.*+?^$()|[\]{}\\]/g,'\\$&').replaceAll(' ','\\s+')).join('|')
 const word='[\\p{L}\\p{N}\\p{M}_]'
 const matcher=new RegExp('(?<!'+word+')(?:'+pattern+')(?!'+word+')','giu')
 const source=raw.normalize('NFC')
 let text='',start=0
 for(const match of source.matchAll(matcher)){
  text+=source.slice(start,match.index)+(rules.get(key(match[0]))??match[0])
  if(text.length>32000)return null
  start=match.index+match[0].length
 }
 return text+source.slice(start)
}

export const sampleTargets={
 field:'Text field',changed:'Cursor or text changed',locked:'Password or locked field',
 terminal:'Windows terminal',admin:'Administrator window',clipboard:'Clipboard unavailable',
 uncertain:'Result unverified',outside:'Outside Togle on Mac or Linux'
}
export function sampleDictation(local,raw,target){
 if(!raw.trim())return {error:'Enter sample text.'}
 if(!Object.hasOwn(sampleTargets,target))return {error:'Choose a sample destination.'}
 if(target==='locked')return {error:'Nothing inserted. Password, read-only and disabled fields are protected.'}
 const text=[...raw].length<=16000?expand(local,raw):null
 if(!text||[...text].length>16000)return {error:'One dictation can hold up to 16,000 characters. Shorten the text or a snippet.'}
 switch(target){
  case 'changed':return {text,recover:true,note:'Nothing inserted. The cursor, selection or text changed. Check the field before copying.'}
  case 'outside':return {text,recover:true,note:'Nothing inserted. On macOS and Linux, dictation works inside Togle.'}
  case 'terminal':return {text:text.replace(/[\r\n\t]+/gu,' '),note:'One line only. Togle never presses Enter.'}
  case 'admin':return {text,recover:true,note:'Windows blocks typing here. In the app you paste the words yourself.'}
  case 'clipboard':return /[\r\n]/u.test(text)?
   {text,recover:true,note:'Nothing inserted. The clipboard could not be saved. Copy this longer text yourself.'}:
   {text,note:'The clipboard could not be saved. Togle would type this single line instead.'}
  case 'uncertain':return {text,recover:true,note:'Insertion unconfirmed. Check the original field first. Togle never retries automatically.'}
  default:return {text,note:'The original field and selection are unchanged. Here is what would appear.'}
 }
}
