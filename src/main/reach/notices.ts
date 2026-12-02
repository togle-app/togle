import { remoteTaskKey, type DeviceTasks } from '@shared/reach'
import { isScreenQuestion, type TaskNotice } from '@shared/runner'
import { hideSecrets } from './share'

export type RemoteNotice = TaskNotice & { online: boolean }

/** One review notification per live request. All decisions are made in the task itself. */
export function remoteWaitingNotices(devices: readonly DeviceTasks[]): RemoteNotice[] {
  const notices: RemoteNotice[] = []
  for (const device of devices) {
    const deviceName = hideSecrets(device.name)
    for (const task of device.tasks) {
      if (!task?.mine || task.state !== 'waiting' || typeof task.key !== 'string' || !Array.isArray(task.pending)) continue
      const key = remoteTaskKey(device.device, task.key)
      const agent = typeof task.agent === 'string' ? hideSecrets(task.agent) : 'Agent'
      const title = typeof task.title === 'string' ? hideSecrets(task.title) : 'Agent task'
      if (task.pending.length === 0 && typeof task.waitingFor === 'string' && task.waitingFor.trim() &&
          (task.yolo?.enabled !== true || isScreenQuestion(task.waitingFor))) {
        notices.push({
          id: `${key}#screen`, key, kind: 'waiting', agent, title, deviceName,
          where: `${agent} on ${deviceName}`, online: device.online,
          says: 'needs attention in Terminal', detail: hideSecrets(task.waitingFor.slice(0, 160)),
          detailKind: 'words', canAllow: false, canRefuse: false, others: 0
        })
      }
      for (const request of task.pending) {
        if (typeof request?.id !== 'string' || (request.kind !== 'command' && request.kind !== 'edit' && request.kind !== 'question')) continue
        if (task.yolo?.enabled === true && request.kind !== 'question') continue
        const { kind } = request
        const detail = kind === 'edit' ? (Array.isArray(request.files) ? request.files.filter(file => typeof file === 'string').join('\n') : '')
          : kind === 'question' ? request.question : request.command
        notices.push({
          id: `${key}#${JSON.stringify([kind, request.id])}`, key, kind: 'waiting', agent, title, deviceName,
          where: `${agent} on ${deviceName}`, online: device.online,
          says: kind === 'edit' ? 'wants to change files' : kind === 'question' ? 'has a question' : 'wants to run a command',
          detail: typeof detail === 'string' ? hideSecrets(detail.slice(0, 8_000)) : '',
          detailKind: kind === 'edit' ? 'files' : kind,
          canAllow: false, canRefuse: false, others: 0
        })
      }
    }
  }
  return notices
}
