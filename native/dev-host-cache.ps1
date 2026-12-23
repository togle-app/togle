# The Dev updater installs an immutable host pair for each successful build.
# Keep the updater's current, pending and rollback choices, plus a small buffer
# of recent builds. Do not remove logs, client bundles or workspace data.
function Clear-TogleDevHostCache {
    [CmdletBinding(SupportsShouldProcess)]
    param(
        [Parameter(Mandatory)][string] $Endpoint,
        [ValidateRange(1, 1024)][int] $MaxPairs = 2
    )
    $ErrorActionPreference = 'Stop'
    if ($Endpoint -notmatch '^[a-zA-Z0-9-]{1,180}$') { throw 'Invalid Native Dev endpoint.' }
    $endpointKey = Get-TogleNativeEndpointKey $Endpoint
    $base = [IO.Path]::GetFullPath($env:LOCALAPPDATA)
    $linked = [IO.FileAttributes]::ReparsePoint
    foreach ($part in 'togle-native-build', 'hosts', $endpointKey) {
        $base = Join-Path $base $part
        if (!(Test-Path -LiteralPath $base -PathType Container) -or
            ((Get-Item -LiteralPath $base -Force).Attributes -band $linked)) { return }
    }
    $recordPath = Join-Path $base 'revision.json'
    $lockPath = Join-Path $base 'update.lock'
    if (Test-Path -LiteralPath (Join-Path $base 'validating')) { return }
    foreach ($file in $lockPath, $recordPath) {
        if (!(Test-Path -LiteralPath $file -PathType Leaf) -or
            ((Get-Item -LiteralPath $file -Force).Attributes -band $linked)) { return }
    }
    try { $lock = [IO.File]::Open($lockPath, 'Open', 'ReadWrite', 'None') }
    catch [IO.IOException] { return }
    try {
        if (Test-Path -LiteralPath (Join-Path $base 'validating')) { return }
        $record = Get-Content -LiteralPath $recordPath -Raw | ConvertFrom-Json
        if (!$record.current) { return }
        $keep = @{}
        foreach ($revision in @($record.current, $record.previous, $record.pending,
                $record.desktop.current.host, $record.desktop.previous.host, $record.desktop.pending.host)) {
            if (!$revision) { continue }
            if ($revision -cnotmatch '^([0-9a-f]{20})[0-9a-f]{44}-([0-9a-f]{20})[0-9a-f]{44}$') { return }
            $keep[$Matches[1] + '-' + $Matches[2]] = $true
        }
        $running = Get-Process -Name 'togle-native-host' -ErrorAction SilentlyContinue
        foreach ($process in $running) {
            if (!$process.Path) { return }
            $keep[[IO.Path]::GetFileName([IO.Path]::GetDirectoryName($process.Path))] = $true
        }
        $cutoff = [DateTime]::UtcNow.AddMinutes(-2)
        $candidates = Get-ChildItem -LiteralPath $base -Force -Directory |
            Where-Object { $_.Name -cmatch '^[0-9a-f]{20}-[0-9a-f]{20}$' -and !($_.Attributes -band $linked) -and
                (Test-Path -LiteralPath (Join-Path $_.FullName 'togle-native-host.exe') -PathType Leaf) } |
            Sort-Object -Property LastWriteTimeUtc -Descending | Select-Object -Skip 4
        $reclaimed = 0
        foreach ($entry in $candidates) {
            if ($keep.ContainsKey($entry.Name) -or $entry.LastWriteTimeUtc -gt $cutoff) { continue }
            if ([IO.Path]::GetDirectoryName($entry.FullName) -ne $base) { continue }
            $files = @(Get-ChildItem -LiteralPath $entry.FullName -Force)
            if ($files | Where-Object { $_.PSIsContainer -or ($_.Attributes -band $linked) -or
                $_.Name -cnotin 'togle-native-host.exe','ghostty-vt.dll','host.stderr' }) { continue }
            $binary = $files | Where-Object { $_.Name -ceq 'togle-native-host.exe' }
            $library = $files | Where-Object { $_.Name -ceq 'ghostty-vt.dll' }
            if (!$binary -or !$library -or $binary.LastWriteTimeUtc -gt $cutoff -or
                $library.LastWriteTimeUtc -gt $cutoff) { continue }
            # Require exclusive access and check both content hashes against the
            # exact cache directory format used by Set-TogleNativeHost.
            try {
                $ids = foreach ($file in $binary, $library) {
                    $stream = [IO.File]::Open($file.FullName, 'Open', 'Read', 'None')
                    try { (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash.Substring(0,20).ToLowerInvariant() }
                    finally { $stream.Dispose() }
                }
            } catch { continue }
            if (($ids -join '-') -cne $entry.Name) { continue }
            $size = $binary.Length + $library.Length
            if ($PSCmdlet.ShouldProcess($entry.FullName, 'Remove superseded Native Dev host and library')) {
                Remove-Item -LiteralPath $binary.FullName
                Remove-Item -LiteralPath $library.FullName
                if ($files.Count -eq 2) { [IO.Directory]::Delete($entry.FullName, $false) }
            }
            [PSCustomObject]@{ Revision = $entry.Name; Bytes = $size }
            $reclaimed++
            if ($reclaimed -ge $MaxPairs) { break }
        }
    } finally {
        $lock.Dispose()
    }
}
