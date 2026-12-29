import React from 'react'
import {Btn,useDesk} from './ui'
import {canReadRecap,canLinkRecap,linkRecap} from './goals.js'
import {releaseState} from './attention.js'
import {stagingStamp} from './release-report.js'
import {setReplyDraft} from './release-drafts.js'
import {inboxItems,inspect,writeReview} from './mcp.js'
import {sourceId} from './work-evidence.js'

export function StagingRequest({id}){
 const {s,device,go,show,notify,change}=useDesk()
 const recap=s.recaps[id],check=releaseState(s,device)
 if(device!=='desk'||!check||!canReadRecap(s,device,id))return null
 if(recap.requested)return <small>Recheck requested from Leo. The staging result is still separate.</small>
 const stamp=stagingStamp(s,id)
 const thread=inboxItems(s).find(m=>m.id==='csv'&&m.who==='leo'&&m.account==='work')
 if(!stamp||!thread||!s.release.meetings.includes(id)&&!canLinkRecap(s,device,id))return null
 const review=writeReview(s,device,'work','mail','csv')
 const draft=s.drafts.csv
 if(!review&&!draft)return null
 function open(){
  if(draft){
   go('inbox','csv')
   notify('Leo’s thread already has a draft. Your text is unchanged.')
   return
  }
  const text='Leo, could you recheck the New York CSV date on staging for build '+s.release.revision+' this afternoon? Please let me know the date you see and the build you tested.'
  if(!change(d=>{
   if(!review||review!==writeReview(d,device,'work','mail','csv')||d.drafts.csv||
      stamp!==stagingStamp(d,id)||!canReadRecap(d,device,id)||!releaseState(d,device)||
      !d.release.meetings.includes(id)&&!linkRecap(d,device,id))return false
   setReplyDraft(d,'csv',text)
   d.stagingRequest={id,stamp,destination:sourceId(thread),calendar:inspect(d,'work','cal').version}
   return true
  }))return notify('The release or draft changed. Review the latest update first.')
  show('send',{mailId:'csv',account:'work',text})
 }
 return <Btn kind="soft" icon="reply" onClick={open}>{draft?'Open Leo’s draft':'Review request to Leo'}</Btn>
}
