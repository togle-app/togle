function Test-TogleNativeSessionsActive([string] $Endpoint) {
    $pipe = [IO.Pipes.NamedPipeClientStream]::new('.', $Endpoint, 'InOut', 'Asynchronous')
    $until = [DateTime]::UtcNow.AddSeconds(2)
    try {
        function Read-UpdateBytes([int] $Count) {
            $bytes = [byte[]]::new($Count)
            $offset = 0
            while ($offset -lt $Count) {
                $read = $pipe.ReadAsync($bytes, $offset, $Count - $offset)
                $remaining = [int]($until - [DateTime]::UtcNow).TotalMilliseconds
                if ($remaining -le 0 -or !$read.Wait($remaining) -or !$read.Result) {
                    throw 'The host did not reply to the session check.'
                }
                $offset += $read.Result
            }
            ,$bytes
        }
        $pipe.Connect(250)
        $request = [Text.Encoding]::UTF8.GetBytes('{"version":1,"action":{"action":"list"}}')
        $header = [BitConverter]::GetBytes([uint32]$request.Length)
        $pipe.Write($header, 0, $header.Length)
        $pipe.Write($request, 0, $request.Length)
        $pipe.Flush()
        $size = [BitConverter]::ToUInt32((Read-UpdateBytes 4), 0)
        if ($size -eq 0 -or $size -gt 512KB) { return $false }
        $reply = [Text.Encoding]::UTF8.GetString((Read-UpdateBytes $size)) | ConvertFrom-Json
        return ($reply.result -eq 'sessions' -and @($reply.data | Where-Object { !$_.ended }).Count -gt 0)
    } catch {
        return $false
    } finally {
        $pipe.Dispose()
    }
}

function Set-TogleNativeHost {
    [CmdletBinding(DefaultParameterSetName = 'Install')]
    param(
        [Parameter(Mandatory, ParameterSetName = 'Install')][string] $Executable,
        [Parameter(Mandatory, ParameterSetName = 'Install')][string] $Library,
        [Parameter(Mandatory, ParameterSetName = 'Resume')]
        [ValidatePattern('^[a-f0-9]{64}-[a-f0-9]{64}$')][string] $ResumeRevision,
        [Parameter(Mandatory)][string] $Endpoint,
        [Parameter(ParameterSetName = 'Install')][switch] $Rollback,
        [switch] $PassThru
    )

    $ErrorActionPreference = 'Stop'
    if ($Endpoint -notmatch '^[a-zA-Z0-9-]{1,180}$') { throw 'Invalid Native Dev endpoint.' }
    $digest = [Security.Cryptography.SHA256]::Create()
    try {
        $endpointBytes = $digest.ComputeHash([Text.Encoding]::UTF8.GetBytes($Endpoint))
    } finally {
        $digest.Dispose()
    }
    $endpointKey = [BitConverter]::ToString($endpointBytes, 0, 12).Replace('-', '').ToLowerInvariant()
    $legacyBase = Join-Path $PSScriptRoot "target/dev-launch/hosts/$endpointKey"
    $base = Join-Path $env:LOCALAPPDATA "togle-native-build/hosts/$endpointKey"
    [IO.Directory]::CreateDirectory($base) | Out-Null
    $recordPath = Join-Path $base 'revision.json'
    $gate = Join-Path $base 'validating'
    $limit = [DateTime]::UtcNow.AddSeconds(20)
    $lock = $null
    $record = $null
    while (!$lock) {
        try {
            $lock = [IO.File]::Open((Join-Path $base 'update.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
        } catch [IO.IOException] {
            if (($_.Exception.HResult -band 0xffff) -notin 32, 33 -or [DateTime]::UtcNow -ge $limit) { throw }
            Start-Sleep -Milliseconds 125
        }
    }
    try {
        function Get-VersionDirectory([string] $Id, [string] $Root) {
            if ($Id -notmatch '^[a-f0-9]{64}-[a-f0-9]{64}$') { throw 'Invalid Native Dev revision.' }
            $parts = $Id -split '-', 2
            Join-Path $Root ($parts[0].Substring(0, 20) + '-' + $parts[1].Substring(0, 20))
        }
        $record = if (Test-Path -LiteralPath $recordPath) {
            Get-Content -Raw -LiteralPath $recordPath | ConvertFrom-Json
        } elseif (!$ResumeRevision -and (Test-Path -LiteralPath (Join-Path $legacyBase 'revision.json'))) {
            Get-Content -Raw -LiteralPath (Join-Path $legacyBase 'revision.json') | ConvertFrom-Json
        }
        function Save-NativeUpdateRecord([string] $Current, [string] $Previous, [string] $Pending, [string] $Reason) {
            $state = @{ current = $Current; previous = $Previous; pending = $Pending; reason = $Reason }
            $stage = Join-Path $base ([IO.Path]::GetRandomFileName())
            try {
                [IO.File]::WriteAllText($stage, ($state | ConvertTo-Json -Compress))
                if (Test-Path -LiteralPath $recordPath) {
                    [IO.File]::Replace($stage, $recordPath, [NullString]::Value)
                } else {
                    [IO.File]::Move($stage, $recordPath)
                }
            } finally {
                if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage }
            }
        }
        if ($ResumeRevision) {
            if ($ResumeRevision -ne $record.pending) {
                if ($PassThru) { return @{ Superseded = $true; Pending = $false; RecordPath = $recordPath } }
                return
            }
            $candidate = $ResumeRevision
            # A read-only check avoids hashing both large Dev builds on every busy poll.
            if ($record.reason -eq 'Host has active sessions' -and (Test-TogleNativeSessionsActive $Endpoint)) {
                if ($PassThru) {
                    return @{ Revision = $candidate; Pending = $true; Reason = $record.reason; RecordPath = $recordPath }
                }
                return
            }
        } elseif ($Rollback) {
            $candidate = $record.previous
            if (!$candidate) { throw 'No Native Dev rollback is recorded.' }
        } else {
            $hostHash = (Get-FileHash -LiteralPath $Executable).Hash.ToLowerInvariant()
            $libraryHash = (Get-FileHash -LiteralPath $Library).Hash.ToLowerInvariant()
            $candidate = "$hostHash-$libraryHash"
            $version = Get-VersionDirectory $candidate $base
            [IO.Directory]::CreateDirectory($version) | Out-Null
            foreach ($file in @(
                @{ source = $Executable; name = 'togle-native-host.exe'; hash = $hostHash },
                @{ source = $Library; name = 'ghostty-vt.dll'; hash = $libraryHash }
            )) {
                $target = Join-Path $version $file.name
                if (!(Test-Path -LiteralPath $target)) {
                    $stage = Join-Path $version ([IO.Path]::GetRandomFileName())
                    try {
                        Copy-Item -LiteralPath $file.source -Destination $stage
                        if ((Get-FileHash -LiteralPath $stage).Hash.ToLowerInvariant() -ne $file.hash) {
                            throw 'Native Dev artifact changed while staging.'
                        }
                        Move-Item -LiteralPath $stage -Destination $target
                    } finally {
                        if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage }
                    }
                }
            }
        }

        function Get-NativeFiles([string] $Id) {
            $directory = Get-VersionDirectory $Id $base
            $legacy = Get-VersionDirectory $Id $legacyBase
            if ((!(Test-Path -LiteralPath (Join-Path $directory 'togle-native-host.exe')) -or
                !(Test-Path -LiteralPath (Join-Path $directory 'ghostty-vt.dll'))) -and
                (Test-Path -LiteralPath (Join-Path $legacy 'togle-native-host.exe'))) {
                $directory = $legacy
            }
            $parts = $Id -split '-', 2
            $program = Join-Path $directory 'togle-native-host.exe'
            $ghostty = Join-Path $directory 'ghostty-vt.dll'
            if ((Get-FileHash -LiteralPath $program).Hash.ToLowerInvariant() -ne $parts[0] -or
                (Get-FileHash -LiteralPath $ghostty).Hash.ToLowerInvariant() -ne $parts[1]) {
                throw 'Native Dev artifact verification failed.'
            }
            @{ Program = $program; Ghostty = $ghostty; Revision = $Id }
        }
        function Get-NativeStatus([string] $Client) {
            $ErrorActionPreference = 'Continue'
            $status = & $Client $Endpoint status 2>$null
            if ($LASTEXITCODE -eq 0) { ($status | ConvertFrom-Json).data }
        }
        function Start-NativeHost($Files, [bool] $Staged) {
            $saved = @{
                TOGLE_GHOSTTY_VT = $env:TOGLE_GHOSTTY_VT
                TOGLE_NATIVE_UPDATE_GATE = $env:TOGLE_NATIVE_UPDATE_GATE
                TOGLE_NATIVE_HOST_REVISION = $env:TOGLE_NATIVE_HOST_REVISION
            }
            try {
                $env:TOGLE_GHOSTTY_VT = $Files.Ghostty
                $env:TOGLE_NATIVE_UPDATE_GATE = $gate
                $env:TOGLE_NATIVE_HOST_REVISION = $Files.Revision
                $errorLog = Join-Path (Split-Path -Parent $Files.Program) 'host.stderr'
                $options = @{
                    FilePath = $Files.Program
                    ArgumentList = @($Endpoint, 'serve')
                    WindowStyle = 'Hidden'
                    RedirectStandardError = $errorLog
                    PassThru = $true
                }
                $process = Start-Process @options
                $limit = [DateTime]::UtcNow.AddSeconds(10)
                do {
                    Start-Sleep -Milliseconds 120
                    $status = Get-NativeStatus $Files.Program
                    if ($status.revision -eq $Files.Revision -and [bool]$status.staged -eq $Staged) { return }
                    if ($process.HasExited) { break }
                } while ([DateTime]::UtcNow -lt $limit)
                if (!$process.HasExited) {
                    $process.Kill()
                    $process.WaitForExit(3000) | Out-Null
                }
                throw "Native Dev host failed its health check. See $errorLog"
            } finally {
                foreach ($entry in $saved.GetEnumerator()) {
                    [Environment]::SetEnvironmentVariable($entry.Key, $entry.Value, 'Process')
                }
            }
        }

        $files = Get-NativeFiles $candidate
        $live = Get-NativeStatus $files.Program
        if (!$live -and $record.current -and $record.current -ne $candidate) {
            $recorded = Get-NativeFiles $record.current
            $live = Get-NativeStatus $recorded.Program
        }
        if ($live.revision -eq $candidate -and !$live.staged) {
            if (!(Test-Path -LiteralPath $recordPath) -or $record.pending -or $record.reason) {
                Save-NativeUpdateRecord $candidate $record.previous '' ''
            }
            if ($PassThru) { return @{ Revision = $candidate; Pending = $false; RecordPath = $recordPath } }
            return
        }
        $previous = $null
        $previousId = if ($live.revision -match '^[a-f0-9]{64}-[a-f0-9]{64}$') { $live.revision } else { $record.current }
        if ($previousId -and $previousId -ne $candidate) { $previous = Get-NativeFiles $previousId }
        $format = & $files.Program $Endpoint store-format
        if ($LASTEXITCODE -ne 0 -or $format -notmatch '^\d+$') { throw 'Unknown Native Dev store format.' }
        if ($live -and [string]$live.store -ne $format) { throw 'Native Dev needs an explicit store migration.' }
        if ($previous) {
            $previousFormat = & $previous.Program $Endpoint store-format
            if ($LASTEXITCODE -ne 0 -or $previousFormat -ne $format) {
                throw 'This Native Dev artifact needs a store migration.'
            }
        }
        if ($live) {
            # Use the running revision's own client for its final request.
            $operator = if ($previous) { $previous.Program } else { $files.Program }
            $ErrorActionPreference = 'Continue'
            $reason = & $operator $Endpoint shutdown 2>&1
            $stopped = $LASTEXITCODE -eq 0
            $ErrorActionPreference = 'Stop'
            if (!$stopped) {
                $reason = "$reason".Trim() -replace '^Error:\s*', ''
                $waiting = $reason -in @(
                    'Host has active sessions',
                    'Device pairing is still in progress',
                    'Codex sign-in is still in progress',
                    'An agent installation is running',
                    'Meeting audio is still in progress',
                    'Paired meeting audio is still in progress',
                    'Geni is still answering'
                )
                if (!$waiting) { throw "Could not stop Native Dev safely. $reason" }
                if ($record.pending -ne $candidate -or $record.reason -ne $reason) {
                    Save-NativeUpdateRecord $live.revision $record.previous $candidate $reason
                    Write-Host "Native Dev update staged. $reason"
                }
                if ($PassThru) {
                    return @{ Revision = $candidate; Pending = $true; Reason = $reason; RecordPath = $recordPath }
                }
                return
            }
            $limit = [DateTime]::UtcNow.AddSeconds(10)
            while (Get-NativeStatus $operator) {
                if ([DateTime]::UtcNow -gt $limit) { throw 'The prior Native Dev host is still stopping.' }
                Start-Sleep -Milliseconds 125
            }
        }

        [IO.File]::WriteAllText($gate, '')
        try {
            Start-NativeHost $files $true
            $rollbackRevision = if ($previous) { $previous.Revision } else { $record.previous }
            Save-NativeUpdateRecord $candidate $rollbackRevision '' ''
        } catch {
            $failure = $_
            $ErrorActionPreference = 'Continue'
            & $files.Program $Endpoint shutdown 2>$null | Out-Null
            $ErrorActionPreference = 'Stop'
            if ($previous) {
                if (Test-Path -LiteralPath $gate) { Remove-Item -LiteralPath $gate }
                Start-NativeHost $previous $false
            }
            throw $failure
        } finally {
            if (Test-Path -LiteralPath $gate) { Remove-Item -LiteralPath $gate }
        }
        Write-Host "Native Dev host revision $($candidate.Substring(0, 12)) is active."
        if ($PassThru) { return @{ Revision = $candidate; Pending = $false; RecordPath = $recordPath } }
    } catch {
        if ($ResumeRevision -and $ResumeRevision -eq $record.pending) {
            Save-NativeUpdateRecord $record.current $record.previous '' $_.Exception.Message
        }
        throw
    } finally {
        $lock.Dispose()
    }
}

function Wait-TogleNativeHost {
    param(
        [Parameter(Mandatory)][string] $Endpoint,
        [Parameter(Mandatory)][string] $Revision,
        [ValidateRange(1, 60)][int] $PollSeconds = 5,
        [Diagnostics.Process] $Window
    )

    do {
        if ($Window) {
            if ($Window.WaitForExit($PollSeconds * 1000)) { return }
        } else {
            Start-Sleep -Seconds $PollSeconds
        }
        $status = Set-TogleNativeHost -Endpoint $Endpoint -ResumeRevision $Revision -PassThru
    } while ($status.Pending)
    $status
}
