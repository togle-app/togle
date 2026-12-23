export const asData=(text,size=2000)=>text.slice(0,size)
// Only a deterministic key for the sample data. No real identity is stored.
export const digest=(...parts)=>JSON.stringify(parts)
export const newId=()=>crypto.randomUUID().replaceAll('-','')
export function recordActivity(data,at,label,detail,link={}) {
  data.activity.unshift({id:newId(),at,label,detail,...link})
}
// Preference learning is outside a single preview session.
export function learnMeeting() {}
