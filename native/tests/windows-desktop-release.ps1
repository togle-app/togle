param(
    [Parameter(Mandatory)][string] $FirstHost,
    [Parameter(Mandatory)][string] $NextHost,
    [Parameter(Mandatory)][string] $IncompatiblePairHost,
    [Parameter(Mandatory)][string] $FirstClient,
    [Parameter(Mandatory)][string] $NextClient,
    [Parameter(Mandatory)][string] $EarlierClient,
    [Parameter(Mandatory)][string] $ClientOnly,
    [Parameter(Mandatory)][string] $Ghostty,
    [Parameter(Mandatory)][string] $FixtureSigningKey
)

$ErrorActionPreference = 'Stop'
$native = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
. (Join-Path $native 'update-windows.ps1')
$id = [guid]::NewGuid().ToString('N')
$endpoint = 'togle-native-desktop-fixture-' + $id
$root = Join-Path ([IO.Path]::GetTempPath()) ('desktop-' + $id.Substring(0, 12))
[IO.Directory]::CreateDirectory($root) | Out-Null
$workspace = Join-Path $root 'workspace'
$original = $env:TOGLE_NATIVE_DEV_DATA
$originalCache = $env:LOCALAPPDATA
$originalFind, $originalShare = $env:TOGLE_NATIVE_FIND_AGENTS, $env:TOGLE_NATIVE_SHARE_ALL
$env:TOGLE_NATIVE_DEV_DATA = $workspace
$env:LOCALAPPDATA = Join-Path $root 'local-app-data'
# A release looks for the person's own agents unless this says no.
$env:TOGLE_NATIVE_FIND_AGENTS = '0'
$env:TOGLE_NATIVE_SHARE_ALL = '0'
$shell = $null

function Request($Action) {
    $pipe = [IO.Pipes.NamedPipeClientStream]::new('.', $endpoint, 'InOut')
    try {
        $pipe.Connect(3000)
        $json = @{ version = 1; action = $Action } | ConvertTo-Json -Depth 10 -Compress
        $data = [Text.Encoding]::UTF8.GetBytes($json)
        $frame = [BitConverter]::GetBytes([uint32]$data.Length)
        $pipe.Write($frame, 0, $frame.Length)
        $pipe.Write($data, 0, $data.Length)
        $pipe.Flush()
        $reader = [IO.BinaryReader]::new($pipe)
        [Text.Encoding]::UTF8.GetString($reader.ReadBytes($reader.ReadUInt32())) | ConvertFrom-Json
    } finally {
        $pipe.Dispose()
    }
}

function New-DesktopBundle([string] $Tag, [string] $HostProgram, [string] $ClientProgram) {
    $artifacts = Join-Path $root "$Tag-files"
    $out = Join-Path $root $Tag
    [IO.Directory]::CreateDirectory($artifacts) | Out-Null
    Copy-Item -LiteralPath $HostProgram -Destination (Join-Path $artifacts 'togle-native-host.exe')
    Copy-Item -LiteralPath $ClientProgram -Destination (Join-Path $artifacts 'togle-native-terminal.exe')
    Copy-Item -LiteralPath $Ghostty -Destination (Join-Path $artifacts 'ghostty-vt.dll')
    $bundle = & (Join-Path $native 'pack-windows-host.ps1') -Tag $Tag -Artifacts $artifacts -Output $out -Desktop
    $signer = Join-Path (Split-Path -Parent $native) 'scripts/release-key.mjs'
    node.exe $signer sign $FixtureSigningKey $bundle | Out-Null
    if ($LASTEXITCODE) { throw 'Could not sign the disposable desktop bundle.' }
    node.exe $signer manifest $FixtureSigningKey $Tag $out $bundle | Out-Null
    if ($LASTEXITCODE) { throw 'Could not sign the disposable desktop manifest.' }
    @{
        SignedBundle = $bundle; ReleaseTag = $Tag; Endpoint = $endpoint; PassThru = $true
        Manifest = Join-Path $out 'togle-update.json'
        Signature = Join-Path $out 'togle-update.json.sig'
    }
}

function Check-VerifiedWorkspace([string] $ExpectedClient) {
    $path = $env:Path
    try {
        $env:Path = "$env:SystemRoot/System32;$env:SystemRoot"
        if (Get-Command cargo.exe -ErrorAction SilentlyContinue) { throw 'Cargo is still in the fixture launch path.' }
        $process = & (Join-Path $native 'start-windows-desktop.ps1') -Endpoint $endpoint -PassThru -CheckWorkspace
    } finally {
        $env:Path = $path
    }
    try {
        $program = $process.StartInfo.FileName
        $window = $process.MainWindowHandle
        if ($window -and $window -ne [IntPtr]::Zero) { throw 'The unattended fixture opened a visible window.' }
        if (!$process.WaitForExit(20000)) {
            $process.Kill()
            throw 'The installed Native Dev workspace did not finish its hidden launch without Cargo.'
        }
        if ($process.ExitCode -ne 0) { throw "The installed Native Dev workspace failed to open (exit $($process.ExitCode))." }
        if ((Get-FileHash -LiteralPath $program).Hash -ne (Get-FileHash -LiteralPath $ExpectedClient).Hash) {
            throw 'The workspace did not open from the selected signed client.'
        }
    } finally {
        $process.Dispose()
    }
}

function Stop-FixtureHost([string] $Program) {
    $owner = Get-TogleNativeEndpointOwner $endpoint $workspace
    if (!$owner.WorkspaceMatches) { throw 'The fixture host no longer owns its workspace.' }
    $process = Get-Process -Id $owner.ProcessId
    try {
        & $Program $endpoint shutdown
        if ($LASTEXITCODE -or !$process.WaitForExit(10000)) { throw 'Could not stop the idle fixture host.' }
    } finally {
        $process.Dispose()
    }
}

function Save-FixtureDraft([string] $Program, [string] $Thread, [string] $Text) {
    Stop-FixtureHost $Program
    $copy = Join-Path $root "$Thread.json"
    $data = @{
        format = 'togle-legacy-conversation-1'
        source = @{ provider = 'codex'; profile = 'codex'; thread = $Thread }
        title = 'Signed Native desktop review'; folder = $workspace; draft = $Text
        messages = @(@{ id = 'fixture-input'; user = $true; text = 'Review the signed desktop update.' })
    }
    [IO.File]::WriteAllText($copy, ($data | ConvertTo-Json -Depth 8 -Compress))
    $result = & $Program $endpoint import-legacy-conversation $copy --apply | ConvertFrom-Json
    if ($LASTEXITCODE -or !$result.applied) { throw 'Could not save the fixture conversation draft.' }
    $result.session
}

function Start-GatedFixtureHost([string] $Program, [string] $Revision, [string] $Gate) {
    $saved = @{
        TOGLE_GHOSTTY_VT = $env:TOGLE_GHOSTTY_VT
        TOGLE_NATIVE_HOST_REVISION = $env:TOGLE_NATIVE_HOST_REVISION
        TOGLE_NATIVE_UPDATE_GATE = $env:TOGLE_NATIVE_UPDATE_GATE
    }
    try {
        $env:TOGLE_GHOSTTY_VT = $Ghostty
        $env:TOGLE_NATIVE_HOST_REVISION = $Revision
        $env:TOGLE_NATIVE_UPDATE_GATE = $Gate
        Start-Process -FilePath $Program -ArgumentList $endpoint,'serve' -WindowStyle Hidden -PassThru
    } finally {
        foreach ($entry in $saved.GetEnumerator()) {
            [Environment]::SetEnvironmentVariable($entry.Key, $entry.Value, 'Process')
        }
    }
}

try {
    $first = New-DesktopBundle 'v0.1.0-beta.95' $FirstHost $FirstClient
    $next = New-DesktopBundle 'v0.1.0-beta.96' $NextHost $NextClient
    $bad = New-DesktopBundle 'v0.1.0-beta.97' $IncompatiblePairHost $EarlierClient
    $clientOnlyUpdate = New-DesktopBundle 'v0.1.0-beta.98' $FirstHost $ClientOnly

    $first.Bootstrap = $true
    $installed = Set-TogleNativeHost @first
    $initialDraft = 'Keep this first draft through the signed desktop update.'
    $initialSession = Save-FixtureDraft $FirstHost 'desktop-baseline' $initialDraft
    Check-VerifiedWorkspace $FirstClient
    if ((Request @{ action = 'codex_chat'; session = $initialSession }).data.draft.text -ne $initialDraft) {
        throw 'The first installed desktop did not reopen its fixture draft.'
    }

    $taskReply = Request @{ action = 'save_task'; title = 'Signed workspace task'; notes = 'Before upgrade'; done = $false }
    if ($taskReply.result -ne 'task') { throw "Could not create fixture task ($($taskReply.result))." }
    $task = $taskReply.data
    $link = Request @{ action = 'link_task_session'; task = $task.id; version = $task.version; session = $initialSession; linked = $true }
    if ($link.result -ne 'task' -or $link.data.sessions.Count -ne 1 -or $link.data.sessions[0] -ne $initialSession) {
        throw 'Could not link the archived conversation to the fixture task.'
    }
    $task = $link.data
    $profile = Request @{ action = 'save_profile'; provider = 'codex'; name = 'Signed Windows workspace fixture' }
    if ($profile.result -ne 'profile') { throw "Could not save fixture profile ($($profile.result))." }
    $job = Request @{ action = 'save_scheduled_job'; schedule = @{
        title = 'Paused signed workspace schedule'; instructions = 'Inspect the disposable fixture.'
        profile = $profile.data.id; folder = $workspace; first_day = [DateTime]::UtcNow.AddDays(2).ToString('yyyy-MM-dd')
        time = '09:00'; timezone = 'UTC'; repeat = 'weekdays'; service = 'email'
    } }
    if ($job.result -ne 'scheduled_job' -or $job.data.enabled -or $job.data.latest) {
        throw 'Could not save the paused fixture job.'
    }

    function Assert-FixtureWorkspace([string] $Notes, [bool] $Done) {
        $tasks = @((Request @{ action = 'tasks' }).data)
        if ($tasks.Count -ne 1 -or $tasks[0].id -ne $task.id -or $tasks[0].notes -ne $Notes -or
            $tasks[0].done -ne $Done -or $tasks[0].sessions.Count -ne 1 -or
            $tasks[0].sessions[0] -ne $initialSession -or $tasks[0].links_version -ne $task.links_version) {
            throw 'The signed desktop switch altered the task or its conversation link.'
        }
        $profiles = (Request @{ action = 'local_setup' }).data.profiles
        $savedProfile = @($profiles | Where-Object { $_.provider -eq 'codex' -and $_.id -eq $profile.data.id })
        if ($savedProfile.Count -ne 1 -or $savedProfile[0].name -ne $profile.data.name) {
            throw 'The signed desktop switch changed the profile.'
        }
        $jobs = @((Request @{ action = 'scheduled_jobs' }).data.jobs)
        if ($jobs.Count -ne 1 -or $jobs[0].id -ne $job.data.id -or $jobs[0].schedule.profile -ne $profile.data.id -or
            $jobs[0].schedule.service -ne 'email' -or $jobs[0].next_at -ne $job.data.next_at -or
            $jobs[0].enabled -or $jobs[0].latest) {
            throw 'The signed desktop switch changed, duplicated, or ran the paused schedule.'
        }
    }
    Assert-FixtureWorkspace 'Before upgrade' $false

    $tamperedDirectory = Join-Path $root 'tampered'
    [IO.Directory]::CreateDirectory($tamperedDirectory) | Out-Null
    $tampered = $next.Clone()
    $tampered.SignedBundle = Join-Path $tamperedDirectory ([IO.Path]::GetFileName($next.SignedBundle))
    Copy-Item -LiteralPath $next.SignedBundle -Destination $tampered.SignedBundle
    $archive = [IO.File]::Open($tampered.SignedBundle, 'Open', 'ReadWrite')
    try {
        $archive.Position = $archive.Length - 1
        $lastByte = $archive.ReadByte()
        $archive.Position--
        $archive.WriteByte($lastByte -bxor 1)
    } finally { $archive.Dispose() }
    $signatureFailure = $null
    try { Set-TogleNativeHost @tampered | Out-Null } catch { $signatureFailure = $_ }
    if ($signatureFailure.Exception.Message -notmatch 'does not match|verification failed') {
        throw "The modified desktop archive was not rejected by release verification. $signatureFailure"
    }
    if ((Request @{ action = 'host_info' }).data.revision -ne $installed.Revision) {
        throw 'The modified desktop archive disturbed the installed host.'
    }

    $badFailure = $null
    try { Set-TogleNativeHost @bad | Out-Null } catch { $badFailure = $_ }
    if ($badFailure.Exception.Message -notmatch 'desktop failed its health check') {
        throw "The earlier client was not rejected by the staged host check. $badFailure"
    }
    $record = Get-Content -Raw -LiteralPath $installed.RecordPath | ConvertFrom-Json
    if ($record.current -ne $installed.Revision -or $record.desktop.current.client -ine (Get-FileHash $FirstClient).Hash -or
        (Request @{ action = 'host_info' }).data.revision -ne $installed.Revision) {
        throw 'Failed client validation did not preserve the prior desktop and host.'
    }
    Check-VerifiedWorkspace $FirstClient

    $shell = (Request @{ action = 'start'; program = $env:ComSpec; args = @('/D'); folder = $workspace }).data.id
    $staged = Set-TogleNativeHost @next
    $waiting = Get-Content -Raw -LiteralPath $installed.RecordPath | ConvertFrom-Json
    if (!$staged.Pending -or !$staged.DesktopRevision -or $waiting.desktop.pending.client -ne $staged.DesktopRevision -or
        $waiting.desktop.current.client -ine (Get-FileHash $FirstClient).Hash -or
        (Request @{ action = 'host_info' }).data.revision -ne $installed.Revision) {
        throw 'A busy signed update published the new client or replaced its active host.'
    }
    & $FirstHost $endpoint stop $shell
    if ($LASTEXITCODE) { throw 'Could not close the fixture shell.' }
    $shell = $null
    $resume = @{ Endpoint = $endpoint; ResumeRevision = $staged.Revision; ResumeDesktop = $staged.DesktopRevision; PassThru = $true }
    $deadline = [DateTime]::UtcNow.AddSeconds(20)
    do {
        $activated = Set-TogleNativeHost @resume
        if ($activated.Pending) { Start-Sleep -Milliseconds 200 }
    } while ($activated.Pending -and [DateTime]::UtcNow -lt $deadline)
    if ($activated.Pending -or $activated.Revision -ne $staged.Revision) {
        throw 'The signed desktop did not activate after the host became idle.'
    }
    Check-VerifiedWorkspace $NextClient

    Assert-FixtureWorkspace 'Before upgrade' $false
    $edit = Request @{ action = 'save_task'; id = $task.id; version = $task.version; title = $task.title; notes = 'Edited on upgraded host'; done = $true }
    if ($edit.result -ne 'task') { throw 'The signed upgraded desktop could not write the task.' }
    Assert-FixtureWorkspace 'Edited on upgraded host' $true

    # Recreate an interruption after the active pair was recorded and before the gate was released.
    $gate = Join-Path (Split-Path -Parent $installed.RecordPath) 'validating'
    Stop-FixtureHost $NextHost
    [IO.File]::WriteAllText($gate, $workspace)
    $gated = Start-GatedFixtureHost $NextHost $staged.Revision $gate
    try {
        $deadline = [DateTime]::UtcNow.AddSeconds(10)
        do {
            $owner = Get-TogleNativeEndpointOwner $endpoint $workspace
            if ($gated.HasExited -or [DateTime]::UtcNow -ge $deadline) { throw 'The staged fixture did not start.' }
        } until ($owner.WorkspaceMatches -and $owner.ProcessId -eq $gated.Id)
        if (!(Request @{ action = 'host_info' }).data.staged) { throw 'The fixture gate did not hold the candidate.' }
        Check-VerifiedWorkspace $NextClient
        $recovered = Get-Content -Raw -LiteralPath $installed.RecordPath | ConvertFrom-Json
        if ($gated.HasExited -or (Get-TogleNativeEndpointOwner $endpoint $workspace).ProcessId -ne $gated.Id -or
            $recovered.current -ne $staged.Revision -or $recovered.previous -ne $installed.Revision -or
            $recovered.desktop.previous.client -ine (Get-FileHash $FirstClient).Hash -or (Test-Path -LiteralPath $gate)) {
            throw 'The launcher failed to recover a committed gated pair and retain its rollback.'
        }
    } finally { $gated.Dispose() }

    $successorDraft = 'This draft was added after the signed desktop update.'
    $successorSession = Save-FixtureDraft $NextHost 'desktop-successor' $successorDraft
    Check-VerifiedWorkspace $NextClient

    $null = Set-TogleNativeHost -Endpoint $endpoint -RollbackDesktop -PassThru
    Check-VerifiedWorkspace $FirstClient
    if ((Request @{ action = 'host_info' }).data.revision -ne $installed.Revision -or
        (Request @{ action = 'codex_chat'; session = $initialSession }).data.draft.text -ne $initialDraft -or
        (Request @{ action = 'codex_chat'; session = $successorSession }).data.draft.text -ne $successorDraft) {
        throw 'Desktop rollback did not restore the former pair and both saved drafts.'
    }
    Assert-FixtureWorkspace 'Edited on upgraded host' $true

    # Interrupt activation before startup both before and after writing the gate.
    foreach ($withGate in @($false, $true)) {
        $shell = (Request @{ action = 'start'; program = $env:ComSpec; args = @('/D'); folder = $workspace }).data.id
        $waiting = Set-TogleNativeHost @next
        if (!$waiting.Pending) { throw 'The interrupted activation test did not stage its candidate.' }
        & $FirstHost $endpoint stop $shell
        if ($LASTEXITCODE) { throw 'Could not close the fixture shell.' }
        $shell = $null
        $deadline = [DateTime]::UtcNow.AddSeconds(10)
        while (Test-TogleNativeSessionsActive $endpoint) {
            if ([DateTime]::UtcNow -ge $deadline) { throw 'The original fixture shell did not end.' }
            Start-Sleep -Milliseconds 100
        }
        Stop-FixtureHost $FirstHost
        $interrupted = Get-Content -Raw -LiteralPath $installed.RecordPath | ConvertFrom-Json
        $interrupted.reason = 'Checking the staged host.'
        [IO.File]::WriteAllText($installed.RecordPath, ($interrupted | ConvertTo-Json -Depth 4 -Compress))
        if ($withGate) { [IO.File]::WriteAllText($gate, $workspace) }
        Check-VerifiedWorkspace $NextClient
        if ((Request @{ action = 'host_info' }).data.revision -ne $staged.Revision -or
            (Request @{ action = 'codex_chat'; session = $successorSession }).data.draft.text -ne $successorDraft -or
            (Test-Path -LiteralPath $gate)) {
            throw "The launcher did not recover the signed update before startup (gate written: $withGate)."
        }
        $null = Set-TogleNativeHost -Endpoint $endpoint -RollbackDesktop -PassThru
        Check-VerifiedWorkspace $FirstClient
    }
    Write-Host 'The launcher recovered an interrupted desktop update before candidate startup and adopted a committed gated host without replacing its process.'

    $originalOwner = Get-TogleNativeEndpointOwner $endpoint $workspace
    $shell = (Request @{ action = 'start'; program = $env:ComSpec; args = @('/D'); folder = $workspace }).data.id
    $ui = Set-TogleNativeHost @clientOnlyUpdate
    Check-VerifiedWorkspace $ClientOnly
    if ($ui.Pending -or (Get-TogleNativeEndpointOwner $endpoint $workspace).ProcessId -ne $originalOwner.ProcessId -or
        !(Test-TogleNativeSessionsActive $endpoint)) {
        throw 'A signed client-only update replaced the host or disturbed the shell.'
    }
    Write-Host 'Signed Windows desktop delivery opened the real workspace in a hidden window without Cargo, refused an earlier incompatible client, switched a busy host when idle, and rolled back with both drafts intact.'
    Write-Host 'A client-only signed update kept the host process and shell running.'
} finally {
    $ErrorActionPreference = 'Continue'
    if ($shell) { & $FirstHost $endpoint stop $shell 2>$null | Out-Null }
    & $FirstHost $endpoint shutdown 2>$null | Out-Null
    $env:TOGLE_NATIVE_DEV_DATA = $original
    $env:LOCALAPPDATA = $originalCache
    $env:TOGLE_NATIVE_FIND_AGENTS = $originalFind
    $env:TOGLE_NATIVE_SHARE_ALL = $originalShare
}
