// A saved review is a clean instance of the same offline design. Keep its
// immutable assets and case annotations only. Never serialize a live workspace.
import {cases,reviewName} from './cases.js'
import {staticCases} from './static-cases.mjs'

const allowed=new Set(cases.map(c=>c.id))
export function reviewRecord(notes,selected){
 const entries={}
 for(const id of allowed){
  const item=notes?.[id]
  if(!item||typeof item!=='object')continue
  const text=typeof item.text==='string'?item.text.slice(0,3000):''
  const status=Object.hasOwn(reviewName,item.status)?item.status:'pending'
  if(text.trim()||status!=='pending')entries[id]={text,status}
 }
 return {selected:allowed.has(selected)?selected:'',entries}
}
export function embeddedReview(data){
 try{
  if(!data)return null
  const parsed=JSON.parse(decodeURIComponent(data))
  return reviewRecord(parsed.entries,parsed.selected)
 }catch{return null}
}
export function reviewHTML(doc,notes,id){
 const record=reviewRecord(notes,id)
 const data=encodeURIComponent(JSON.stringify(record))
 const head=Array.from(doc.head.querySelectorAll('meta[charset],meta[name=viewport],meta[name=color-scheme],meta[http-equiv="Content-Security-Policy"],link[rel=icon],style'))
  .map(el=>el.outerHTML).join('')
 const program=doc.querySelector('body > script').outerHTML
 const notices=Array.from(doc.body.childNodes).find(n=>n.nodeType===8&&n.data.includes('react-dom'))?.data||''
 return '<!doctype html>\n<html lang="en"><head>'+head+'<title>Togle Astra · Review copy</title>'+
  '<meta name="astra-review" content="'+data+'"></head><body><div id="app"></div>'+
  '<noscript>'+staticCases(record.entries)+'</noscript>'+program+'\n<!--'+notices+'--></body></html>\n'
}
