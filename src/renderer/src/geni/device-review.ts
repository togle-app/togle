import type { GeniFields, GeniOperation } from '@shared/geni-operations'
import { operationTitle } from '@shared/geni-operations'
import type { ReachDevice, ReachState } from '@shared/reach'
import type { ReviewPlan } from './desktop-actions'

type Controls = Pick<typeof window.togle, 'reachState' | 'reachControlAccess' | 'reachTerminalAccess' |
  'reachHostPhoneAccess' | 'reachHostUpdate' | 'reachRemove' | 'reachDeviceNotifications'>

function matching(state: ReachState, value: string) {
  const targets = state.devices.filter(device => [device.device, device.name].includes(value))
  if (targets.length !== 1) throw new Error('Choose a single paired device in Settings → Devices.')
  const device = targets[0]
  if (device.me || device.updateRequired) throw new Error('Open Devices to check this connection first.')
  return device
}

function removedTogether(state: ReachState, target: ReachDevice) {
  return (target.alsoRemoves ?? []).map(id => {
    const member = state.devices.find(d => d.device === id && !d.me)
    if (!member) throw new Error('The device group changed. Review it in Devices.')
    return { id, name: member.name }
  }).sort((a, b) => a.id.localeCompare(b.id))
}

/** A model can name a target. Only a person at this computer can use the
 * native controls below. Bind the review to the entire affected membership. */
export async function deviceReview(api: Controls, op: GeniOperation, fields: GeniFields): Promise<ReviewPlan> {
  const host = String(fields.host)
  const allow = fields.allow === true
  const read = async () => {
    const state = await api.reachState()
    if (!state.available || state.standing !== 'member' || state.accountPaused)
      throw new Error('Connect this computer in Devices before changing access.')
    const target = matching(state, host)
    const phone = op === 'device.phoneAccess' ? matching(state, String(fields.phone)) : undefined
    const access = target.phoneAccess?.find(entry => entry.device === phone?.device)?.access
    const terminal = state.terminalPeers?.includes(target.device)
    const others = op === 'device.remove' ? removedTogether(state, target) : []
    const signature = JSON.stringify([state.me?.device, state.canManageDevices, target.device, target.name, target.role,
      target.remoteControl, target.chatReplies, phone?.device, phone?.name, phone?.role, access, terminal, others,
      op === 'device.update' && [target.update?.available, target.update?.canUpdate, target.update?.phase],
      op === 'device.notifications' && target.notifications, state.actOnThis, state.sharedFolder])
    return { state, target, terminal, phone, access, others, signature }
  }
  const { state, target, terminal, phone, access, others, signature } = await read()
  const { name, device } = target
  const review = (label: string, detail: string, run: () => Promise<unknown>, danger = false): ReviewPlan => ({
    title: operationTitle(op), label, detail, danger, refreshed: true,
    run: async () => {
      const current = await read()
      if (current.signature !== signature || ((op === 'device.update' || op === 'device.phoneAccess') && !current.target.online))
        throw new Error('The device or its permissions changed. Review the change again.')
      await run()
    }
  })
  const local = state.me?.name || 'this computer'
  switch (op) {
    case 'device.controlAccess': {
      if (target.remoteControl === undefined) break
      const grant = target.chatReplies === undefined ? 'control tasks' : 'send Chat replies and control tasks'
      return review(allow ? 'Allow control' : 'Revoke control', allow ?
        name + ' will be able to ' + grant + ' on ' + local + '.' + (state.actOnThis ? '' : ' This also resumes remote access on this computer.') :
        name + ' will lose task controls on ' + local + '.' + (terminal ? ' This also removes Terminal access.' : ''),
        () => api.reachControlAccess(device, allow), allow)
    }
    case 'device.terminalAccess':
      if (target.role !== 'computer' || terminal === undefined || allow && !target.remoteControl) break
      return review(allow ? 'Allow Terminal' : 'Revoke Terminal', allow ?
        name + ' will be able to use agent terminals and type commands in the shared work folder on ' + local + '.' :
        'End Terminal access for ' + name + ' on ' + local + '.', () => api.reachTerminalAccess(device, allow), allow)
    case 'device.phoneAccess':
      if (!state.canManageDevices || !target.online || target.role === 'phone' || phone?.role !== 'phone' ||
          !access || state.link !== 'member' || state.connection !== 'on') break
      return review(allow ? 'Allow phone control' : 'Make view only', allow ?
        phone.name + ' will be able to reply in Chat and control tasks on ' + name + '. This does not grant access to Geni.' :
        phone.name + ' will only be able to view tasks on ' + name + '.',
        () => api.reachHostPhoneAccess(device, phone.device, allow), allow)
    case 'device.notifications':
      if (target.notifications === undefined || typeof fields.enabled !== 'boolean') break
      return review(fields.enabled ? 'Allow notifications' : 'Mute notifications', 'Task notifications from ' + name + ' on ' + local,
        () => api.reachDeviceNotifications(device, fields.enabled === true))
    case 'device.remove':
      if (!state.canManageDevices) break
      return review('Remove ' + name, 'Disconnect ' + name + ' from all your devices.' +
        (others.length ? ' This also removes ' + others.map(member => member.name).join(', ') + '.' : '') +
        ' Returning devices need a new invitation and fresh access grants.', () => api.reachRemove(device), true)
    case 'device.update': {
      const { mode, version } = fields
      if (!state.canManageDevices || !target.online || target.role !== 'server' || !target.update?.canUpdate ||
          !target.update.available || target.update.available !== version || ['queued', 'installing'].includes(target.update.phase) ||
          mode !== 'now' && mode !== 'when-idle') break
      return review(mode === 'now' ? 'Update now' : 'Update when idle', 'Update ' + name + ' to ' + version + '.' +
        (mode === 'now' ? ' A restart may interrupt active work.' : ''), () => api.reachHostUpdate(device, version, mode), mode === 'now')
    }
  }
  throw new Error('This change isn’t available. Check the device and access level in Settings → Devices.')
}
