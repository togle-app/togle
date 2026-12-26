import React,{useRef,useState} from 'react'
import {Btn,Field} from './ui'
import {entryLimit,sampleDictation,sampleTargets,vocabularyEdit} from './speech.js'

export function Vocabulary({local,save,group}){
 const terms=group==='names',rows=local[group]
 const [first,write]=useState(''),[value,update]=useState(''),[index,select]=useState(-1)
 const entry=useRef(null)
 const next=vocabularyEdit(local,group,first,value,index)
 const editing=index!==-1
 const reset=()=>{write('');update('');select(-1)}
 function edit(i){
  const row=rows[i]
  select(i);write(terms?row.word:row.phrase);update(terms?row.heardAs:row.text)
  entry.current.focus()
 }
 function apply(){
  if(!next.items)return
  save(group,next.items)
  reset()
 }
 return <details className="pref-more voice-editor">
 <summary>{terms?'Names and terms':'Snippets'} · {rows.length} / {entryLimit[group]}</summary>
 <div className="rows">
 <div className={terms?'row pair':'rows'}>
 <Field title={terms?'Spelling':'Spoken phrase'}><input ref={entry} value={first} placeholder={terms?'Togle':'my work email'} onChange={e=>write(e.target.value)}/></Field>
 {terms?<Field title="Heard as"><input placeholder="toggle (optional)" value={value} onChange={e=>update(e.target.value)}/></Field>:
 <Field title="Text to insert"><textarea aria-label="Text to insert" placeholder="alex@northstar.example" value={value} onChange={e=>update(e.target.value)}/></Field>}
 </div>
 {next.error&&(first.trim()&&(terms||value.trim())||rows.length>=entryLimit[group])&&<small role="alert">{!first.trim()?'Remove or edit an entry to make room.':next.error}</small>}
 <div className="row">
 <Btn kind="soft" disabled={!next.items} onClick={apply}>{editing?'Save changes':terms?'Add term':'Add snippet'}</Btn>
 {editing&&<Btn kind="text" onClick={reset}>Cancel</Btn>}
 </div></div>
 {rows.length>0&&<div className="voice-entries scroller">{rows.map((row,i)=>{
  const name=terms?row.word:row.phrase
  const note=terms?row.heardAs&&'Heard as “'+row.heardAs+'”':row.text
  return <div key={name} className="setting-row"><div className="grow"><b>{name}</b>{note&&<small>{note}</small>}</div>
   <Btn kind="text" label={'Edit '+name} disabled={editing} onClick={()=>edit(i)}>Edit</Btn>
   <Btn icon="smallX" label={'Remove '+name} disabled={editing} onClick={()=>save(group,rows.filter((_,j)=>i!==j))}/></div>
 })}</div>}
 </details>
}

// The example is only used while the dictionary is empty. It never changes
// the user's entries or contributes to the saved snippet count.
const example={names:[],snippets:[{phrase:'my work email',text:'alex@northstar.example'}]}
export function SpeechPreview({local,desktop,recent,keep}){
 const [draft,write]=useState(null),[target,select]=useState('field')
 const [last,show]=useState(null)
 const result=last?.fromRecent&&!recent.includes(last.text)?null:last
 const output=useRef(null)
 const dict=local.names.length||local.snippets.length?local:example
 const input=draft??(dict.snippets[0]?.phrase||dict.names[0]?.heardAs||dict.names[0]?.word)
 function preview(){
  const next=sampleDictation(dict,input,target)
  show(next)
  if(next.text&&local.keepRecent)keep(items=>[next.text,...items].slice(0,10))
 }
 return <details className="pref-more voice-editor">
 <summary>Try sample text</summary>
 <div className="rows">
 <small>Text only. The microphone, clipboard and other apps stay untouched.{dict===example?' Try “my work email” for a sample snippet.':''}</small>
 <Field title="Sample text"><textarea aria-label="Sample text" value={input} onChange={e=>{write(e.target.value);show(null)}}/></Field>
 <Field title="Sample destination"><select aria-label="Sample destination" value={target} onChange={e=>{select(e.target.value);show(null)}}>
 {Object.entries(sampleTargets).filter(([id])=>desktop||['field','changed','locked'].includes(id))
  .map(([id,name])=><option key={id} value={id}>{name}</option>)}</select></Field>
 <div className="row"><Btn kind="soft" disabled={!input.trim()} onClick={preview}>Preview text</Btn>
 {(draft!==null||result)&&<Btn kind="text" onClick={()=>{write(null);show(null);select('field')}}>Reset sample</Btn>}</div>
 {result&&<div role="status" className="rows voice-result">
 <small>{result.error||result.note}</small>
 {result.text&&<Field title={result.recover?'Ready to copy':'Preview result'}><textarea aria-label={result.recover?'Ready to copy':'Preview result'} readOnly ref={output} value={result.text}/></Field>}
 {result.recover&&<Btn kind="outline" onClick={()=>output.current.select()}>Select text</Btn>}</div>}
 {local.keepRecent&&recent.length>0&&<details className="voice-history"><summary>Recent samples · {recent.length}</summary>
 <div className="voice-entries scroller">{recent.map((text,i)=><div className="setting-row" key={i}>
 <small className="grow">{text}</small><Btn kind="text" label={'Select sample '+(i+1)} onClick={()=>{show({text,fromRecent:true,recover:true,note:'Previous sample. Review before copying.'})}}>View</Btn>
 </div>)}</div><Btn kind="text" onClick={()=>keep([])}>Clear samples</Btn></details>}
 </div></details>
}
