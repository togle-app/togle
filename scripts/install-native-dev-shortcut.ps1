# Give this user a desktop-only copy of a known Windows Dev package.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidatePattern('^Togle-Native-Dev-[a-zA-Z0-9_-]+$')][string]$Bundle,
    [string]$SharedFolder
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$source = Join-Path $root "dist-native-dev\$Bundle"
$install = Join-Path $env:LOCALAPPDATA "Programs\Togle Native\$Bundle"
$files = 'dev.ps1', 'dev-services.ps1', 'update-windows.ps1', 'dev-host-cache.ps1',
    'togle-native-terminal.exe', 'togle-native-host.exe', 'ghostty-vt.dll'
$launcher = Join-Path $install 'open-native-dev.ps1'
$arguments = '-NoProfile -NonInteractive -WindowStyle Hidden -File "' + $launcher + '" -ShowErrors'
if ($SharedFolder) {
    $shared = Get-Item -LiteralPath $SharedFolder
    if (!$shared.PSIsContainer -or $shared.PSProvider.Name -ne 'FileSystem') { throw 'Choose an existing shared directory.' }
    # A trailing backslash before a quotation mark must be escaped for Windows.
    $arguments += ' -SharedFolder "' + ($shared.FullName -replace '\\$', '\\') + '"'
}

# Switch the shortcuts only after checking the whole copy. Never replace
# running binaries when installing another build or repairing a shortcut.
foreach ($file in $files) {
    if (!(Test-Path -LiteralPath (Join-Path $source $file) -PathType Leaf)) {
        throw "Missing $file in $source."
    }
}
[IO.Directory]::CreateDirectory($install) | Out-Null
foreach ($file in $files) {
    $from = Join-Path $source $file
    $to = Join-Path $install $file
    if (!(Test-Path -LiteralPath $to)) { Copy-Item -LiteralPath $from -Destination $to }
    if ((Get-FileHash -LiteralPath $to).Hash -ne (Get-FileHash -LiteralPath $from).Hash) {
        throw "The installed $file differs from $Bundle. Select a new package."
    }
}
# The client's own preflight loads Ghostty without connecting to a host or
# opening the user's workspace. Leave the existing shortcuts alone on failure.
$client = Join-Path $install 'togle-native-terminal.exe'
$library = Join-Path $install 'ghostty-vt.dll'
$probe = Start-Process -FilePath $client -ArgumentList @(('"' + $library + '"'), 'check-reload') -WorkingDirectory $install -WindowStyle Hidden -PassThru
try {
    $null = $probe.Handle
    if (!$probe.WaitForExit(25000) -or $probe.ExitCode -ne 0) {
        throw "The client in $Bundle failed its terminal library check. Shortcuts were left unchanged."
    }
} finally {
    $probe.Dispose()
}
Copy-Item -LiteralPath (Join-Path $root 'build\icon.ico') -Destination $install -Force
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'open-native-dev.ps1') -Destination $launcher -Force

$shell = New-Object -ComObject WScript.Shell
foreach ($location in 'DesktopDirectory', 'Programs') {
    $path = Join-Path ([Environment]::GetFolderPath($location)) 'Togle Native.lnk'
    $shortcut = $shell.CreateShortcut($path)
    $shortcut.TargetPath = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    $shortcut.Arguments = $arguments
    $shortcut.WorkingDirectory = $install
    $shortcut.IconLocation = (Join-Path $install 'icon.ico') + ',0'
    $shortcut.Description = 'Open Togle Native on this PC or restore its existing window'
    $shortcut.Save()
    Write-Output $path
}
