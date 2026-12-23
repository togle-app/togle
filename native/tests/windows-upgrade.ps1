param(
    [Parameter(Mandatory)][string] $Previous,
    [Parameter(Mandatory)][string] $Candidate,
    [Parameter(Mandatory)][string] $Ghostty,
    [string] $FixtureSigningKey,
    [switch] $RehearseBootstrap
)

$ErrorActionPreference = 'Stop'
$native = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
. (Join-Path $native 'update-windows.ps1')
$previous = (Resolve-Path -LiteralPath $Previous).Path
$candidate = (Resolve-Path -LiteralPath $Candidate).Path
$library = (Resolve-Path -LiteralPath $Ghostty).Path
if ((Get-FileHash -LiteralPath $previous).Hash -eq (Get-FileHash -LiteralPath $candidate).Hash) {
    throw 'Pass two different compatible host builds.'
}
if ($RehearseBootstrap -and !$FixtureSigningKey) { throw 'Use a disposable signing key for bootstrap rehearsal.' }
$endpoint = 'togle-native-upgrade-fixture-' + [Guid]::NewGuid().ToString('N')
$root = Join-Path ([IO.Path]::GetTempPath()) $endpoint
[IO.Directory]::CreateDirectory($root) | Out-Null
$original = $env:TOGLE_NATIVE_DEV_DATA
$originalFind, $originalShare = $env:TOGLE_NATIVE_FIND_AGENTS, $env:TOGLE_NATIVE_SHARE_ALL
$env:TOGLE_NATIVE_DEV_DATA = $root
# A release looks for the person's own agents unless this says no.
$env:TOGLE_NATIVE_FIND_AGENTS = '0'
$env:TOGLE_NATIVE_SHARE_ALL = '0'
$waiter = $null
$running = $null
$stagingProcess = $null

function Test-Request($Action) {
    $socket = [IO.Pipes.NamedPipeClientStream]::new('.', $endpoint, 'InOut')
    try {
        $socket.Connect(3000)
        $frame = @{ version = 1; action = $Action } | ConvertTo-Json -Depth 10 -Compress
        $bytes = [Text.Encoding]::UTF8.GetBytes($frame)
        $size = [BitConverter]::GetBytes([UInt32]$bytes.Length)
        $socket.Write($size, 0, $size.Length)
        $socket.Write($bytes, 0, $bytes.Length)
        $socket.Flush()
        $read = [IO.BinaryReader]::new($socket)
        $length = $read.ReadUInt32()
        [Text.Encoding]::UTF8.GetString($read.ReadBytes($length)) | ConvertFrom-Json
    } finally {
        $socket.Dispose()
    }
}

function Assert-UpdateRejected([scriptblock] $Operation, [string] $Expected) {
    try {
        & $Operation
    } catch {
        if ($_.Exception.Message -match $Expected) { return }
        throw
    }
    throw 'The fixture accepted an update that should have been refused.'
}

function Invoke-SignedNativeBootstrapFixture {
    $signer = Join-Path (Split-Path -Parent $native) 'scripts/release-key.mjs'
    $key = (Resolve-Path -LiteralPath $FixtureSigningKey).ProviderPath
    $fixtureArtifacts = "$root-bootstrap"
    $assets = Join-Path $fixtureArtifacts 'input'
    $out = Join-Path $fixtureArtifacts 'output'
    [IO.Directory]::CreateDirectory($assets) | Out-Null
    [IO.Directory]::CreateDirectory($out) | Out-Null
    Copy-Item -LiteralPath $previous -Destination (Join-Path $assets 'togle-native-host.exe')
    Copy-Item -LiteralPath $library -Destination (Join-Path $assets 'ghostty-vt.dll')
    $tag = 'v0.1.0-beta.98'
    $bundle = & (Join-Path $native 'pack-windows-host.ps1') -Tag $tag -Artifacts $assets -Output $out
    node.exe $signer sign $key $bundle | Out-Null
    if ($LASTEXITCODE) { throw 'Could not sign the Windows bootstrap bundle.' }
    node.exe $signer manifest $key $tag $out $bundle | Out-Null
    if ($LASTEXITCODE) { throw 'Could not sign the Windows bootstrap manifest.' }
    $request = @{
        SignedBundle = $bundle; ReleaseTag = $tag; Endpoint = $endpoint; PassThru = $true
        Manifest = Join-Path $out 'togle-update.json'
        Signature = Join-Path $out 'togle-update.json.sig'
    }

    Assert-UpdateRejected { Set-TogleNativeHost @request } 'requires an installed trusted Native host'
    $request.Bootstrap = $true
    $previousWork = Join-Path $root 'existing-workspace.txt'
    [IO.File]::WriteAllText($previousWork, 'Keep this workspace')
    try {
        Assert-UpdateRejected { Set-TogleNativeHost @request } 'requires an empty workspace directory'
        if ([IO.File]::ReadAllText($previousWork) -ne 'Keep this workspace') {
            throw 'Bootstrap changed the populated workspace.'
        }
    } finally {
        [IO.File]::Delete($previousWork)
    }

    $legacyCache = Join-Path $native ("target/dev-launch/hosts/" + (Get-TogleNativeEndpointKey $endpoint))
    if (Test-Path -LiteralPath $legacyCache) { throw 'The disposable legacy cache path already exists.' }
    [IO.Directory]::CreateDirectory($legacyCache) | Out-Null
    $legacyArtifact = Join-Path $legacyCache 'leftover-host.txt'
    [IO.File]::WriteAllText($legacyArtifact, 'Keep the earlier cache')
    try {
        Assert-UpdateRejected { Set-TogleNativeHost @request } 'artifacts in an earlier Native Dev host cache'
        if ([IO.File]::ReadAllText($legacyArtifact) -ne 'Keep the earlier cache') {
            throw 'Bootstrap changed the earlier host cache without a record.'
        }
    } finally {
        [IO.File]::Delete($legacyArtifact)
        [IO.Directory]::Delete($legacyCache)
    }

    $validSignature = [IO.File]::ReadAllBytes($request.Signature)
    $changedSignature = [byte[]]$validSignature.Clone()
    $changedSignature[0] = $changedSignature[0] -bxor 1
    [IO.File]::WriteAllBytes($request.Signature, $changedSignature)
    try {
        Assert-UpdateRejected { Set-TogleNativeHost @request } 'Signature verification failed'
    } finally {
        [IO.File]::WriteAllBytes($request.Signature, $validSignature)
    }

    $wrongTag = 'v0.1.0-beta.97'
    $renamed = Join-Path $out ([IO.Path]::GetFileName($bundle).Replace($tag.Substring(1), $wrongTag.Substring(1)))
    Copy-Item -LiteralPath $bundle -Destination $renamed
    $wrongRelease = $request.Clone()
    $wrongRelease.SignedBundle = $renamed
    $wrongRelease.ReleaseTag = $wrongTag
    Assert-UpdateRejected { Set-TogleNativeHost @wrongRelease } 'does not describe this Native host bundle and tag'

    $changed = Join-Path $out 'changed'
    [IO.Directory]::CreateDirectory($changed) | Out-Null
    $modified = Join-Path $changed ([IO.Path]::GetFileName($bundle))
    Copy-Item -LiteralPath $bundle -Destination $modified
    $stream = [IO.File]::Open($modified, 'Append', 'Write', 'None')
    try { $stream.WriteByte(1) } finally { $stream.Dispose() }
    $modifiedRelease = $request.Clone()
    $modifiedRelease.SignedBundle = $modified
    Assert-UpdateRejected { Set-TogleNativeHost @modifiedRelease } 'does not match the signed release manifest'

    if ((Get-TogleNativeEndpointOwner $endpoint $root).Listening -or
        (Test-Path -LiteralPath (Join-Path $root 'host.lock'))) {
        throw 'An unauthenticated Windows bootstrap started a host.'
    }
    $installed = Set-TogleNativeHost @request
    $status = (Test-Request @{ action = 'host_info' }).data
    $owner = Get-TogleNativeEndpointOwner $endpoint $root
    if ($installed.Pending -or $installed.Revision -ne $status.revision -or $status.staged -or !$owner.WorkspaceMatches) {
        throw 'The signed first Windows host did not become active in the selected workspace.'
    }
    Assert-UpdateRejected { Set-TogleNativeHost @request } 'requires an unused endpoint'
    if ((Get-TogleNativeEndpointOwner $endpoint $root).ProcessId -ne $owner.ProcessId) {
        throw 'A repeated bootstrap replaced the running fixture host.'
    }
    Write-Host 'Windows first install passed pinned verification. Populated workspaces, earlier caches, altered signatures, wrong tags and changed archives were refused before a host started.'
    @{ Installed = $installed; Request = $request }
}

function Test-SignedNativeUpgrade([string] $RecordPath, [string] $ExpectedRevision) {
    $signer = Join-Path (Split-Path -Parent $native) 'scripts/release-key.mjs'
    $key = (Resolve-Path -LiteralPath $FixtureSigningKey).ProviderPath
    $assets = Join-Path $root 'signed-input'
    $out = Join-Path $root 'signed-output'
    [IO.Directory]::CreateDirectory($assets) | Out-Null
    [IO.Directory]::CreateDirectory($out) | Out-Null
    Copy-Item -LiteralPath $candidate -Destination (Join-Path $assets 'togle-native-host.exe')
    Copy-Item -LiteralPath $library -Destination (Join-Path $assets 'ghostty-vt.dll')
    $tag = 'v0.1.0-beta.99'
    $bundle = & (Join-Path $native 'pack-windows-host.ps1') -Tag $tag -Artifacts $assets -Output $out
    $name = [IO.Path]::GetFileName($bundle)
    $manifest = Join-Path $out 'togle-update.json'
    $signature = Join-Path $out 'togle-update.json.sig'
    $cache = Split-Path -Parent $RecordPath
    $initialHash = (Get-FileHash -LiteralPath $RecordPath).Hash
    $initialFolders = @(Get-ChildItem -LiteralPath $cache -Directory).Count

    function Sign-FixtureBundle([string] $Asset) {
        node.exe $signer sign $key $Asset | Out-Null
        if ($LASTEXITCODE) { throw 'Could not sign the Windows fixture bundle.' }
        node.exe $signer manifest $key $tag $out $Asset | Out-Null
        if ($LASTEXITCODE) { throw 'Could not sign the Windows fixture manifest.' }
    }

    function Invoke-FixtureBundle([string] $Asset, [string] $ExpectedTag = $tag) {
        $update = @{
            SignedBundle = $Asset; ReleaseTag = $ExpectedTag; Manifest = $manifest
            Signature = $signature; Endpoint = $endpoint; PassThru = $true
        }
        Set-TogleNativeHost @update
    }

    function Assert-BundleRejected([string] $Asset, [string] $Expected, [string] $ExpectedTag = $tag) {
        Assert-UpdateRejected { Invoke-FixtureBundle $Asset $ExpectedTag } $Expected
        if ((Get-FileHash -LiteralPath $RecordPath).Hash -ne $initialHash -or
            @(Get-ChildItem -LiteralPath $cache -Directory).Count -ne $initialFolders -or
            (Test-Path -LiteralPath (Join-Path $cache 'validating')) -or
            (Test-Request @{ action = 'host_info' }).data.revision -ne $ExpectedRevision) {
            throw 'Rejecting a Windows bundle changed the active host or its staged update.'
        }
    }

    Sign-FixtureBundle $bundle
    $changed = Join-Path $out 'changed'
    [IO.Directory]::CreateDirectory($changed) | Out-Null
    $tampered = Join-Path $changed $name
    Copy-Item -LiteralPath $bundle -Destination $tampered
    $stream = [IO.File]::Open($tampered, 'Open', 'ReadWrite', 'None')
    try {
        $stream.Position = 12
        $byte = $stream.ReadByte()
        $stream.Position = 12
        $stream.WriteByte([byte]($byte -bxor 1))
    } finally {
        $stream.Dispose()
    }
    Assert-BundleRejected $tampered 'Signature verification failed'

    $wrongTag = 'v0.1.0-beta.98'
    $mislabeled = Join-Path $changed ($name.Replace($tag.Substring(1), $wrongTag.Substring(1)))
    Copy-Item -LiteralPath $bundle -Destination $mislabeled
    Assert-BundleRejected $mislabeled 'Signature verification failed' $wrongTag

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $extra = Join-Path $out 'extra-file'
    [IO.Directory]::CreateDirectory($extra) | Out-Null
    $invalid = Join-Path $extra $name
    $archive = [IO.Compression.ZipFile]::Open($invalid, 'Create')
    try {
        foreach ($entry in 'togle-native-host.exe', 'ghostty-vt.dll', '../unexpected.txt') {
            $stream = $archive.CreateEntry($entry).Open()
            try { $stream.WriteByte(1) } finally { $stream.Dispose() }
        }
    } finally {
        $archive.Dispose()
    }
    Sign-FixtureBundle $invalid
    Assert-BundleRejected $invalid 'must contain only the Native host and Ghostty library'
    if (Test-Path -LiteralPath (Join-Path $cache 'unexpected.txt')) { throw 'The ZIP wrote outside its staging folder.' }

    Sign-FixtureBundle $bundle
    $shell = (Test-Request @{ action = 'start'; program = $env:ComSpec; args = @('/D'); folder = $root }).data
    if (!$shell.id) { throw 'The signed update fixture shell did not start.' }
    try {
        $staged = Invoke-FixtureBundle $bundle
        if (!$staged.Pending -or (Test-Request @{ action = 'host_info' }).data.revision -ne $ExpectedRevision) {
            throw 'A signed upgrade did not wait for the active shell.'
        }
    } finally {
        & $previous $endpoint stop $shell.id
    }
    $deadline = [DateTime]::UtcNow.AddSeconds(20)
    do {
        $activated = Set-TogleNativeHost -Endpoint $endpoint -ResumeRevision $staged.Revision -PassThru
        if ($activated.Pending) { Start-Sleep -Milliseconds 200 }
    } while ($activated.Pending -and [DateTime]::UtcNow -lt $deadline)
    $status = (Test-Request @{ action = 'host_info' }).data
    if ($activated.Pending -or $status.revision -ne $staged.Revision -or $status.staged) {
        throw 'The validated signed Windows host did not become active.'
    }
    Set-TogleNativeHost -Executable $candidate -Library $library -Endpoint $endpoint -Rollback
    if ((Test-Request @{ action = 'host_info' }).data.revision -ne $ExpectedRevision) {
        throw 'Rollback after the signed Windows upgrade did not restore the previous revision.'
    }
    Write-Host 'The signed Windows bundle waited for an active shell, upgraded and rolled back. Altered, mistagged and extra-file bundles were rejected.'
}

try {
    $installed = if ($RehearseBootstrap) {
        $bootstrapped = Invoke-SignedNativeBootstrapFixture
        $bootstrapped.Installed
    } else {
        Set-TogleNativeHost -Executable $previous -Library $library -Endpoint $endpoint -PassThru
    }
    $first = (Test-Request @{ action = 'host_info' }).data.revision
    $initialOwner = Get-TogleNativeEndpointOwner $endpoint $root
    $initialRecord = (Get-FileHash -LiteralPath $installed.RecordPath).Hash
    Set-TogleNativeHost -Executable $candidate -Library $library -Endpoint $endpoint -PrepareReload
    if ((Get-TogleNativeHostInfo $endpoint).revision -ne $first -or
        (Get-TogleNativeEndpointOwner $endpoint $root).ProcessId -ne $initialOwner.ProcessId -or
        (Get-FileHash -LiteralPath $installed.RecordPath).Hash -ne $initialRecord) {
        throw 'Preparing a watched Dev build replaced the existing host or modified its record.'
    }
    $saved = (Test-Request @{ action = 'save_task'; title = 'Native upgrade fixture'; notes = 'Before upgrade'; done = $false }).data
    $profile = Test-Request @{ action = 'save_profile'; provider = 'codex'; name = 'Company upgrade fixture' }
    if ($profile.result -ne 'profile') { throw 'Could not save the fixture profile.' }
    $job = Test-Request @{ action = 'save_scheduled_job'; schedule = @{
        title = 'Check fixture mail'; instructions = 'Inspect the disposable fixture inbox.'
        profile = $profile.data.id; folder = $root; first_day = [DateTime]::UtcNow.AddDays(2).ToString('yyyy-MM-dd')
        time = '09:00'; timezone = 'UTC'; repeat = 'weekdays'; service = 'email'
    }}
    if ($job.result -ne 'scheduled_job' -or $job.data.enabled) { throw 'Could not save the paused fixture job.' }
    function Assert-ProfileAndSchedule([string] $Name) {
        $inventory = (Test-Request @{ action = 'local_setup' }).data
        $savedProfile = $inventory.profiles | Where-Object { $_.provider -eq 'codex' -and $_.id -eq $profile.data.id }
        if ($savedProfile.name -ne $Name) { throw 'The account profile changed during the switch.' }
        $schedules = (Test-Request @{ action = 'scheduled_jobs' }).data
        $savedJob = $schedules.jobs | Where-Object { $_.id -eq $job.data.id }
        if (!$savedJob -or $savedJob.schedule.profile -ne $profile.data.id -or $savedJob.schedule.service -ne 'email' -or
            $savedJob.next_at -ne $job.data.next_at -or $savedJob.enabled -or $savedJob.latest) {
            throw 'The switch changed the scheduled job or its profile.'
        }
    }
    if ($FixtureSigningKey) {
        Test-SignedNativeUpgrade $installed.RecordPath $first
        Assert-ProfileAndSchedule 'Company upgrade fixture'
        if ((Test-Request @{ action = 'tasks' }).data[0].id -ne $saved.id) {
            throw 'The signed switch did not preserve the fixture task.'
        }
    }
    $running = (Test-Request @{ action = 'start'; program = $env:ComSpec; args = @('/D'); folder = $root }).data
    if (!$running.id -or !$saved.id) { throw 'Could not create the upgrade fixture.' }
    if (!(Test-TogleNativeSessionsActive $endpoint)) { throw 'The idle check missed the active shell.' }
    $legacyRecord = Get-Content -Raw -LiteralPath $installed.RecordPath | ConvertFrom-Json
    $legacyRecord.PSObject.Properties.Remove('workspace')
    [IO.File]::WriteAllText($installed.RecordPath, ($legacyRecord | ConvertTo-Json -Compress))
    $legacyRecordHash = (Get-FileHash -LiteralPath $installed.RecordPath).Hash
    $env:TOGLE_NATIVE_DEV_DATA = Join-Path $root 'other-workspace'
    Assert-UpdateRejected {
        Set-TogleNativeHost -Executable $candidate -Library $library -Endpoint $endpoint
    } 'different Native Dev workspace'
    if ((Get-FileHash -LiteralPath $installed.RecordPath).Hash -ne $legacyRecordHash -or
        (Test-Request @{ action = 'host_info' }).data.revision -ne $first -or !(Test-TogleNativeSessionsActive $endpoint)) {
        throw 'Rejecting a different workspace changed the legacy record or live shell.'
    }
    $env:TOGLE_NATIVE_DEV_DATA = Join-Path $root '.'
    $linkPath = Join-Path $root 'task-links.json'
    $links = '{"1":{"version":1,"sessions":[17]}}'
    [IO.File]::WriteAllText($linkPath, $links)
    $pending = Set-TogleNativeHost -Executable $candidate -Library $library -Endpoint $endpoint -PassThru
    if (!$pending.Pending -or $pending.Reason -notmatch 'active sessions') { throw 'The staged update did not report the busy host.' }
    $record = Get-Content -LiteralPath $pending.RecordPath -Raw | ConvertFrom-Json
    if ($record.pending -ne $pending.Revision -or $record.current -ne $first -or
        $record.reason -ne $pending.Reason -or $record.workspace -ne $root) {
        throw 'The pending revision was not bound to the verified legacy workspace.'
    }
    $boundRecordHash = (Get-FileHash -LiteralPath $pending.RecordPath).Hash
    $env:TOGLE_NATIVE_DEV_DATA = Join-Path $root 'other-workspace'
    Assert-UpdateRejected {
        Set-TogleNativeHost -Endpoint $endpoint -ResumeRevision $pending.Revision
    } 'different Native Dev workspace'
    if ((Get-FileHash -LiteralPath $pending.RecordPath).Hash -ne $boundRecordHash) {
        throw 'A resume from another workspace changed the bound pending update.'
    }
    $env:TOGLE_NATIVE_DEV_DATA = $root
    $closed = Start-Process -FilePath $env:ComSpec -ArgumentList @('/d', '/c', 'exit') -WindowStyle Hidden -PassThru
    try {
        $closed.WaitForExit()
        if (Wait-TogleNativeHost -Endpoint $endpoint -Revision $pending.Revision -Window $closed) {
            throw 'A closed window continued polling the staged update.'
        }
    } finally {
        $closed.Dispose()
    }
    Set-TogleNativeHost -Executable $previous -Library $library -Endpoint $endpoint
    $superseded = Set-TogleNativeHost -Endpoint $endpoint -ResumeRevision $pending.Revision -PassThru
    if (!$superseded.Superseded -or $superseded.Pending) { throw 'A superseded update could still replace the live host.' }
    $pending = Set-TogleNativeHost -Executable $candidate -Library $library -Endpoint $endpoint -PassThru
    $waiter = Start-Job -ScriptBlock {
        param($Updater, $Endpoint, $Revision)
        $ErrorActionPreference = 'Stop'
        . $Updater
        Wait-TogleNativeHost -Endpoint $Endpoint -Revision $Revision -PollSeconds 1
    } -ArgumentList (Join-Path $native 'update-windows.ps1'), $endpoint, $pending.Revision
    if (Wait-Job -Job $waiter -Timeout 3) { throw 'The update completed while the fixture shell still owned its session.' }
    if ((Test-Request @{ action = 'host_info' }).data.revision -ne $first) { throw 'Upgrade replaced a busy host.' }
    & $previous $endpoint stop $running.id
    if ($LASTEXITCODE -ne 0) { throw 'Could not stop fixture shell.' }
    if (!(Wait-Job -Job $waiter -Timeout 30) -or $waiter.State -ne 'Completed') {
        Receive-Job -Job $waiter
        throw 'The waiting update did not activate after the host became idle.'
    }
    $completed = Receive-Job -Job $waiter
    if ($completed.Pending -or $completed.Superseded -or $completed.Revision -ne $pending.Revision) {
        throw 'The waiting update did not keep the staged revision.'
    }
    $active = (Test-Request @{ action = 'host_info' }).data
    if ($active.revision -eq $first -or $active.staged) { throw 'The new host did not activate.' }
    $upgraded = (Test-Request @{ action = 'tasks' }).data | Select-Object -First 1
    if ($upgraded.id -ne $saved.id -or $upgraded.notes -ne 'Before upgrade' -or $upgraded.sessions[0] -ne 17) {
        throw 'The upgraded host lost task data.'
    }
    Assert-ProfileAndSchedule 'Company upgrade fixture'
    Set-TogleNativeHost -Executable $candidate -Library $library -Endpoint $endpoint -Rollback
    if ((Test-Request @{ action = 'host_info' }).data.revision -ne $first) { throw 'Rollback did not restore the prior host.' }
    $rolledBack = (Test-Request @{ action = 'tasks' }).data | Select-Object -First 1
    $edit = Test-Request @{ action = 'save_task'; id = $rolledBack.id; version = $rolledBack.version;
        title = $rolledBack.title; notes = 'Edited after rollback'; done = $false }
    if ($edit.result -ne 'task' -or [IO.File]::ReadAllText($linkPath) -ne $links) {
        throw 'Rollback could not update the task while preserving its links.'
    }
    Assert-ProfileAndSchedule 'Company upgrade fixture'
    $renamed = Test-Request @{ action = 'save_profile'; provider = 'codex'; id = $profile.data.id; name = 'Company renamed in rollback' }
    if ($renamed.result -ne 'profile') { throw 'Rollback could not update the profile label.' }
    Set-TogleNativeHost -Executable $candidate -Library $library -Endpoint $endpoint
    $returned = (Test-Request @{ action = 'tasks' }).data | Select-Object -First 1
    if ($returned.notes -ne 'Edited after rollback' -or $returned.sessions[0] -ne 17) {
        throw 'Re-upgrade lost changes made during rollback.'
    }
    Assert-ProfileAndSchedule 'Company renamed in rollback'
    & $candidate $endpoint shutdown
    if ($LASTEXITCODE) { throw 'Could not stop the original fixture before copying.' }
    $deadline = [DateTime]::UtcNow.AddSeconds(5)
    $ErrorActionPreference = 'Continue'
    do {
        Start-Sleep -Milliseconds 100
        & $candidate $endpoint status 2>$null | Out-Null
        $stopped = $LASTEXITCODE -ne 0
    } until ($stopped -or [DateTime]::UtcNow -ge $deadline)
    $ErrorActionPreference = 'Stop'
    if (!$stopped) { throw 'The original fixture is still shutting down.' }
    if ($RehearseBootstrap) {
        $bootstrapRequest = $bootstrapped.Request
        $savedRecordHash = (Get-FileHash -LiteralPath $installed.RecordPath).Hash
        Assert-UpdateRejected { Set-TogleNativeHost @bootstrapRequest } 'requires an unused endpoint'
        if ((Get-FileHash -LiteralPath $installed.RecordPath).Hash -ne $savedRecordHash -or
            (Get-TogleNativeEndpointOwner $endpoint $root).Listening) {
            throw 'A repeated bootstrap changed the stopped fixture installation.'
        }
    }
    $copy = Join-Path $root 'workspace-copy.json'
    $exported = & $candidate $endpoint export-workspace $copy | ConvertFrom-Json
    if ($LASTEXITCODE -or $exported.tasks -ne 1 -or $exported.links -ne 1 -or $exported.schedules -ne 1) {
        throw 'The exported workspace did not contain the fixture records.'
    }
    $originalHash = (Get-FileHash -LiteralPath (Join-Path $root 'workspace.json')).Hash
    $clone = Join-Path $root 'copy-rehearsal'
    [IO.Directory]::CreateDirectory($clone) | Out-Null
    $gate = Join-Path (Split-Path -Parent $installed.RecordPath) 'validating'
    [IO.File]::WriteAllText($gate, $root)
    $env:TOGLE_NATIVE_DEV_DATA = $clone
    Assert-UpdateRejected {
        Set-TogleNativeHost -Executable $candidate -Library $library -Endpoint $endpoint
    } 'original Native Dev workspace'
    if ([IO.File]::ReadAllText($gate) -ne $root) { throw 'The wrong workspace changed the validation gate.' }

    $savedEnvironment = @{
        TOGLE_GHOSTTY_VT = $env:TOGLE_GHOSTTY_VT
        TOGLE_NATIVE_HOST_REVISION = $env:TOGLE_NATIVE_HOST_REVISION
        TOGLE_NATIVE_UPDATE_GATE = $env:TOGLE_NATIVE_UPDATE_GATE
    }
    $env:TOGLE_NATIVE_DEV_DATA = $root
    try {
        $env:TOGLE_GHOSTTY_VT = $library
        $env:TOGLE_NATIVE_HOST_REVISION = $first
        $env:TOGLE_NATIVE_UPDATE_GATE = $gate
        $stagingProcess = Start-Process -FilePath $previous -ArgumentList $endpoint,'serve' -WindowStyle Hidden -PassThru
    } finally {
        foreach ($entry in $savedEnvironment.GetEnumerator()) {
            [Environment]::SetEnvironmentVariable($entry.Key, $entry.Value, 'Process')
        }
    }
    $deadline = [DateTime]::UtcNow.AddSeconds(5)
    do {
        $owner = Get-TogleNativeEndpointOwner $endpoint $root
        if ($stagingProcess.HasExited -or [DateTime]::UtcNow -ge $deadline) {
            throw 'The interrupted candidate fixture did not start.'
        }
    } until ($owner.ProcessId -eq $stagingProcess.Id -and $owner.WorkspaceMatches)
    if (!(Test-Request @{ action = 'host_info' }).data.staged) { throw 'The interrupted candidate opened the gate.' }
    $adopted = Set-TogleNativeHost -Executable $previous -Library $library -Endpoint $endpoint -PassThru
    $adoptedRecord = Get-Content -Raw -LiteralPath $adopted.RecordPath | ConvertFrom-Json
    if ($adopted.Pending -or $adoptedRecord.current -ne $first -or $adoptedRecord.previous -ne $active.revision -or
        $adoptedRecord.workspace -ne $root -or (Test-Path -LiteralPath $gate) -or $stagingProcess.HasExited) {
        throw 'The original workspace could not adopt its validated candidate and keep its rollback.'
    }
    & $previous $endpoint shutdown
    if ($LASTEXITCODE -or !$stagingProcess.WaitForExit(5000)) { throw 'The adopted fixture did not stop.' }
    $stagingProcess.Dispose()
    $stagingProcess = $null

    $profileDirectory = "codex/$($profile.data.id)"
    [IO.Directory]::CreateDirectory((Join-Path $clone $profileDirectory)) | Out-Null
    Copy-Item -LiteralPath (Join-Path $root "$profileDirectory/togle-profile.json") -Destination (Join-Path $clone "$profileDirectory/togle-profile.json")
    $env:TOGLE_NATIVE_DEV_DATA = $clone
    $preview = & $candidate $endpoint restore-workspace $copy --preview | ConvertFrom-Json
    if ($LASTEXITCODE -or $preview.links -ne 1 -or (Test-Path -LiteralPath (Join-Path $clone 'workspace.json'))) {
        throw 'Workspace preview did not leave the target empty.'
    }
    & $candidate $endpoint restore-workspace $copy --apply | Out-Null
    if ($LASTEXITCODE) { throw 'Could not restore the copy.' }
    $legacyProfiles = Join-Path $root 'copied-legacy-profiles.json'
    [IO.File]::WriteAllText($legacyProfiles, ('{"profiles":[{"id":"codex-p-0123456789abcdef0123","agent":"codex",' +
        '"name":"Legacy Company","directory":"original configuration directory"}],"defaultNames":{"codex":"Legacy Personal"}}'))
    $profilePreview = & $candidate $endpoint import-agent-profiles $legacyProfiles --preview | ConvertFrom-Json
    if ($LASTEXITCODE -or $profilePreview.new.Count -ne 2 -or $profilePreview.applied) {
        throw 'Could not preview the copied account names.'
    }
    $imported = & $candidate $endpoint import-agent-profiles $legacyProfiles --apply | ConvertFrom-Json
    $again = & $candidate $endpoint import-agent-profiles $legacyProfiles --apply | ConvertFrom-Json
    if ($LASTEXITCODE -or !$imported.applied -or $again.new.Count -ne 0 -or $again.existing.Count -ne 2) {
        throw 'The copied account names did not import idempotently.'
    }
    $legacySchedule = Join-Path $root 'copied-legacy-schedules.json'
    $nextLegacy = [DateTimeOffset]::UtcNow.AddDays(3)
    $legacyFile = @{
        format = 'togle-legacy-schedules-1'
        needs_review = 1
        schedules = @(@{
            id = '0123456789abcdef01234567'
            due = $nextLegacy.ToUnixTimeSeconds()
            schedule = @{
                title = 'Legacy project review'; instructions = 'Review the fixture project.'
                profile = 'codex-p-0123456789abcdef0123'; folder = $root
                first_day = $nextLegacy.ToString('yyyy-MM-dd'); time = '09:00'; timezone = 'UTC'; repeat = 'weekdays'
            }
        })
    }
    [IO.File]::WriteAllText($legacySchedule, ($legacyFile | ConvertTo-Json -Depth 8 -Compress))
    $schedulePreview = & $candidate $endpoint import-legacy-schedules $legacySchedule --preview | ConvertFrom-Json
    if ($LASTEXITCODE -or $schedulePreview.new -ne 1 -or $schedulePreview.needs_review -ne 1 -or $schedulePreview.applied) {
        throw 'The legacy schedule preview did not preserve the local job and flag the unmapped one.'
    }
    $taken = & $candidate $endpoint import-legacy-schedules $legacySchedule --apply | ConvertFrom-Json
    $unchanged = & $candidate $endpoint import-legacy-schedules $legacySchedule --apply | ConvertFrom-Json
    if ($LASTEXITCODE -or $taken.new -ne 1 -or $unchanged.new -ne 0 -or $unchanged.existing -ne 1) {
        throw 'The copied legacy schedule did not import idempotently.'
    }
    $conversation = Join-Path $root 'copied-conversation.json'
    $messages = @(@{id = 'original-message'; user = $true; text = 'Check the copied project.'}) + @(
        1..300 | ForEach-Object {
            @{id = "archive-$_"; user = $_ % 2 -eq 0; text = ('The fixture keeps a long conversation readable. ' * 20)}
        }
    )
    $chatFile = @{
        format = 'togle-legacy-conversation-1'
        source = @{ provider = 'codex'; profile = 'codex-p-0123456789abcdef0123'; thread = 'fixture-thread' }
        title = 'Exported planning conversation'; folder = $root; draft = 'Saved local draft'
        messages = $messages
        unsent = @(@{id = 12; state = 'sending'; text = 'Delivery was uncertain'})
    }
    [IO.File]::WriteAllText($conversation, ($chatFile | ConvertTo-Json -Depth 8 -Compress))
    $chatPreview = & $candidate $endpoint import-legacy-conversation $conversation --preview | ConvertFrom-Json
    if ($LASTEXITCODE -or $chatPreview.applied -or $chatPreview.messages -ne $messages.Count -or
        (Test-Path -LiteralPath (Join-Path $clone 'imported-conversations'))) {
        throw 'The Chat preview changed the target.'
    }
    $chatApplied = & $candidate $endpoint import-legacy-conversation $conversation --apply | ConvertFrom-Json
    if ($LASTEXITCODE -or !$chatApplied.applied -or $chatApplied.session -ne $chatPreview.session) {
        throw 'The imported Chat lost its stable session ID.'
    }
    Set-TogleNativeHost -Executable $previous -Library $library -Endpoint $endpoint
    if ((Test-Request @{ action = 'host_info' }).data.revision -ne $first) {
        throw 'The compatible previous build could not open the workspace with an imported conversation.'
    }
    Set-TogleNativeHost -Executable $candidate -Library $library -Endpoint $endpoint
    $copied = (Test-Request @{ action = 'tasks' }).data | Select-Object -First 1
    if ($copied.id -ne $saved.id -or $copied.notes -ne 'Edited after rollback' -or $copied.sessions[0] -ne 17) {
        throw 'The copy lost a task, its link or the edit made before export.'
    }
    Assert-ProfileAndSchedule 'Company renamed in rollback'
    $restoredChat = (Test-Request @{ action = 'codex_chat'; session = $chatApplied.session }).data
    if ($restoredChat.ready -or !$restoredChat.earlier -or $restoredChat.messages[-1].id -ne 'archive-300' -or
        $restoredChat.queued[0].state -ne 'unconfirmed' -or $restoredChat.draft.text -ne 'Saved local draft') {
        throw 'The archived conversation did not preserve its history, draft and uncertain delivery.'
    }
    $page = $restoredChat
    $at = $messages.Count
    while ($page.messages.Count -gt 0) {
        for ($i = $page.messages.Count - 1; $i -ge 0; $i--) {
            $at--
            if ($at -lt 0 -or $page.messages[$i].id -ne $messages[$at].id) {
                throw 'The archived Chat history changed order while paging.'
            }
        }
        if (!$page.earlier) { break }
        $response = Test-Request @{action = 'earlier_chat'; session = $chatApplied.session; before = $page.messages[0].id}
        if ($response.result -ne 'earlier_chat') { throw 'Could not load the previous archived Chat page.' }
        $page = $response.data
    }
    if ($at -ne 0) { throw 'Archived Chat lost earlier messages during the switch.' }
    $legacyTasks = Join-Path $root 'copied-legacy-tasks.md'
    [IO.File]::WriteAllText($legacyTasks, '- [ ] Review copied Chat <!-- togle:task=codex-p-0123456789abcdef0123:fixture-thread -->')
    $importedTasks = Test-Request @{action = 'import_markdown_tasks'; source = $legacyTasks; apply = $true}
    if ($importedTasks.result -ne 'task_import') { throw 'Could not import the task linked to the copied conversation.' }
    $linkedImport = (Test-Request @{action = 'tasks'}).data | Where-Object title -eq 'Review copied Chat'
    if ($linkedImport.sessions.Count -ne 1 -or $linkedImport.sessions[0] -ne $chatApplied.session) {
        throw 'The legacy task did not reconnect to the matching profile and conversation.'
    }
    $legacyJob = (Test-Request @{ action = 'scheduled_jobs' }).data.jobs | Where-Object { $_.schedule.title -eq 'Legacy project review' }
    if (!$legacyJob -or $legacyJob.enabled -or $legacyJob.latest -or $legacyJob.schedule.profile -ne 'codex-p-0123456789abcdef0123') {
        throw 'An imported schedule ran or changed its assigned profile.'
    }
    $inventory = (Test-Request @{ action = 'local_setup' }).data.profiles
    if (!($inventory | Where-Object { $_.id -eq 'codex' -and $_.name -eq 'Legacy Personal' }) -or
        !($inventory | Where-Object { $_.id -eq 'codex-p-0123456789abcdef0123' -and $_.name -eq 'Legacy Company' })) {
        throw 'The copied account names or IDs changed during import.'
    }
    if ((Get-FileHash -LiteralPath (Join-Path $root 'workspace.json')).Hash -ne $originalHash) {
        throw 'Restoring the copy changed the source workspace.'
    }
    Write-Host 'Windows Native Dev activated the staged update when the shell closed and preserved the task link, profile and paused schedule through rollback.'
    Write-Host 'An older record adopted its verified workspace. Other workspaces could not take over the live host or clear its validation gate. The original workspace recovered the gated process and its rollback.'
    Write-Host 'The workspace copy preserved task IDs and links. Legacy account names, the paused schedule and an archived conversation survived the switch.'
    Write-Host 'All 301 archived Chat messages loaded in order, and the copied task opened the matching conversation.'
} finally {
    $ErrorActionPreference = 'Continue'
    if ($waiter) { Remove-Job -Job $waiter -Force }
    if ($running.id) { & $candidate $endpoint stop $running.id 2>$null | Out-Null }
    & $candidate $endpoint shutdown 2>$null | Out-Null
    if ($stagingProcess) { $stagingProcess.Dispose() }
    $env:TOGLE_NATIVE_DEV_DATA = $original
    $env:TOGLE_NATIVE_FIND_AGENTS = $originalFind
    $env:TOGLE_NATIVE_SHARE_ALL = $originalShare
}
