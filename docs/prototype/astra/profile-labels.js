// Provider account data is optional. It is independent of the Inbox address
// and the routing key. Only the owner sees permitted account hints here.
export function profileHint(s,device,p){
 const signIn=p.signIn
 if(!signIn||device==='phone')return ''
 if(p.host!=='pc'&&!signIn.share)return 'Account hidden'
 if(!s.live[p.host])return 'Offline'
 const same=signIn.match&&s.profiles.find(other=>
  other.host!==p.host&&!other.hidden&&other.tool===p.tool&&s.live[other.host]&&
  (other.host==='pc'||other.signIn?.share)&&other.signIn?.match===signIn.match)
 return [signIn.email||'Email unavailable',signIn.workspace,
  same&&'Same account on '+s.devices[same.host].name].filter(Boolean).join(' · ')
}
export function profileSnapshot(s,device){
 return s.profiles.map(({signIn,hint:ignored,...p})=>{
  const hint=profileHint(s,device,{...p,signIn})
  return hint?{...p,hint}:p
 })
}
