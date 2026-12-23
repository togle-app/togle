import { createContext } from 'react'
import { profileEntries } from './work.mjs'
import { office, officeReport, officeUsage, usage } from './usage.mjs'

export const SafeAreaInsetsContext=createContext(null)
export const config={ relay:'preview' }
export const canShowTerminals=()=>true
export const PairingScanner=()=>null
export const tokenFor=async()=>''
const stored=new Map()
export const deviceStore=()=>({
  read:async key=>stored.get(key) ?? null,
  write:async (key,value)=>stored.set(key,value),
  remove:async key=>stored.delete(key)
})
const preview=window.parent.preview

export function createPhoneClient({onChange}) {
  const host={device:'work',name:'Work laptop',role:'desktop',canAct:true,chatReplies:true,
    online:true, phoneReports:true, agentUsage:true, geni:{allowed:true,enabled:true}}
  let tasks,paired
  function update() {
    const {tasks:next,twoDevices}=preview.get()
    if (tasks===next && paired===twoDevices) return
    tasks=next
    paired=twoDevices
    const devices=[{...host,tasks}]
    if (paired) devices.push({...office,role:'desktop'})
    onChange({standing:'member', link:'member',connection:'on',devices,
      canPairDevices:false,needsInvitation:false})
  }
  const ready=Promise.resolve().then(update)
  const close=preview.subscribe(update)
  return {
    ready,close,
    async readReport(device,query) {
      if (paired && device===office.device) return query.task ? officeReport(query.task) : officeUsage
      const task=tasks?.find(row=>row.key===query.task)
      if (!task) return {kind:'usage',agents:profileEntries(preview.get()).filter(([,p])=>p.device==='work').map(([,p])=>({
        runner:p.runner,name:p.agent+' · '+p.name,usage:usage[p.runner]
      }))}
      return {kind:'session',task:task.key,usage:{readings:[],limits:[]},activity:task.activity?.length?task.activity:[
        {id:1,at:task.updatedAt,kind:'you',text:task.title},
        {id:2,at:task.updatedAt,kind:'agent',text:task.line}
      ]}
    },
    async chat(device,key,action){return preview.actOnSample(key,action)},
    async answer(device,key,id,index){await preview.answerSample(key,id,index)},
    async reply(){return {ok:true}}
  }
}
