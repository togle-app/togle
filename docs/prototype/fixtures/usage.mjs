// Shared fictional usage for the laptop, phone and Geni's profile picker.
import { profiles } from './work.mjs'

const asOf=Date.now()
function reading(tokens,used,hours,rolling) {
  const limit=(label,usedPercent,h)=>({label,usedPercent,resetsAt:asOf+h*3600000})
  const limits=[limit('weekly',used,hours)]
  if (rolling) limits.push(limit('5h',rolling,2))
  return {readings:tokens?[tokens.toLocaleString('en-US')+' tokens · Last 7 days']:[],limits,
    measured:tokens?{kind:'tokens',period:'7d',total:tokens}:{kind:'unavailable',reason:'unsupported'}}
}
export const usage={
  [profiles.team.runner]:reading(38247000,43,86,26),
  [profiles.build.runner]:reading(9240187,81,51),
  [profiles.own.runner]:reading(0,64,70),
  [profiles.support.runner]:reading(265842,19,36),
  [profiles.releases.runner]:reading(2165280,37,109)
}

// Two computers can use the same CLI and project name. Reports belong to a
// device and a profile. The shared project filter grants no control of this Mac.
const {host,device,runner,agent,name}=profiles.office
const account=agent+' · '+name
const translations={
  key:'codex:translations',runner,title:'Review storefront translations',folder:'/Users/demo/storefront',
  agent:account,state:'working',updatedAt:asOf,line:'Checking the German checkout labels',
  canRead:true,mine:false,commandsRunning:false,canSend:false,pending:[]
}
export const office={
  device,name:host,role:'computer',online:true,canAct:false,phoneReports:true,desktopReports:true,
  agentUsage:true,tasks:[translations]
}
export const officeUsage={kind:'usage',agents:[{runner,name:account,usage:reading(1234567,32,51,8)}]}
export function officeReport(key) {
  if (key!==translations.key) throw Error('This sample session is unavailable.')
  return {kind:'session',task:key,usage:{readings:[],limits:[]},progress:translations.line,
    activity:[{id:1,at:asOf,kind:'you',text:'Review storefront translations before the release.'}]}
}
