// Match native/session/src/quote.rs. JavaScript lengths and textarea.maxLength
// count UTF-16 units. The excerpt never uses the reply's character allowance.
export const taskTextLimit=4000
export const taskQuoteLimit=500

export function taskMessageText(task,source){
 if(source==='answer'&&task?.answer)return [task.answer,...(task.result||[]).map(line=>'- '+line)].join('\n')
 const row=Number.isSafeInteger(source)&&source>=0&&task?.log?.[source]
 return row?.by==='agent'&&typeof row.text==='string'?row.text:''
}

// Only the labels of Markdown links belong in a quote. Skip the entire
// destination, including nested parentheses or an optional link title.
function labelsOnly(text){
 let out=''
 for(let i=0;i<text.length;i++){
  if(text[i]==='!'&&text[i+1]==='[')continue
  if(text[i]!==']'||!['(','['].includes(text[i+1])){out+=text[i];continue}
  const open=text[++i],close=open==='('?')':']'
  let depth=1
  while(depth&&i+1<text.length){
   const c=text[++i]
   if(c==='\\'){i++;continue}
   if(c===open)depth++
   if(c===close)depth--
  }
  const before=out.lastIndexOf('[')
  if(before>=0)out=out.slice(0,before)+out.slice(before+1)
 }
 return out
}
export function taskExcerpt(markdown){
 if(!markdown)return ''
 const plain=labelsOnly(markdown
  .replace(/\x1b(?:\[[^@-~]*[@-~]?|[\]P^_][\s\S]*?(?:\x07|\x1b\\|$))?/g,'')
  .replace(/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f\u200b-\u200f\u202a-\u202e\u2060-\u2064\u2066-\u2069\ufeff]/g,'')
  .replace(/^\s{0,3}\[[^\]\n]+\]:[^\n]*/gm,'')
  .replace(/<\/?[a-z][a-z0-9-]*(?:\s+[^>]*)?>/gi,''))
  .replace(/^\s{0,3}(?:[-*+>]|#{1,6})\s+/gm,'')
  .replace(/(\*\*|__|~~|\x60+|\*)([^\n]+?)\1/g,'$2')
  .replace(/[“”]/g,'"').replace(/\s+/g,' ').trim()
 if(plain.length<=taskQuoteLimit)return plain
 return plain.slice(0,taskQuoteLimit-1).replace(/[\ud800-\udbff]$/,'').trimEnd()+'…'
}
export function taskQuote(task,source){
 if(!task?.agent||task.commandReview?.state==='pending'||source==='answer'&&task.choices?.length)return null
 const text=taskExcerpt(taskMessageText(task,source))
 return text?{taskId:task.id,groupId:task.agent,source,text}:null
}
export function validTaskQuote(task,quote){
 if(!quote||typeof quote!=='object'||Object.keys(quote).length!==4)return false
 const expected=taskQuote(task,quote.source)
 return !!expected&&expected.taskId===quote.taskId&&expected.groupId===quote.groupId&&expected.text===quote.text
}
