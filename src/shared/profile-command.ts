import type { AgentProfile } from './agent-account'

/** Hand back an interactive session with the same native account, without
 * changing the person's subsequent commands in this terminal. */
export function profileCommand(profile: AgentProfile, command: string, windows: boolean) {
  const key = profile.agent === 'claude' ? 'CLAUDE_CONFIG_DIR' : 'CODEX_HOME'
  const overrides = profile.agent === 'claude' ?
    ['ANTHROPIC_API_KEY', 'ANTHROPIC_AUTH_TOKEN', 'ANTHROPIC_BASE_URL', 'CLAUDE_CODE_OAUTH_TOKEN',
      'CLAUDE_CODE_USE_BEDROCK', 'CLAUDE_CODE_USE_VERTEX', 'CLAUDE_CODE_USE_FOUNDRY'] :
    ['OPENAI_API_KEY', 'OPENAI_BASE_URL', 'CODEX_API_KEY']
  if (windows) {
    const directory = profile.directory.replaceAll("'", "''")
    // Use a scoped script block so the caller's environment is restored
    // even when the interactive program exits with an error. Never embed
    // values from Togle's environment in the clipboard.
    const names = overrides.map(name => "'Env:" + name + "'").join(',')
    return `& { $previous = $env:${key}; $saved = Get-Item -LiteralPath ${names} -ErrorAction SilentlyContinue; ` +
      `try { foreach ($item in $saved) { Set-Item -LiteralPath ('Env:' + $item.Name) -Value $null }; ` +
      `$env:${key} = '${directory}'; ${command} } finally { $env:${key} = $previous; ` +
      `foreach ($item in $saved) { Set-Item -LiteralPath ('Env:' + $item.Name) -Value $item.Value } } }`
  }
  const directory = profile.directory.replaceAll("'", "'\"'\"'")
  return `env ${overrides.map(name => '-u ' + name).join(' ')} ${key}='${directory}' ${command}`
}
