import {mailProof,proofStamp} from './work-evidence.js'
import {inboxItems} from './mcp.js'
// Keep the evidence behind generated text when the editor changes, closes or reopens.
// A refresh is explicit. Do not replace a user's changes in the background.
import {findThread,logThread,threadRef} from './mcp.js'
export function setReplyDraft(s,id,text,version,base){
 if(text.trim()&&!s.drafts[id]?.trim()){
  const ref=threadRef(s,'inbox',id)
  if(findThread(s,ref)||version!=null)logThread(s,ref,'draft','Reply draft started')
 }
 if(['csv','bug-218'].includes(id)){
  const m=inboxItems(s).find(item=>item.id===id)
  if(!text.trim()||!s.drafts[id]){
   delete s.draftEvidence?.[id]
   if(id==='csv')delete s.stagingRequest
  }
  if(m&&text&&mailProof(s,m)?.draft===text){
   if(id==='csv')delete s.stagingRequest
   ;(s.draftEvidence??={})[id]=proofStamp(s,m,'desk')
  }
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
 if(id==='csv'&&previous.viewer!=='phone'){
  if(previous.stagingRequest)s.stagingRequest=previous.stagingRequest
  else delete s.stagingRequest
 }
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
