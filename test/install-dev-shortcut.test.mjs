// The shortcut of the Dev desktop on Windows keeps its shared folder when another build takes its place. The function
// that reads it runs here with shortcuts in a temporary folder, because the script itself writes to the desktop.
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'

const script = fileURLToPath(new URL('../scripts/install-native-dev-shortcut.ps1', import.meta.url))
const command = `
$ErrorActionPreference = 'Stop'
$tree = [Management.Automation.Language.Parser]::ParseFile($env:TOGLE_SCRIPT, [ref]$null, [ref]$null)
$tree.FindAll({ $args[0] -is [Management.Automation.Language.FunctionDefinitionAst] }, $true) | ForEach-Object { Invoke-Expression $_.Extent.Text }
$shell = New-Object -ComObject WScript.Shell
$folder = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid())
$null = New-Item -ItemType Directory $folder
try {
  $made = foreach ($arguments in ($env:TOGLE_ARGUMENTS | ConvertFrom-Json)) {
    $link = Join-Path $folder ([string][Guid]::NewGuid() + '.lnk')
    $shortcut = $shell.CreateShortcut($link)
    $shortcut.TargetPath = 'powershell.exe'
    $shortcut.Arguments = $arguments
    $shortcut.Save()
    $link
  }
  Write-Output ('[' + (Get-SharedFolder (@(Join-Path $folder 'none.lnk') + @($made))) + ']')
} finally { Remove-Item -LiteralPath $folder -Recurse -Force }`

const kept = (...links) => {
  const run = spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', command], {
    encoding: 'utf8', windowsHide: true, env: { ...process.env, TOGLE_SCRIPT: script, TOGLE_ARGUMENTS: JSON.stringify(links) }
  })
  assert.equal(run.status, 0, run.stderr)
  return run.stdout.trim()
}
const start = '-NoProfile -File "C:\\Togle\\open-native-dev.ps1" -ShowErrors'

test('another build keeps the shared folder of the shortcut', { skip: process.platform !== 'win32' }, () => {
  assert.equal(kept(`${start} -SharedFolder "D:\\My work"`), '[D:\\My work]')
  assert.equal(kept(`${start} -SharedFolder "D:\\\\"`), '[D:\\]')
  assert.equal(kept(start, `${start} -SharedFolder "\\\\server\\work"`), '[\\\\server\\work]')
  assert.equal(kept(start), '[]')
})
