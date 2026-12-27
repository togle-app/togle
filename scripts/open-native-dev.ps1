# Open an existing Windows package. The desktop needs neither a build nor
# local services. Only an explicit VPS and Android profile start device setup.
[CmdletBinding(DefaultParameterSetName='Desktop')]
param(
    [Parameter(ParameterSetName='Desktop')]
    [Parameter(Mandatory, ParameterSetName='Devices')]
    [ValidatePattern('^Togle-Native-Dev-[a-zA-Z0-9_-]+$')][string]$Bundle,
    [Parameter(Mandatory, ParameterSetName='Devices')]
    [ValidatePattern('^[a-zA-Z0-9_][a-zA-Z0-9_.-]*$')][string]$Vps,
    [Parameter(Mandatory, ParameterSetName='Devices')][ValidateRange(0, 999999)][int]$AndroidUser,
    [Parameter(ParameterSetName='Desktop')][string]$SharedFolder,
    [switch]$CheckOnly,
    [switch]$ShowErrors
)

$ErrorActionPreference = 'Stop'
$devices = $PSCmdlet.ParameterSetName -eq 'Devices'
$root = Split-Path -Parent $PSScriptRoot
# Without -Bundle the launcher lives next to the packaged binaries.
$folder = if ($Bundle) { Join-Path $root "dist-native-dev\$Bundle" } else { $PSScriptRoot }
$logs = if ($Bundle) { Join-Path $root 'dist-dev\native' } else { Join-Path $env:LOCALAPPDATA 'togle-native-build\logs' }
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$endpoint = "togle-native-dev-$sid"
$session = (Get-Process -Id $PID).SessionId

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
    $node = (Get-Command node.exe -CommandType Application).Source
    Start-Process -FilePath $node -ArgumentList (@('scripts/dev.mjs') + $Command) -PassThru -WorkingDirectory $root -WindowStyle Hidden -RedirectStandardOutput "$log.log" -RedirectStandardError "$log.err"
}

function Find-DevWindow {
    $pattern = '\sworkspace\s+"?' + [regex]::Escape($endpoint) + '"?\s*$'
    Get-CimInstance Win32_Process -Filter "Name='togle-native-terminal.exe'" |
        Where-Object { $_.SessionId -eq $session -and $_.CommandLine -match $pattern } |
        ForEach-Object { Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue } |
        Select-Object -First 1
}

function Restore-DevWindow([System.Diagnostics.Process]$Window) {
    # A window hidden outside Togle can still be marked visible by the app.
    # MainWindowHandle then points at an untitled helper. Match both the
    # workspace title and the process selected for this user's endpoint.
    if (!('Togle.DevWindow' -as [type])) {
        Add-Type -Namespace Togle -Name DevWindow -MemberDefinition @'
private delegate bool Visitor(IntPtr h, IntPtr data);
[DllImport("user32.dll")] private static extern bool EnumWindows(Visitor visit, IntPtr data);
[DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr h, out int id);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern int GetWindowText(IntPtr h, System.Text.StringBuilder title, int size);
[DllImport("user32.dll")] private static extern bool IsIconic(IntPtr h);
[DllImport("user32.dll")] private static extern bool ShowWindowAsync(IntPtr h, int command);
[DllImport("user32.dll")] private static extern bool SetForegroundWindow(IntPtr h);
public static bool Restore(int pid) {
    bool shown = false;
    EnumWindows(delegate(IntPtr h, IntPtr unused) {
        int owner;
        GetWindowThreadProcessId(h, out owner);
        if (owner != pid) return true;
        var title = new System.Text.StringBuilder(64);
        GetWindowText(h, title, title.Capacity);
        if (title.ToString() != "Togle Native Dev") return true;
        shown = ShowWindowAsync(h, IsIconic(h) ? 9 : 5); // SW_RESTORE or SW_SHOW
        if (shown) SetForegroundWindow(h);
        return false;
    }, IntPtr.Zero);
    return shown;
}
'@
    }
    if ($Window.HasExited -or ![Togle.DevWindow]::Restore($Window.Id)) {
        throw 'The existing Togle Native window did not respond. Try opening it from the system tray.'
    }
}

function Show-DevWindow([System.Diagnostics.Process]$Window) {
    # AppActivate alone cannot restore a window hidden in the system tray.
    # Use the running image for the request because the host checks its path.
    $bundled = Join-Path $folder 'togle-native-terminal.exe'
    $current = $Window.Path
    if ($current -and (Test-Path -LiteralPath $bundled -PathType Leaf) -and
        (Get-FileHash -LiteralPath $current).Hash -eq (Get-FileHash -LiteralPath $bundled).Hash) {
        $show = Start-Process -FilePath $current -ArgumentList @('--show-window', $endpoint) -WindowStyle Hidden -PassThru
        try {
            $null = $show.Handle
            if ($show.WaitForExit(5000) -and $show.ExitCode -eq 0) {
                for ($i = 0; $i -lt 8; $i++) {
                    $Window.Refresh()
                    if ($Window.MainWindowTitle -eq 'Togle Native Dev') { return }
                    Start-Sleep -Milliseconds 75
                }
            }
        } finally {
            $show.Dispose()
        }
    }
    Restore-DevWindow $Window
}

function Save-DevErrors([string]$Log) {
    # The next start empties this file. One earlier file stays, because it can
    # say why the last window ended. A window opens without it too.
    try {
        if ((Test-Path -LiteralPath "$Log.err" -PathType Leaf) -and (Get-Item -LiteralPath "$Log.err").Length) {
            Copy-Item -LiteralPath "$Log.err" -Destination "$Log.last.err" -Force -ErrorAction Stop
        }
    } catch {
        Write-Warning "The earlier errors were not kept. $($_.Exception.Message)"
    }
}

function Start-DevDesktop {
    foreach ($file in 'togle-native-host.exe', 'togle-native-terminal.exe', 'ghostty-vt.dll', 'dev.ps1') {
        if (!(Test-Path -LiteralPath (Join-Path $folder $file) -PathType Leaf)) {
            throw "Missing $file in $folder. Choose an existing Native Dev package."
        }
    }
    [IO.Directory]::CreateDirectory($logs) | Out-Null
    Save-DevErrors (Join-Path $logs 'open-desktop')
    $env:TOGLE_NATIVE_DEV_SOCKET = $endpoint
    $env:TOGLE_NATIVE_DEV_DATA = Join-Path $env:LOCALAPPDATA 'togle-native-dev'
    $env:TOGLE_NATIVE_FIND_AGENTS = '1'
    $env:TOGLE_NATIVE_SHARE_ALL = '0'
    $env:TOGLE_GHOSTTY_VT = Join-Path $folder 'ghostty-vt.dll'
    if ($devices) {
        return Start-DevComponent 'desktop' @('desktop', '-Artifacts', ('"' + $folder + '"'))
    }
    # Use the same self-contained launcher as the packaged .cmd. Keep the
    # running executable out of the checkout and any temporary build cache.
    $env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA 'togle-native-build'
    $env:TOGLE_NATIVE_DEV_RELOAD = $null
    if ($SharedFolder) { $env:TOGLE_NATIVE_SHARED_FOLDER = $SharedFolder }
    $arguments = @('-NoProfile', '-NonInteractive', '-File', ('"' + (Join-Path $folder 'dev.ps1') + '"'),
        '-Artifacts', ('"' + $folder + '"'), '-Ghostty', ('"' + $env:TOGLE_GHOSTTY_VT + '"'))
    $powershell = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    Start-Process -FilePath $powershell -ArgumentList $arguments -PassThru -WorkingDirectory $folder -WindowStyle Hidden -RedirectStandardOutput "$logs\open-desktop.log" -RedirectStandardError "$logs\open-desktop.err"
}

function Open-DevDesktop {
    $launch = $null
    $window = Find-DevWindow
    if ($CheckOnly) {
        if (!$window -or !$window.Responding) { throw 'The Native Dev desktop is unavailable.' }
        Write-Output "Native Dev window $($window.Id) is running."
        return
    }
    if ($window) {
        Show-DevWindow $window
    } else {
        $launch = Start-DevDesktop
        $null = $launch.Handle
    }
    # A process can be alive while its window is still starting or hidden.
    $deadline = [DateTime]::UtcNow.AddSeconds(60)
    do {
        if ($window) {
            $window.Refresh()
            if ($window.MainWindowTitle -eq 'Togle Native Dev' -and $window.Responding) { return }
        }
        if (($launch -and $launch.HasExited) -or ($window -and $window.HasExited)) { break }
        Start-Sleep -Milliseconds 250
        if (!$window) { $window = Find-DevWindow }
    } while ([DateTime]::UtcNow -lt $deadline)
    throw "Togle Native did not open. Check $logs\open-desktop.err"
}

function Open-DevDevices {
    # Limit this local shortcut to the standard loopback services. Hosted
    # configurations have their own transport and do not use an SSH tunnel.
    $config = Get-Content -LiteralPath (Join-Path $root 'dist-dev\services.env')
    if ((Test-Path -LiteralPath (Join-Path $root '.env.dev')) -or
        $config -notcontains 'TOGLE_DEV_ACCOUNT_URL=http://127.0.0.1:55431' -or
        $config -notcontains 'TOGLE_DEV_RELAY=ws://127.0.0.1:18787/v1') {
        throw 'This shortcut requires the existing local Dev services.'
    }
    $pattern = '(?:^|[\\/ ])dev\.mjs"?\s+tunnel\s+"?' + [regex]::Escape($Vps) + '"?\s*$'
    $tunnel = Get-CimInstance Win32_Process -Filter "Name='node.exe'" |
        Where-Object { $_.SessionId -eq $session -and $_.CommandLine -cmatch $pattern } |
        Select-Object -First 1
    $relay = Test-DevEndpoint 'http://127.0.0.1:18787/v1' 426
    $accounts = Test-DevEndpoint 'http://127.0.0.1:55431/auth/v1/health' 200
    if ($CheckOnly) {
        if (!$tunnel -or !$relay -or !$accounts) {
            throw 'Tunnel or local Dev services are unavailable.'
        }
        Write-Output "Tunnel $($tunnel.ProcessId) and local services are running."
        return
    }
    [IO.Directory]::CreateDirectory($logs) | Out-Null
    if (!$relay -or !$accounts) {
        # Explorer can inherit an older PATH than the developer's shell.
        $cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
        if (!(Get-Command cargo.exe -CommandType Application -ErrorAction SilentlyContinue) -and
            (Test-Path -LiteralPath (Join-Path $cargoBin 'cargo.exe') -PathType Leaf)) {
            $env:Path = "$cargoBin;$env:Path"
        }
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
    $phone = Start-DevComponent 'phone' @('open-ldplayer', "$AndroidUser")
    $phone.WaitForExit()
    if ($phone.ExitCode) { throw "Check the Togle Dev profile in LDPlayer. See $logs\open-phone.err" }
}

function Invoke-DevOpen([string]$Name, [scriptblock]$Action) {
    if ($CheckOnly) { & $Action; return }
    $gate = [Threading.Mutex]::new($false, "Local\$Name-$sid")
    try {
        try { $entered = $gate.WaitOne(0) }
        catch [Threading.AbandonedMutexException] { $entered = $true }
        if ($entered) { & $Action }
    } finally {
        if ($entered) { $gate.ReleaseMutex() }
        $gate.Dispose()
    }
}

# A manual invocation in an existing PowerShell session must not change
# where later Cargo builds go or what other Dev launches share.
$savedEnvironment = @{}
foreach ($name in 'Path', 'CARGO_TARGET_DIR', 'TOGLE_NATIVE_DEV_SOCKET', 'TOGLE_NATIVE_DEV_DATA',
    'TOGLE_NATIVE_FIND_AGENTS', 'TOGLE_NATIVE_SHARE_ALL', 'TOGLE_GHOSTTY_VT',
    'TOGLE_NATIVE_DEV_RELOAD', 'TOGLE_NATIVE_SHARED_FOLDER') {
    $savedEnvironment[$name] = [Environment]::GetEnvironmentVariable($name)
}
try {
    Invoke-DevOpen 'TogleDevOpen' { Open-DevDesktop }
    if ($devices) { Invoke-DevOpen 'TogleDevDevices' { Open-DevDevices } }
} catch {
    if ($ShowErrors -and !$CheckOnly) {
        $null = (New-Object -ComObject WScript.Shell).Popup($_.Exception.Message, 0, 'Togle Native', 16)
    }
    throw
} finally {
    foreach ($entry in $savedEnvironment.GetEnumerator()) {
        [Environment]::SetEnvironmentVariable($entry.Key, $entry.Value, 'Process')
    }
}
