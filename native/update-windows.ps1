function Set-TogleNativeHost {
    param(
        [Parameter(Mandatory)][string] $Executable,
        [Parameter(Mandatory)][string] $Library,
        [Parameter(Mandatory)][string] $Endpoint,
        [switch] $Rollback,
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
    $base = Join-Path $PSScriptRoot "target/dev-launch/hosts/$endpointKey"
    $artifactBase = Join-Path $env:LOCALAPPDATA "togle-native-build/hosts/$endpointKey"
    [IO.Directory]::CreateDirectory($base) | Out-Null
    $recordPath = Join-Path $base 'revision.json'
    $gate = Join-Path $base 'validating'
    $lock = [IO.File]::Open((Join-Path $base 'update.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
    try {
        function Get-VersionDirectory([string] $Id, [string] $Root) {
            if ($Id -notmatch '^[a-f0-9]{64}-[a-f0-9]{64}$') { throw 'Invalid Native Dev revision.' }
            $parts = $Id -split '-', 2
            Join-Path $Root ($parts[0].Substring(0, 20) + '-' + $parts[1].Substring(0, 20))
        }
        $record = if (Test-Path -LiteralPath $recordPath) {
            Get-Content -Raw -LiteralPath $recordPath | ConvertFrom-Json
        }
        if ($Rollback) {
            $candidate = $record.previous
            if (!$candidate) { throw 'No Native Dev rollback is recorded.' }
        } else {
            $hostHash = (Get-FileHash -LiteralPath $Executable).Hash.ToLowerInvariant()
            $libraryHash = (Get-FileHash -LiteralPath $Library).Hash.ToLowerInvariant()
            $candidate = "$hostHash-$libraryHash"
            $version = Get-VersionDirectory $candidate $artifactBase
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
            $directory = Get-VersionDirectory $Id $artifactBase
            $legacy = Get-VersionDirectory $Id $base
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
        if ($live.revision -eq $candidate -and !$live.staged) {
            if ($PassThru) { return @{ Revision = $candidate; Pending = $false } }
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
            $ErrorActionPreference = 'Continue'
            $reason = & $files.Program $Endpoint shutdown 2>&1
            $stopped = $LASTEXITCODE -eq 0
            $ErrorActionPreference = 'Stop'
            if (!$stopped) {
                Write-Host "Native Dev update staged. $reason"
                if ($PassThru) { return @{ Revision = $candidate; Pending = $true; Reason = "$reason" } }
                return
            }
            $limit = [DateTime]::UtcNow.AddSeconds(10)
            while (Get-NativeStatus $files.Program) {
                if ([DateTime]::UtcNow -gt $limit) { throw 'The prior Native Dev host is still stopping.' }
                Start-Sleep -Milliseconds 125
            }
        }

        [IO.File]::WriteAllText($gate, '')
        try {
            Start-NativeHost $files $true
            $state = @{ current = $candidate; previous = $(if ($previous) { $previous.Revision } else { $record.previous }) }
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
        if ($PassThru) { return @{ Revision = $candidate; Pending = $false } }
    } finally {
        $lock.Dispose()
    }
}
