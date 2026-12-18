import { useEffect, useState } from 'react'
import type { DeviceTasks } from '@shared/reach'

const api = window.togle

export function canAssign(device: DeviceTasks): boolean {
  return device.online && !device.updateRequired && device.canAct !== false && (!!device.start || device.tasks.some(task => task.canSend))
}

export function useAssignmentDevices(onRead?: (ready: true) => void): DeviceTasks[] {
  const [devices, setDevices] = useState<DeviceTasks[]>([])
  useEffect(() => {
    let live = true
    let reading = 0
    const read = (): void => {
      const version = ++reading
      void api.reachRemoteTasks().then(list => {
        if (live && version === reading) setDevices(Array.isArray(list) ? list : [])
      }, () => undefined).finally(() => { if (live && version === reading) onRead?.(true) })
    }
    read()
    const changed = api.onReachChanged(read)
    const shown = api.onTaskBoxShown(read)
    return () => { live = false; changed(); shown() }
  }, [onRead])
  return devices
}
