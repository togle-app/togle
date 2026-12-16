import team from './team/SKILL.md?raw'
import profile from './connect-profile/SKILL.md?raw'
import email from './email-agent/SKILL.md?raw'
import jira from './jira-agent/SKILL.md?raw'
import slack from './slack-agent/SKILL.md?raw'
import github from './github-agent/SKILL.md?raw'

const files = { team, profile, email, jira, slack, github }
export type SetupSkill = keyof typeof files

// Only packaged instructions can be activated. A conversation, tool response or
// worker cannot supply a path. Expose descriptions before the matching body.
export function setupSkill(key: SetupSkill) {
  const raw = files[key].replace(/\r\n/g, '\n')
  const parts = /^---\nname: ([-a-z]+)\ndescription: (.+)\n---\n([\s\S]+)$/.exec(raw)
  if (!parts) throw new Error('Invalid bundled skill ' + key)
  const [, name, description, text] = parts
  const section = (title: string) => text.split('## ' + title + '\n')[1]?.split('\n## ')[0].trim()
  return { name, description, text: text.trim(), connection: section('Connection')!, review: section('Review') }
}

const skills = (Object.keys(files) as SetupSkill[]).map(key => setupSkill(key))
export const skillIndex = skills.map(s => '/' + s.name + ' — ' + s.description).join('\n')
export const skillByName = (name: unknown) => skills.find(s => s.name === name)
