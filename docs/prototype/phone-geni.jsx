import { useEffect,useState } from 'react'
import { GeniClient } from '@shared/geni-client'
import { GeniMark } from '@mobile/geni/Common'
import { Chat, usePreview } from './Chat'
import { connected, dispatch, pendingNotices } from './fixtures/geni'
export { PhoneWork } from '@mobile/geni/GeniTab'

export function GeniTab({active,onLink,onStatus,agents,todo,devices}) {
  const [client]=useState(()=>new GeniClient(dispatch))
  const state=usePreview()
  useEffect(()=>{
    onLink({client,device:'work',open:agents})
    return ()=>client.dispose()
  },[client])
  useEffect(()=>{
    void client.refresh()
    const unread=state.accountCase ? [] : pendingNotices(state.tasks).filter(row=>!state.readNotices?.includes(row.id))
    onStatus(connected(state.connection)?'online':'offline',unread.length)
  },[state,client])
  const navigate=(page,id)=>window.parent.preview.phone.navigate(page,id)
  const work=devices.find(device=>device.device==='work')
  return <Chat open={active} phone tasks={work?.canAct ? work.tasks : undefined} navigate={navigate} mark={<GeniMark status="online"/>}/>
}
