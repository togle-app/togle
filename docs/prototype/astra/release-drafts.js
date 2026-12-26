// Keep the evidence behind generated text when the editor changes, closes or reopens.
// A refresh is explicit. Do not replace a user's changes in the background.
import {findThread,logThread,threadRef} from './mcp.js'
export function setReplyDraft(s,id,text,version,base){
 if(text.trim()&&!s.drafts[id]?.trim()){
  const ref=threadRef(s,'inbox',id)
  if(findThread(s,ref)||version!=null)logThread(s,ref,'draft','Reply draft started')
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
