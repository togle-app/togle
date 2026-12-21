param(
    [string] $Ghostty = $env:TOGLE_GHOSTTY_VT,
    [string] $Endpoint = ("togle-native-dev-" + [Security.Principal.WindowsIdentity]::GetCurrent().User.Value),
    [switch] $Voice,
    [switch] $RollbackHost
)

$ErrorActionPreference = "Stop"
if (!$Ghostty) { throw "Set TOGLE_GHOSTTY_VT to the verified Ghostty 1.1.0 DLL." }
if ($Endpoint -notmatch '^[a-zA-Z0-9-]+$') { throw "Use letters, digits and hyphens in the endpoint." }
$library = (Resolve-Path -LiteralPath $Ghostty).Path
$env:TOGLE_GHOSTTY_VT = $library
. (Join-Path $PSScriptRoot "dev-services.ps1")
Set-TogleNativeDevServices
$cargoTarget = if ($env:CARGO_TARGET_DIR) {
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($env:CARGO_TARGET_DIR)
} else {
    Join-Path $env:LOCALAPPDATA 'togle-native-build'
}

Push-Location -LiteralPath $PSScriptRoot
try {
    $features = if ($Voice) { "togle-native-terminal/voice" } else { "togle-native-terminal/window" }
    cargo.exe build --locked -p togle-native-host -p togle-native-terminal --features $features --target-dir $cargoTarget
    if ($LASTEXITCODE -ne 0) { throw "The Native Dev build failed." }
} finally {
    Pop-Location
}

function Get-DevExecutable([string] $Name) {
    $source = Join-Path $cargoTarget "debug/$Name.exe"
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

$devHost = Get-DevExecutable "togle-native-host"
$devClient = Get-DevExecutable "togle-native-terminal"
$updater = Join-Path $PSScriptRoot "update-windows.ps1"
. $updater
$hostUpdate = Set-TogleNativeHost -Executable $devHost -Library $library -Endpoint $Endpoint -Rollback:$RollbackHost -PassThru
$env:TOGLE_NATIVE_HOST_UPDATE_RECORD = $hostUpdate.RecordPath

$window = Start-Process -FilePath $devClient -ArgumentList @(('"' + $library + '"'), 'workspace', $Endpoint) -PassThru -NoNewWindow
try {
    if ($hostUpdate.Pending) {
        try {
            Wait-TogleNativeHost -Endpoint $Endpoint -Revision $hostUpdate.Revision -Window $window | Out-Null
        } catch {
            Write-Warning "Native Dev could not activate the staged update. $($_.Exception.Message)"
        }
    }
    $window.WaitForExit()
    if ($window.ExitCode -ne 0) { throw "The Native Dev window exited with code $($window.ExitCode)." }
} finally {
    $window.Dispose()
}
