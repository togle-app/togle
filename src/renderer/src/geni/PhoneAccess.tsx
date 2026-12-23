import { useEffect, useState } from 'react'
import type { ReachDevice } from '@shared/reach'
import { FormOver, useOneOpen } from '../Rows'
import { useGeni } from './desktop'

export function PhoneTrust({ name, workspace }: { name: string; workspace?: string }) {
  return <>
    <b>Trust {name} to manage {workspace ? '“' + workspace + '”' : 'this workspace'}?</b>
    <p>This phone can read Geni history and work reports, use your AI plan, direct agents across devices, change YOLO,
      schedule tasks and meetings, invite guests and edit to-dos. Live audio, screens and replies stay on this desktop.</p>
  </>
}

/** A workspace grant is separate from the selected host's Chat and Terminal
 * permissions. Reuse the owner command and the workspace's current epoch. */
export function DeviceGeniAccess({ device, busy }: { device: ReachDevice; busy: boolean }) {
  const { client, view, state } = useGeni()
  const [open, setOpen] = useOneOpen()
  const [reviewed, setReviewed] = useState<string>()
  const [error, setError] = useState('')
  const phone = view?.phones?.find(p => p.id === device.device)
  const space = view?.spaces?.find(s => s.current)
  const offline = state.offline || !view
  const locked = view?.setup?.locked || view?.setup?.unreadable
  const chat = device.remoteControl && device.chatReplies !== false
  const eligible = !!(chat && phone?.eligible && view?.enabled && !locked && !device.updateRequired && !offline)
  const pending = busy || state.busy
  // Pairing and permission changes can happen with the assistant panel closed.
  useEffect(() => {
    void client.refresh()
  }, [client, device.device, device.remoteControl, device.chatReplies, device.updateRequired])
  useEffect(() => {
    setOpen(false)
    setError('')
  }, [view?.context, view?.epoch, space?.id, device.device, phone?.allowed, eligible])
  const review = open && eligible && !phone?.allowed && reviewed === view?.epoch
  const change = async (allowed: boolean) => {
    if (pending || !view || !phone || (allowed && !review)) return
    setError('')
    const result = await client.change({ op: 'allow-phone', id: phone.id, allowed }, view.epoch)
    if (result) setOpen(false)
    else setError(client.get().error ?? 'Check the workspace and try again.')
  }
  const note = state.offline ? 'Couldn’t check access.' : !view ? 'Checking access…' : locked ? 'Reconnect your workspace in Assistant settings.'
    : !view.enabled ? 'Turn on Geni in Assistant settings.' : device.updateRequired ? 'Update this phone first.'
    : !chat ? 'Turn on Allow control and Chat first.' : !phone?.eligible ? 'Check the connection and Chat access.'
    : phone.allowed ? 'Allowed' : 'Off'
  return <div className="reach-geni-access">
    <span aria-live="polite"><strong>Ask Geni</strong>{space && ' · ' + space.name} · {note}</span>
    {phone?.allowed && !offline && !locked
      ? <button type="button" className="link" disabled={pending} onClick={() => void change(false)}>Revoke Geni access</button>
      : eligible
        ? <button type="button" className="small" disabled={pending} onClick={() => { setError(''); setReviewed(view?.epoch); setOpen(true) }}>Review Geni access</button>
        : locked || view && !view.enabled
          ? <button type="button" className="link" onClick={() => client.push({ page: 'settings' })}>Assistant settings</button>
          : (state.offline || chat && !device.updateRequired) &&
            <button type="button" className="link" disabled={pending} onClick={() => void client.refresh()}>Check again</button>}
    {review && <FormOver label="Review Geni access" busy={pending} onClose={() => setOpen(false)} onSubmit={() => {}}>
      <PhoneTrust name={device.name} workspace={space?.name} />
      {error && <p className="error" role="alert">{error}</p>}
      <div className="row">
        <button type="button" className="ghost" disabled={pending} onClick={() => { setOpen(false); setError('') }}>Cancel</button>
        <button type="button" className="primary" disabled={pending} onClick={() => void change(true)}>Allow access</button>
      </div>
    </FormOver>}
    {!review && error && <span className="error" role="alert">{error}</span>}
  </div>
}
