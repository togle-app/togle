import {checkable,mailProof,proofStamp,replyBasis} from './work-evidence.js'
import {inboxItems} from './mcp.js'
// Keep the evidence behind generated text when the editor changes, closes or reopens.
// A refresh is explicit. Do not replace a user's changes in the background.
import {findThread,logThread,threadRef} from './mcp.js'
export function setReplyDraft(s,id,text,version,base){
 if(text.trim()&&!s.drafts[id]?.trim()){
  const ref=threadRef(s,'inbox',id)
  if(findThread(s,ref)||version!=null)logThread(s,ref,'draft','Reply draft started')
 }
 if(checkable({id})){
  const m=inboxItems(s).find(item=>item.id===id)
  if(!text.trim()||!s.drafts[id]){
   delete s.draftEvidence?.[id]
   if(id==='csv')delete s.stagingRequest
  }
  if(m&&text.trim()&&!s.drafts[id]?.trim()){
   if(id==='csv')delete s.stagingRequest
   ;(s.draftEvidence??={})[id]=replyBasis(s,m,'desk')
  }
  if(!text.trim()||s.drafts[id]!==text)delete s.keptWording?.[id]
 }
 s.drafts[id]=text
 if(id!=='ship')return
 if(!text.trim()||version===null){
  delete s.release.draftVersion
  delete s.release.draftBase
 }else if(version!=null){
  s.release.draftVersion=version
  s.release.draftBase=base??text.split('\n\n')[1]
 }
}

// Undo must restore the original evidence, even after a source update.
export function restoreReplyDraft(s,id,previous){
 const text=previous.drafts[id]||''
 setReplyDraft(s,id,text,previous.release.draftVersion??null,previous.release.draftBase)
 if(previous.draftEvidence?.[id])(s.draftEvidence??={})[id]=previous.draftEvidence[id]
 else if(previous.viewer!=='phone')delete s.draftEvidence?.[id]
 if(previous.keptWording?.[id])(s.keptWording??={})[id]=true
 else delete s.keptWording?.[id]
 if(id==='csv'&&previous.viewer!=='phone'){
  if(previous.stagingRequest)s.stagingRequest=previous.stagingRequest
  else delete s.stagingRequest
 }
}

// Change only the exact passage from the earlier check. An edited or
// ambiguous passage needs an explicit choice before anything is replaced.
export function compareCheckedReply(s,m,device){
 const proof=mailProof(s,m,device),draft=s.drafts[m.id]
 if(!proof||!draft||device!=='desk')return null
 const task=s.tasks.find(t=>t.account===m.account&&t.link===m.id)
 const old=task?.earlierProofs?.findLast(p=>p.draft&&draft.includes(p.draft))
 const exact=!!old&&draft.indexOf(old.draft)===draft.lastIndexOf(old.draft)
 return {draft,exact,text:exact?draft.replace(old.draft,()=>proof.draft):proof.draft,
  stamp:proofStamp(s,m,device),previous:s.draftEvidence?.[m.id]}
}
export function reconcileReply(s,id,choice,preview){
 const m=inboxItems(s).find(row=>row.id===id)
 const current=m&&compareCheckedReply(s,m,'desk')
 if(!current||!preview||!['keep','refresh'].includes(choice)||
   current.stamp!==preview.stamp||current.previous!==preview.previous||
   current.text!==preview.text||current.draft!==preview.draft)return false
 if(choice==='refresh')setReplyDraft(s,id,current.text)
 else (s.keptWording??={})[id]=true
 ;(s.draftEvidence??={})[id]=current.stamp
 return true
}

// Update the generated paragraph only if it still appears exactly once.
// Edited paragraphs require an explicit preview of the full replacement.
export function refreshReply(s,check,text){
 const before=s.release.draftBase
 const after=check.reply.split('\n\n')[1]
 const exact=!!before&&text.includes(before)&&text.indexOf(before)===text.lastIndexOf(before)
 return {text:exact?text.replace(before,after):check.reply,exact}
}

export function outdatedDraft(s,check,text){
 if(!check||!text?.trim())return false
 const version=s.release.draftVersion
 return version!=null&&version!==check.version||
  check.complete&&[s.release.total-1+' of '+s.release.total,s.release.total-1+'/'+s.release.total].some(v=>text.includes(v))
}

export function replyGate(s,check,text,versionAtReview,confirmed){
 const linked=s.release.draftVersion!=null
 const changed=versionAtReview!==s.release.version
 const offline=linked&&(!check?.online||check.fixing||!!check.stopped)
 const outdated=outdatedDraft(s,check,text)
 return {changed,offline,outdated,blocked:changed||offline||outdated&&!confirmed}
}
