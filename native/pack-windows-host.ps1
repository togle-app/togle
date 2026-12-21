param(
    [Parameter(Mandatory)][ValidatePattern('\Av[0-9]+\.[0-9]+\.[0-9]+(-beta\.[0-9]+)?\z')][string] $Tag,
    [Parameter(Mandatory)][string] $Artifacts,
    [Parameter(Mandatory)][string] $Output,
    [switch] $Desktop
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression

function Get-NativePeArchitecture([IO.Stream] $Stream, [string] $Name) {
    $reader = [IO.BinaryReader]::new($Stream, [Text.Encoding]::UTF8, $true)
    try {
        $invalid = "$Name has an invalid Windows executable header."
        if ($Stream.Length -lt 64 -or $reader.ReadUInt16() -ne 0x5A4D) { throw $invalid }
        $Stream.Position = 0x3C
        $offset = $reader.ReadInt32()
        if ($offset -lt 64 -or $offset -gt ($Stream.Length - 6)) { throw $invalid }
        $Stream.Position = $offset
        if ($reader.ReadUInt32() -ne 0x4550) { throw $invalid }
        switch ($reader.ReadUInt16()) {
            0x8664 { 'x64' }
            0xAA64 { 'arm64' }
            default { throw "$Name must be a Windows x64 or ARM64 artifact." }
        }
    } finally {
        $reader.Dispose()
    }
}

$artifactsPath = (Resolve-Path -LiteralPath $Artifacts).Path
$outputPath = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Output)
$names = @('togle-native-host.exe', 'ghostty-vt.dll')
$kind = 'host'
if ($Desktop) {
    $names += 'togle-native-terminal.exe'
    $kind = 'desktop'
}
$streams = @{}
$stage = $null
try {
    foreach ($name in $names) {
        $file = Get-Item -LiteralPath (Join-Path $artifactsPath $name)
        if ($file.PSIsContainer -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Choose a regular file for $name."
        }
        $streams[$name] = [IO.File]::OpenRead($file.FullName)
    }
    $architecture = Get-NativePeArchitecture $streams[$names[0]] $names[0]
    foreach ($name in ($names | Select-Object -Skip 1)) {
        if ((Get-NativePeArchitecture $streams[$name] $name) -ne $architecture) {
            throw 'The Native Windows bundle files must target the same architecture.'
        }
    }
    [IO.Directory]::CreateDirectory($outputPath) | Out-Null
    $destination = Join-Path $outputPath "Togle-Native-$($Tag.Substring(1))-windows-$architecture-$kind.zip"
    $stage = Join-Path $outputPath ([IO.Path]::GetRandomFileName())
    $buffer = [IO.File]::Open($stage, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
    try {
        $archive = [IO.Compression.ZipArchive]::new($buffer, [IO.Compression.ZipArchiveMode]::Create, $true)
        try {
            foreach ($name in $names) {
                $streams[$name].Position = 0
                $entry = $archive.CreateEntry($name).Open()
                try { $streams[$name].CopyTo($entry) } finally { $entry.Dispose() }
            }
        } finally {
            $archive.Dispose()
        }
    } finally {
        $buffer.Dispose()
    }
    [IO.File]::Move($stage, $destination)
    $destination
} finally {
    foreach ($stream in $streams.Values) { $stream.Dispose() }
    if ($stage -and [IO.File]::Exists($stage)) { [IO.File]::Delete($stage) }
}
