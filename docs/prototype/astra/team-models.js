// Scripted provider responses in the offline design. A real host would
// discover model IDs, effort options and effective values for each profile.
export const presets={auto:'Automatic',fast:'Faster',balanced:'Balanced',deep:'Thorough'}
const samples={
 'Claude Code':{Sonnet:['low','medium','high'],Opus:['medium','high','max']},
 Codex:{'GPT-5.4 mini':['low','medium','high'],'GPT-5.4':['low','medium','high','xhigh']}
}
const agent=x=>x?.tabs?.find(t=>t.profile)
export const modelChoices=x=>x?.modelChoices??samples[agent(x)?.type||x?.tool]??{}
export const defaultModel={mode:'inherit'}
const useCurrent={mode:'current',model:'Session default',effort:''}
const has=(obj,key)=>typeof key==='string'&&Object.hasOwn(obj,key)
export function modelFor(spec,k,x){
 const pref=spec.models?.[k]??defaultModel
 const preset=spec.preset??'auto'
 if(!has(presets,preset))return null
 const options=modelChoices(x),keys=Object.keys(options)
 if(pref.mode==='current')return {...useCurrent}
 if(pref.mode==='manual'){
  if(!has(options,pref.model)||!options[pref.model].includes(pref.effort))return null
  return {mode:'manual',model:pref.model,effort:pref.effort}
 }
 const mode=pref.mode==='inherit'?preset:pref.mode
 if(!has(presets,mode))return null
 if(!keys.length)return mode==='auto'||pref.mode==='inherit'?{...useCurrent}:null
 const critical=/lead|review|security|architect/i.test(spec.roles?.[k])||Number(spec.levels?.[k])===0
 const strategy=mode==='auto'?critical?'deep':'balanced':mode
 const model=strategy==='deep'?keys.at(-1):strategy==='fast'?keys[0]:keys[Math.floor((keys.length-1)/2)]
 const efforts=options[model]
 if(!efforts?.length)return null
 const requested={deep:'high',balanced:'medium',fast:'low'}[strategy]
 return {mode,model,effort:efforts.includes(requested)?requested:efforts[0]}
}
export const settingLabel=m=>m?[m.model,m.effort].filter(Boolean).join(' · '):'Choose another model or effort'
export function modelPlan(spec,find){
 const resolved={}
 for(const k of spec.members){
  const setting=modelFor(spec,k,find(k))
  if(!setting)return null
  resolved[k]=setting
 }
 return resolved
}
export const sameSetting=(a,b)=>!!a&&!!b&&a.model===b.model&&a.effort===b.effort
export function uniqueTeamName(s,base){
 let i=1,name=base
 while(s.rooms?.some(r=>r.name.toLowerCase()===name.toLowerCase()))name=base.slice(0,55)+' '+(++i)
 return name
}
