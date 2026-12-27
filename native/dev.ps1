param(
    [string] $Ghostty = $env:TOGLE_GHOSTTY_VT,
    [string] $Endpoint = $(if ($env:TOGLE_NATIVE_DEV_SOCKET) {
        $env:TOGLE_NATIVE_DEV_SOCKET
    } else {
        "togle-native-dev-" + [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    }),
    [switch] $Voice,
    [switch] $RollbackHost,
    [switch] $PrepareReload,
    [string] $Artifacts
)

$ErrorActionPreference = "Stop"
if (!$Ghostty) { throw "Set TOGLE_GHOSTTY_VT to the verified Ghostty 1.1.0 DLL." }
if ($Endpoint -notmatch '^[a-zA-Z0-9-]+$') { throw "Use letters, digits and hyphens in the endpoint." }
$library = (Resolve-Path -LiteralPath $Ghostty).Path
$env:TOGLE_GHOSTTY_VT = $library
. (Join-Path $PSScriptRoot "dev-services.ps1")
Set-TogleNativeDevServices
# Dev shows the agent sessions of this computer and shares all its projects with
# the devices that have permission. Set a name to 0 to keep to the shared folder.
foreach ($name in 'TOGLE_NATIVE_FIND_AGENTS', 'TOGLE_NATIVE_SHARE_ALL') {
    if (![Environment]::GetEnvironmentVariable($name)) { [Environment]::SetEnvironmentVariable($name, '1') }
}
$cargoTarget = if ($env:CARGO_TARGET_DIR) {
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($env:CARGO_TARGET_DIR)
} else {
    Join-Path $env:LOCALAPPDATA 'togle-native-build'
}

if ($Artifacts) {
    $sourceDirectory = (Resolve-Path -LiteralPath $Artifacts).Path
} else {
    $cargo = (Get-Command cargo.exe -ErrorAction SilentlyContinue).Source
    if (!$cargo) {
        $cargo = Join-Path $env:USERPROFILE '.cargo/bin/cargo.exe'
        if (!(Test-Path -LiteralPath $cargo -PathType Leaf)) { throw 'Install Rust with rustup to build Native Dev.' }
    }
    if ($env:TOGLE_DEV_ZIG -and !$env:CC -and !$env:CC_x86_64_pc_windows_gnu) {
        $zig = Split-Path -Parent $env:TOGLE_DEV_ZIG
        if ((Test-Path -LiteralPath $env:TOGLE_DEV_ZIG -PathType Leaf) -and
            (Test-Path -LiteralPath (Join-Path $zig 'lib/std/std.zig') -PathType Leaf)) {
            $env:Path = "$zig;$env:Path"
            $env:CC_x86_64_pc_windows_gnu = 'zig cc'
            if (!$env:CFLAGS_x86_64_pc_windows_gnu) {
                $env:CFLAGS_x86_64_pc_windows_gnu = '--target=x86_64-windows-gnu -fno-sanitize=undefined'
            }
            if (!$env:AR_x86_64_pc_windows_gnu) { $env:AR_x86_64_pc_windows_gnu = 'zig ar' }
        }
    }
    Push-Location -LiteralPath $PSScriptRoot
    try {
        $features = if ($Voice -or $env:TOGLE_NATIVE_VOICE -eq '1') { "togle-native-terminal/voice" } else { "togle-native-terminal/window" }
        & $cargo build --locked -p togle-native-host -p togle-native-terminal --features $features --target-dir $cargoTarget
        if ($LASTEXITCODE -ne 0) { throw "The Native Dev build failed." }
    } finally {
        Pop-Location
    }
    $sourceDirectory = Join-Path $cargoTarget 'debug'
}

function Get-DevExecutable([string] $Name) {
    $source = Join-Path $sourceDirectory "$Name.exe"
    $revision = (Get-FileHash -LiteralPath $source).Hash.ToLowerInvariant()
    $directory = Join-Path $cargoTarget "dev-launch/$revision"
    $destination = Join-Path $directory "$Name.exe"
    if (!(Test-Path -LiteralPath $destination)) {
        [IO.Directory]::CreateDirectory($directory) | Out-Null
        $staged = Join-Path $directory ([IO.Path]::GetRandomFileName())
        Copy-Item -LiteralPath $source -Destination $staged
        try {
            Move-Item -LiteralPath $staged -Destination $destination -ErrorAction Stop
        } catch {
            if (!(Test-Path -LiteralPath $destination)) { throw }
        } finally {
            if (Test-Path -LiteralPath $staged) { Remove-Item -LiteralPath $staged }
        }
    }
    $destination
}

# A window that ends in an ordinary way removes its mark. A mark that is still
# there gets the time and the exit code. The next window writes both into
# window-notes.txt. terminal/src/crash_note.rs reads this line.
function Add-DevWindowEnd([Diagnostics.Process] $Window) {
    try {
        $data = if ($env:TOGLE_NATIVE_DEV_DATA) { $env:TOGLE_NATIVE_DEV_DATA } else { Join-Path $env:LOCALAPPDATA 'togle-native-dev' }
        $began = [DateTimeOffset]::new($Window.StartTime).ToUnixTimeMilliseconds()
        $mark = Join-Path $data "open-windows\$($Window.Id)-$began"
        if (Test-Path -LiteralPath $mark -PathType Leaf) {
            $ended = [DateTimeOffset]::new($Window.ExitTime).ToUnixTimeMilliseconds()
            # Another program, such as a virus scanner, can hold a new file for a moment.
            for ($attempt = 1; ; $attempt++) {
                try {
                    [IO.File]::AppendAllText($mark, "ended $ended $($Window.ExitCode)`n")
                    break
                } catch [IO.IOException] {
                    if ($attempt -ge 10) { throw }
                    Start-Sleep -Milliseconds 50
                }
            }
        }
    } catch {
        Write-Warning "Native Dev could not write down how the window ended. $($_.Exception.Message)"
    }
}

$reloadRequest = $env:TOGLE_NATIVE_DEV_RELOAD
$watcherArtifacts = $Artifacts -and $reloadRequest -and [IO.Path]::IsPathRooted($reloadRequest) -and
    ([IO.Path]::GetFileName($reloadRequest) -ceq 'reload') -and
    ([IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($reloadRequest)) -eq $sourceDirectory)
# The watcher already owns an immutable artifact directory and cleans it after the window closes.
$devHost = if ($watcherArtifacts) { Join-Path $sourceDirectory 'togle-native-host.exe' } else { Get-DevExecutable "togle-native-host" }
$devClient = if ($watcherArtifacts) { Join-Path $sourceDirectory 'togle-native-terminal.exe' } else { Get-DevExecutable "togle-native-terminal" }
$updater = Join-Path $PSScriptRoot "update-windows.ps1"
. $updater
try {
    if ($watcherArtifacts) { $env:TOGLE_NATIVE_DEV_RELOAD = $null }
    if ($PrepareReload) {
        if (!$watcherArtifacts -or $RollbackHost) { throw 'Use a staged watcher build to prepare a reload.' }
        $probe = Start-Process -FilePath $devClient -ArgumentList @(('"' + $library + '"'), 'check-reload') -WindowStyle Hidden -PassThru
        try {
            Set-TogleNativeHost -Executable $devHost -Library $library -Endpoint $Endpoint -PrepareReload
        } finally {
            try {
                if (!$probe.WaitForExit(25000)) {
                    $probe.Kill()
                    $probe.WaitForExit(3000) | Out-Null
                    throw 'The new desktop did not finish its local startup check.'
                }
                if ($probe.ExitCode -ne 0) { throw 'The new desktop could not load its terminal library.' }
            } finally { $probe.Dispose() }
        }
        return
    }
    $hostUpdate = Set-TogleNativeHost -Executable $devHost -Library $library -Endpoint $Endpoint -Rollback:$RollbackHost -PassThru
} finally {
    if ($watcherArtifacts) { $env:TOGLE_NATIVE_DEV_RELOAD = $reloadRequest }
}
$env:TOGLE_NATIVE_HOST_UPDATE_RECORD = $hostUpdate.RecordPath
# A busy host keeps its own terminals until they finish. Let just this
# window read external sessions with the updated desktop during the wait.
$env:TOGLE_NATIVE_PENDING_DESKTOP = if ($hostUpdate.Pending) { "$Endpoint/$($hostUpdate.Revision)" } else { $null }

try {
    $window = Start-Process -FilePath $devClient -ArgumentList @(('"' + $library + '"'), 'workspace', $Endpoint) -PassThru -NoNewWindow
} finally {
    # The successor host must do its own discovery once the old host is free.
    $env:TOGLE_NATIVE_PENDING_DESKTOP = $null
}
try {
    # Keep the process handle available for the exit code, including a very short-lived window.
    $null = $window.Handle
    if ($watcherArtifacts -and !$hostUpdate.Pending) {
        try {
            . (Join-Path $PSScriptRoot 'dev-host-cache.ps1')
            Clear-TogleDevHostCache -Endpoint $Endpoint | Out-Null
        } catch {
            Write-Warning "Dev skipped cleanup of old host builds. $($_.Exception.Message)"
        }
    }
    if ($hostUpdate.Pending) {
        try {
            Wait-TogleNativeHost -Endpoint $Endpoint -Revision $hostUpdate.Revision -Window $window | Out-Null
        } catch {
            Write-Warning "Native Dev could not activate the staged update. $($_.Exception.Message)"
        }
    }
    $window.WaitForExit()
    Add-DevWindowEnd $window
    if ($window.ExitCode -ne 0) { throw "The Native Dev window exited with code $($window.ExitCode)." }
} finally {
    $window.Dispose()
}
