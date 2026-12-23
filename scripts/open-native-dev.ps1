# Manually reopen a local Dev installation. This command never builds, installs,
# uploads sources, replaces device grants or starts a source watcher.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidatePattern('^Togle-Native-Dev-[a-zA-Z0-9_-]+$')][string]$Bundle,
    [Parameter(Mandatory)][ValidatePattern('^[a-zA-Z0-9_][a-zA-Z0-9_.-]*$')][string]$Vps,
    [Parameter(Mandatory)][ValidateRange(0, 999999)][int]$AndroidUser,
    [switch]$CheckOnly
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$folder = Join-Path $root "dist-native-dev\$Bundle"
$logs = Join-Path $root 'dist-dev\native'
$node = (Get-Command node.exe -CommandType Application).Source
$options = @('--disable-warning=MODULE_TYPELESS_PACKAGE_JSON', '--experimental-strip-types', 'scripts/dev.mjs')
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$endpoint = "togle-native-dev-$sid"

function Test-DevEndpoint([string]$Url, [int]$Status) {
    $request = [Net.HttpWebRequest]::Create($Url)
    $request.AllowAutoRedirect = $false
    $request.Timeout = 2400
    $request.Proxy = $null
    $response = $null
    try {
        try { $response = $request.GetResponse() }
        catch [Net.WebException] { $response = $_.Exception.Response }
        return ($null -ne $response -and [int]$response.StatusCode -eq $Status)
    } finally {
        if ($response) { $response.Dispose() }
    }
}

function Start-DevComponent([string]$Name, [string[]]$Command) {
    $log = Join-Path $logs "open-$Name"
    Start-Process -FilePath $node -ArgumentList ($options + $Command) -PassThru -WorkingDirectory $root -WindowStyle Hidden -RedirectStandardOutput "$log.log" -RedirectStandardError "$log.err"
}

function Find-DevWindow {
    $pattern = '\sworkspace\s+"?' + [regex]::Escape($endpoint) + '"?\s*$'
    Get-CimInstance Win32_Process -Filter "Name='togle-native-terminal.exe'" |
        Where-Object { $_.SessionId -eq $session -and $_.CommandLine -match $pattern } |
        ForEach-Object { Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue } |
        Select-Object -First 1
}

function Show-DevWindow([System.Diagnostics.Process]$Window) {
    # AppActivate alone cannot restore a window hidden in the system tray.
    # Use the running image for the request because the host checks its path.
    $bundled = Join-Path $folder 'togle-native-terminal.exe'
    $current = $Window.Path
    if ($current -and (Get-FileHash -LiteralPath $current).Hash -eq (Get-FileHash -LiteralPath $bundled).Hash) {
        $show = Start-Process -FilePath $current -ArgumentList @('--show-window', $endpoint) -WindowStyle Hidden -PassThru
        try {
            $null = $show.Handle
            if ($show.WaitForExit(5000) -and $show.ExitCode -eq 0) { return }
        } finally {
            $show.Dispose()
        }
    }
    $null = (New-Object -ComObject WScript.Shell).AppActivate($Window.Id)
}

function Open-DevWorkspace {
    foreach ($file in 'togle-native-host.exe', 'togle-native-terminal.exe', 'ghostty-vt.dll') {
        if (!(Test-Path -LiteralPath (Join-Path $folder $file) -PathType Leaf)) {
            throw "Missing $file in $folder. Choose an existing Native Dev package."
        }
    }
    # Limit this local shortcut to the standard loopback services. Hosted
    # configurations have their own transport and do not use an SSH tunnel.
    $config = Get-Content -LiteralPath (Join-Path $root 'dist-dev\services.env')
    if ((Test-Path -LiteralPath (Join-Path $root '.env.dev')) -or
        $config -notcontains 'TOGLE_DEV_ACCOUNT_URL=http://127.0.0.1:55431' -or
        $config -notcontains 'TOGLE_DEV_RELAY=ws://127.0.0.1:18787/v1') {
        throw 'This shortcut requires the existing local Dev services.'
    }
    $session = (Get-Process -Id $PID).SessionId
    $window = Find-DevWindow
    $pattern = '(?:^|[\\/ ])dev\.mjs"?\s+tunnel\s+"?' + [regex]::Escape($Vps) + '"?\s*$'
    $tunnel = Get-CimInstance Win32_Process -Filter "Name='node.exe'" |
        Where-Object { $_.SessionId -eq $session -and $_.CommandLine -cmatch $pattern } |
        Select-Object -First 1
    $relay = Test-DevEndpoint 'http://127.0.0.1:18787/v1' 426
    $accounts = Test-DevEndpoint 'http://127.0.0.1:55431/auth/v1/health' 200
    if ($CheckOnly) {
        if (!$window -or !$window.Responding -or !$tunnel -or !$relay -or !$accounts) {
            throw 'Desktop, tunnel or local Dev services are unavailable.'
        }
        Write-Output "Native Dev window $($window.Id), tunnel $($tunnel.ProcessId) and local services are running."
        return
    }
    [IO.Directory]::CreateDirectory($logs) | Out-Null
    if (!$relay -or !$accounts) {
        $command = @('services')
        if ($relay) { $command += 'accounts' }
        $services = Start-DevComponent 'services' $command
        $deadline = [DateTime]::UtcNow.AddMinutes(3)
        while (!(Test-DevEndpoint 'http://127.0.0.1:18787/v1' 426) -or
               !(Test-DevEndpoint 'http://127.0.0.1:55431/auth/v1/health' 200)) {
            if (($services.HasExited -and $services.ExitCode) -or [DateTime]::UtcNow -gt $deadline) {
                throw "Could not start Dev services. Check $logs\open-services.err"
            }
            Start-Sleep -Seconds 1
        }
    }
    if (!$tunnel) { $null = Start-DevComponent 'tunnel' @('tunnel', $Vps) }
    if (!$window) {
        $env:TOGLE_NATIVE_DEV_SOCKET = $endpoint
        $env:TOGLE_NATIVE_DEV_DATA = Join-Path $env:LOCALAPPDATA 'togle-native-dev'
        $env:TOGLE_NATIVE_FIND_AGENTS = '1'
        $env:TOGLE_NATIVE_SHARE_ALL = '0'
        $env:TOGLE_GHOSTTY_VT = Join-Path $folder 'ghostty-vt.dll'
        $launch = Start-DevComponent 'desktop' @('desktop', '-Artifacts', ('"' + $folder + '"'))
        for ($i = 0; $i -lt 40 -and !$window -and !$launch.HasExited; $i++) {
            Start-Sleep -Milliseconds 500
            $window = Find-DevWindow
        }
        if (!$window) { throw "Desktop did not open. Check $logs\open-desktop.err" }
    } else {
        Show-DevWindow $window
    }
    $phone = Start-DevComponent 'phone' @('open-ldplayer', "$AndroidUser")
    $phone.WaitForExit()
    if ($phone.ExitCode) { throw "Check the Togle Dev profile in LDPlayer. See $logs\open-phone.err" }
}

$gate = [Threading.Mutex]::new($false, "Local\TogleDevOpen-$sid")
try {
    try { $entered = $gate.WaitOne(0) }
    catch [Threading.AbandonedMutexException] { $entered = $true }
    if ($entered) { Open-DevWorkspace }
} finally {
    if ($entered) { $gate.ReleaseMutex() }
    $gate.Dispose()
}
