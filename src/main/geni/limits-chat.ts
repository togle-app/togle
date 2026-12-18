import {profileAgent} from '@shared/agent-account'
import {assistantName} from '@shared/geni-presence'
import {geniWorkerName, type GeniMessage, type GeniSnapshot, type GeniWorker} from '@shared/geni'
import {usageGroup} from '@shared/geni-logic'
import {digest, newId, type Check} from './workspace'
import type {GeniStore} from './store'

type Member = {id:string; login:string}
export type LimitPreference = { members:Member[]; shared:boolean }

/** Usage preferences never change the worker policy, sign-in or grant. A
 * rotated login drops the preference, including on a similarly named device. */
function identity(worker:GeniWorker) {
  return worker.login?.tag && !worker.accountChanged ? digest(worker.id,worker.login.tag) : undefined
}
function matches(entry:LimitPreference,workers:GeniWorker[]) {
  return entry.members.every(member => workers.some(w => w.id === member.id && !w.pool && identity(w) === member.login))
}
export function applyLimits(workers:GeniWorker[],preferences:LimitPreference[] = []) {
  const linked = new Map<string,string>()
  for (const entry of preferences) if (entry.shared && matches(entry,workers)) {
    const group = digest('limits',entry.members)
    for (const member of entry.members) linked.set(member.id,group)
  }
  return workers.map(w => linked.has(w.id) ? {...w,sharedUsage:linked.get(w.id)} : w)
}

type Pending = {id:string;epoch:string;until:number;members:Member[]}
export class LimitsChat {
  private pending?: Pending
  clear() { this.pending = undefined }
  options(id:string,phone:string|undefined,epoch:string,now:number) {
    const pending = this.pending
    if (phone || pending?.id !== id || pending.epoch !== epoch || pending.until <= now) return
    return [{label:'Yes, shared',value:'shared'},{label:'No, separate',value:'separate'},{label:'I’m not sure',value:'I’m not sure'}]
  }
  async reply(text:string,last:string|undefined,view:GeniSnapshot,phone:string|undefined,
    account:string,store:GeniStore,check:Check,current:()=>Promise<GeniSnapshot>) {
    const words = text.toLowerCase().replace(/[.!?]+$/,'').trim()
    const previous = this.pending
    const follow = previous && !phone && previous.id === last && previous.epoch === view.epoch && previous.until > view.now
    const question = /\b(?:share|same|different|shared|separate)\b/.test(words) &&
      /\b(?:limits?|usage|plans?|subscriptions?|quota)\b/.test(words) && /\b(?:profiles?|accounts?|codex|claude)\b/.test(words)
    if (!follow && !question) return
    this.clear()
    const id = newId()
    const say = (text:string,place?:'workers'|'usage'):GeniMessage =>
      ({id,role:'assistant',author:assistantName(view),at:view.now,text,work:{kind:'local',at:view.now},place})
    if (follow && !question) {
      if (/^(?:cancel|i.m not sure|not sure|unsure|i don.t know|skip|never ?mind)$/.test(words))
        return say('I left the usage settings unchanged. Both profiles are still available.')
      const shared = /^(?:yes|same|shared|same subscription|one subscription|shared limits?|share limits?)$/.test(words)
      if (!shared && !/^(?:no|separate|different|separate limits?|separate subscriptions?|different subscriptions?)$/.test(words)) return
      const entry = {members:previous.members,shared}
      const fresh = await current()
      check()
      if (!matches(entry,fresh.workers)) return say('A sign-in or limit setting changed. Check the profiles and ask again.')
      await store.update(data => {
        check()
        const settings = data.limitPreferences ??= {}
        const others = (settings[account] ?? []).filter(old => !old.members.some(m => entry.members.some(n => m.id === n.id)))
        settings[account] = [...others,entry].slice(-60)
      })
      return say((shared ? 'I’ll count these profiles against one shared limit.' : 'I’ll keep their usage limits separate.')+
        ' No sign-ins or permissions changed. You can review usage at any time.')
    }
    if (!question) return
    const mentions = (value?:string) => !!value && (' '+words+' ').includes(' '+value.trim().toLowerCase()+' ')
    const providers = [...new Set(view.workers.map(w => profileAgent(w.runner)).filter(mentions))]
    const names = [...new Set(view.workers.map(w => w.profile || w.account || w.name.split(' · ')[1]).filter(mentions))]
    const candidates = view.workers.filter(w => (!providers.length || providers.includes(profileAgent(w.runner))) &&
      (!names.length || names.includes(w.profile || w.account || w.name.split(' · ')[1])))
    if (candidates.length !== 2 || new Set(candidates.map(w => profileAgent(w.runner))).size !== 1 ||
        new Set(candidates.map(w => w.device)).size !== 2)
      return say('Which two profiles use the same subscription? Review their names and devices in Worker access.', 'workers')
    const list = candidates.map(geniWorkerName).join(' and ')
    if (candidates.some(w => !identity(w))) return say('I can’t check both sign-ins. Review '+list+' before linking usage.','workers')
    const members = candidates.map(w => ({id:w.id,login:identity(w)!})).sort((a,b) => a.id.localeCompare(b.id))
    const preference = store.data.limitPreferences?.[account]?.find(p => p.members.length === members.length &&
      members.every(m => p.members.some(row => row.id === m.id && row.login === m.login)) && matches(p,candidates))
    const grouped = usageGroup(candidates[0]) === usageGroup(candidates[1])
    if (candidates.some(w => w.pool) || grouped && !preference) return say('Togle currently counts '+list+
      (grouped ? ' against one limit.' : ' separately.')+' This does not verify a subscription.', 'usage')
    const currentSetting = preference ? 'Your preference counts them '+(preference.shared ? 'together.' : 'separately.')+' ' : ''
    if (phone) return say(currentSetting+'I can’t verify a subscription from profile names. Review these limits on '+view.host+'.','usage')
    this.pending = {id,epoch:view.epoch,until:view.now+15*60000,members}
    return say(currentSetting+'I can’t verify a subscription from the profile names. Do '+list+
      ' share a usage limit? Reply “Shared”, “Separate” or “I’m not sure”. Only usage tracking will change.')
  }
}
