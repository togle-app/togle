import React from 'react'
import {presets,modelChoices,modelFor,defaultModel,settingLabel} from './team-models.js'
import {agentPane} from './model.js'
import {checkMeter} from './task-checks.js'
import {useDesk} from './ui'

export function TeamPreset({value,choose}){
 return <label className="model-preset">Model & effort
  <select aria-label="Team model and effort" value={value} onChange={e=>choose(e.target.value)}>
   {Object.entries(presets).map(([id,name])=><option value={id} key={id}>{name}</option>)}
  </select>
 </label>
}
export function ModelLine({spec,id,x}){
 const value=modelFor(spec,id,x)
 const manual=spec.models?.[id]?.mode==='manual'
 return <small className={'model-result ellipsis'+(!value?' warning':'')} title="Open to change model and effort">{settingLabel(value)}{manual?' · Custom':''}</small>
}
export function ModelFields({spec,id,x,update}){
 const {s,device}=useDesk()
 const name=spec.names[id],choices=modelChoices(x),models=Object.keys(choices)
 const pref=spec.models?.[id]??defaultModel
 const setting=modelFor(spec,id,x)
 const profile=s.profiles.find(p=>p.id===(x?.tabs?agentPane(x)?.profile:x?.profile)&&p.host===x?.host&&p.account===x?.account)
 const usage=profile&&s.live[profile.host]&&(device==='desk'||s.grants[profile.host]?.usage)&&checkMeter(s,profile)
 function change(mode){
  if(mode!=='manual')return update({mode})
  const model=choices[setting?.model]?setting.model:models[0]
  update({mode,model,effort:choices[model].includes(setting?.effort)?setting.effort:choices[model][0]})
 }
 return <div className="member-model">
  <label>Model & effort<select aria-label={'Settings for '+name} value={pref.mode} onChange={e=>change(e.target.value)}>
   <option value="inherit">Team · {presets[spec.preset||'auto']}</option>
   {Object.entries(presets).map(([id,label])=><option key={id} value={id} disabled={!models.length}>{label}</option>)}
   <option value="current">Session default</option><option value="manual" disabled={!models.length}>Manual</option>
  </select></label>
  {pref.mode==='manual'&&<>
   <label>Model<select aria-label={'Model for '+name} value={pref.model} onChange={e=>{
    const model=e.target.value,offered=choices[model]
    update({...pref,model,effort:offered.includes(pref.effort)?pref.effort:offered[0]})
   }}>{!models.includes(pref.model)&&<option disabled value={pref.model}>Unavailable</option>}
    {models.map(m=><option key={m}>{m}</option>)}</select></label>
   <label>Effort<select aria-label={'Effort for '+name} value={pref.effort} onChange={e=>update({...pref,effort:e.target.value})}>
    {!choices[pref.model]?.includes(pref.effort)&&<option disabled value={pref.effort}>Unavailable</option>}
    {choices[pref.model]?.map(v=><option key={v}>{v}</option>)}</select></label>
  </>}
  <small>{!models.length?'No model list available. Use this session’s default.':!setting?'Select an available model and effort.':
   setting.mode==='current'?'Keep the session’s own settings.':'For this team only. '+(x?.tabs?'Switching models may require Continue after the current turn. ':'')+'Your profile stays unchanged.'}
   {usage?.fresh&&usage.signedIn!==false&&usage.subscribed!==false&&Number.isFinite(usage.remaining)?' '+usage.remaining+'% allowance left.':''}</small>
 </div>
}
