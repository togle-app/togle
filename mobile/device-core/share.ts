// What a computer tells the person's other devices about its tasks: the least they need. A task's title, agent, folder
// name, state and one line. Commands with recognized credentials stay on the host.
// Text that looks like a key or a password is hidden in the rest. Long output and the conversation stay on the computer.
import path from 'node:path'
import type { PendingRequest, TaskView } from '@shared/runner'
import type { RemoteTask } from '@shared/reach'

import { hideSecrets } from './redaction'
export { hideSecrets } from './redaction'

const clip = (text: string, max: number): string => (text.length > max ? `${text.slice(0, max - 1)}…` : text)

/** Only offer choices whose complete labels and question can be displayed as issued. */
export function phoneChoices(request: PendingRequest): string[] | undefined {
  if (!request.codexInputId || request.kind !== 'question' || request.questions?.length !== 1) return
  const [question] = request.questions
  if (question.secret || !question.id || !question.text.trim() || question.text.length > 1000 || hideSecrets(question.text) !== question.text) return
  const options = question.options
  if (!options.length || options.length > 10 || options.some(label => !label.trim() || label.length > 200 || hideSecrets(label) !== label)) return
  return options
}

/** The live question a paired controller can answer in the pilot. */
export function pilotQuestion(task: TaskView): { id: string; kind: 'question'; question: string; choices: string[] } | undefined {
  if (task.runner !== 'codex' || !task.mine || task.state !== 'waiting' || (task.terminal && !task.screen)) return
  for (const request of task.pending) {
    const choices = phoneChoices(request)
    if (choices) return { id: request.codexInputId!, kind: 'question', question: request.questions![0].text, choices }
  }
}

/** A phone gets questions, with the existing task fields kept empty when they carry no phone information. */
export function sharePhoneTasks(tasks: TaskView[]): RemoteTask[] {
  return tasks
    .flatMap((task): RemoteTask[] => {
      const question = pilotQuestion(task)
      if (!question) return []
      return [{
        key: task.key, title: clip(hideSecrets(task.title || 'A task'), 160), agent: 'Codex',
        folder: '', state: 'waiting', line: '', pending: [question], mine: true, commandsRunning: false, updatedAt: 0
      }]
    })
    .slice(0, 40)
}

/** A task as another device sees it. */
export function shareTask(task: TaskView, offerChoices = false): RemoteTask {
  const question = offerChoices ? pilotQuestion(task) : undefined
  return {
    key: task.key,
    title: clip(hideSecrets(task.title || 'A task'), 160),
    agent: task.agent ?? task.runner,
    folder: hideSecrets(path.basename(task.folder.replace(/[\\/]+$/, '')) || task.folder),
    state: task.state,
    line: clip(hideSecrets(task.line), 240),
    pending: task.pending.map((request) => question && request.codexInputId === question.id ? question : ({
      id: request.id,
      kind: request.kind,
      ...(request.command !== undefined ? { command: hideSecrets(request.command) === request.command ? request.command : 'Review this command on its computer' } : {}),
      ...(request.files?.length ? { files: request.files.slice(0, 20).map((file) => hideSecrets(path.basename(file))) } : {}),
      ...(request.questions?.length && !request.questions.some(question => question.secret) ? { question: clip(hideSecrets(request.questions.map((question) => question.text).join('\n')), 1000) } : {}),
      ...(request.danger ? { danger: hideSecrets(request.danger) } : {})
    })),
    mine: task.mine,
    // A task in the background (Claude Code) is refused and stopped from here like any other, whether its screen is open on
    // that computer or not: the mark is for a terminal Togle only watches.
    ...(task.terminal && !task.screen ? { terminal: true } : {}),
    commandsRunning: task.commandsRunning,
    updatedAt: task.updatedAt
  }
}

/** The tasks a device shares: those of the last week, newest first, at most 40. */
export function shareTasks(tasks: TaskView[], now = Date.now(), offerChoices = false): RemoteTask[] {
  return tasks
    .filter((task) => task.state === 'waiting' || task.state === 'working' || now - task.updatedAt < 7 * 86_400_000)
    .sort((a, b) => b.updatedAt - a.updatedAt)
    .slice(0, 40)
    .map(task => shareTask(task, offerChoices))
}
