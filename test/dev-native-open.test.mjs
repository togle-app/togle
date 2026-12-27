import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'

const root = path.resolve(import.meta.dirname, '..')
const source = path.join(root, 'scripts/open-native-dev.ps1')

// The whole script would open the window of this user, so only one of its functions runs here.
function saveErrors(log) {
  const script = `
    $ErrorActionPreference = 'Stop'
    $ast = [System.Management.Automation.Language.Parser]::ParseFile($env:TOGLE_TEST_OPEN_SCRIPT, [ref]$null, [ref]$null)
    $function = $ast.Find({ param($node) $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq 'Save-DevErrors' }, $true)
    . ([scriptblock]::Create($function.Extent.Text))
    Save-DevErrors $env:TOGLE_TEST_OPEN_LOG 3>$null
  `
  const result = spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', script], {
    encoding: 'utf8', windowsHide: true, env: { ...process.env, TOGLE_TEST_OPEN_SCRIPT: source, TOGLE_TEST_OPEN_LOG: log }
  })
  assert.equal(result.status, 0, result.stderr)
}

test('a start keeps the errors of the last window in one file', { skip: process.platform !== 'win32' }, t => {
  const folder = mkdtempSync(path.join(tmpdir(), "togle-errors' [1] "))
  t.after(() => rmSync(folder, { recursive: true, force: true }))
  const log = path.join(folder, 'open-desktop')
  const last = log + '.last.err'
  saveErrors(log)
  assert.equal(existsSync(last), false, 'a first start has nothing to keep')
  writeFileSync(log + '.err', 'the first end')
  saveErrors(log)
  assert.equal(readFileSync(last, 'utf8'), 'the first end')
  // An ordinary end leaves an empty file. It does not take the place of the last errors.
  writeFileSync(log + '.err', '')
  saveErrors(log)
  assert.equal(readFileSync(last, 'utf8'), 'the first end')
  writeFileSync(log + '.err', 'the second end')
  saveErrors(log)
  assert.equal(readFileSync(last, 'utf8'), 'the second end')
  // When it can't be kept, the window still opens.
  rmSync(last)
  mkdirSync(path.join(last, 'open-desktop.err'), { recursive: true })
  saveErrors(log)
})

test('the errors are kept before the window starts and empties them', () => {
  const text = readFileSync(source, 'utf8')
  const start = text.slice(text.indexOf('function Start-DevDesktop'), text.indexOf('function Open-DevDesktop'))
  const keeps = start.indexOf('Save-DevErrors')
  for (const starts of ["Start-DevComponent 'desktop'", 'Start-Process']) {
    assert(keeps > 0 && keeps < start.indexOf(starts), starts)
  }
  // Both write to the file that is kept.
  assert(start.includes("Save-DevErrors (Join-Path $logs 'open-desktop')"))
  assert(start.includes('-RedirectStandardError "$logs\\open-desktop.err"'))
})
