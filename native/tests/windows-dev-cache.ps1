# Run against a completely isolated local cache. No application or real profile is required.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '../update-windows.ps1')
. (Join-Path $PSScriptRoot '../dev-host-cache.ps1')
$endpoint = 'togle-dev-cache-fixture'
$local = $env:LOCALAPPDATA
$root = Join-Path ([IO.Path]::GetFullPath([IO.Path]::GetTempPath())) ('togle-dev-cache-test-' + [Guid]::NewGuid().ToString('N'))
$env:LOCALAPPDATA = $root
$base = Join-Path $root ('togle-native-build/hosts/' + (Get-TogleNativeEndpointKey $endpoint))
$opened = $null
try {
    [IO.Directory]::CreateDirectory($base) | Out-Null
    $lock = Join-Path $base 'update.lock'
    $record = Join-Path $base 'revision.json'
    [IO.File]::WriteAllText($lock,'')
    $choices = @()
    $dirs = @()
    foreach ($index in 0..14) {
        $source = Join-Path $base "fixture-$index"
        [IO.Directory]::CreateDirectory($source) | Out-Null
        $ids = foreach ($name in 'togle-native-host.exe','ghostty-vt.dll') {
            $file = Join-Path $source $name
            [IO.File]::WriteAllText($file,"test-$index-$name")
            [IO.File]::SetLastWriteTimeUtc($file,[DateTime]::UtcNow.AddDays(-1))
            (Get-FileHash -LiteralPath $file).Hash.ToLowerInvariant()
        }
        $choices += ($ids -join '-')
        $dir = Join-Path $base ($ids[0].Substring(0,20) + '-' + $ids[1].Substring(0,20))
        if ([IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($dir)) -ne $base -or
            [IO.Path]::GetDirectoryName((Resolve-Path -LiteralPath $source).Path) -ne $base) {
            throw 'Unexpected test cache path.'
        }
        Move-Item -LiteralPath $source -Destination $dir
        $dirs += $dir
    }
    $state = @{current=$choices[4];previous=$choices[5];pending=$choices[6];desktop=@{
        current=@{host=$choices[7]};previous=@{host=$choices[8]};pending=@{host=$choices[9]}
    }}
    [IO.File]::WriteAllText($record,($state|ConvertTo-Json -Depth 5))
    $altered = Join-Path $dirs[11] 'togle-native-host.exe'
    [IO.File]::WriteAllText($altered,'different content')
    [IO.File]::SetLastWriteTimeUtc($altered,[DateTime]::UtcNow.AddDays(-1))
    [IO.File]::WriteAllText((Join-Path $dirs[12] 'keep.txt'),'keep this')
    [IO.File]::WriteAllText((Join-Path $dirs[13] 'host.stderr'),'keep this')
    foreach ($i in 0..14) {
        [IO.Directory]::SetLastWriteTimeUtc($dirs[$i],[DateTime]::UtcNow.AddHours(-1-$i))
    }
    $opened = [IO.File]::Open($lock,'Open','ReadWrite','None')
    if (Clear-TogleDevHostCache -Endpoint $endpoint) { throw 'Cleaned during an update.' }
    $opened.Dispose()
    $opened = [IO.File]::Open((Join-Path $dirs[10] 'ghostty-vt.dll'),'Open','Read','None')
    $removed = @(Clear-TogleDevHostCache -Endpoint $endpoint)
    if ($removed.Count -ne 2) { throw "Expected two retired host pairs, found $($removed.Count)." }
    foreach ($i in 0..12) {
        foreach ($name in 'togle-native-host.exe','ghostty-vt.dll') {
            if (!(Test-Path -LiteralPath (Join-Path $dirs[$i] $name))) { throw "Lost protected host $i." }
        }
    }
    if (!(Test-Path -LiteralPath (Join-Path $dirs[13] 'host.stderr')) -or
        (Test-Path -LiteralPath (Join-Path $dirs[13] 'togle-native-host.exe')) -or
        (Test-Path -LiteralPath $dirs[14])) { throw 'Unexpected cleanup result.' }
    Write-Output 'Host cache retained current, previous, pending, signed, recent, busy and unrecognized files.'
} finally {
    if ($opened) { $opened.Dispose() }
    $env:LOCALAPPDATA = $local
    $temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
    $target = [IO.Path]::GetFullPath($root)
    if ([IO.Path]::GetDirectoryName($target) -eq $temp -and
        [IO.Path]::GetFileName($target) -cmatch '^togle-dev-cache-test-[a-f0-9]{32}$' -and
        (Test-Path -LiteralPath $target -PathType Container) -and
        !((Get-Item -LiteralPath $target -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        Remove-Item -LiteralPath $target -Recurse -Force
    }
}
