# HostInfo and List are read-only local requests. Use the existing pipe so
# a watched build can check the running host without starting another copy.
function Read-TogleNativeProbe([string] $Endpoint, [ValidateSet('host_info', 'list')][string] $Action) {
    if ($Endpoint -notmatch '^[a-zA-Z0-9-]{1,180}$') { throw 'Invalid Native Dev endpoint.' }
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
                    throw 'The host did not reply to the local status check.'
                }
                $offset += $read.Result
            }
            ,$bytes
        }
        $pipe.Connect(250)
        $request = [Text.Encoding]::UTF8.GetBytes(('{"version":1,"action":{"action":"' + $Action + '"}}'))
        $header = [BitConverter]::GetBytes([uint32]$request.Length)
        $pipe.Write($header, 0, $header.Length)
        $pipe.Write($request, 0, $request.Length)
        $pipe.Flush()
        $size = [BitConverter]::ToUInt32((Read-UpdateBytes 4), 0)
        if ($size -eq 0 -or $size -gt 512KB) { return }
        [Text.Encoding]::UTF8.GetString((Read-UpdateBytes $size)) | ConvertFrom-Json -ErrorAction Stop
    } catch {
        return
    } finally {
        $pipe.Dispose()
    }
}

function Test-TogleNativeSessionsActive([string] $Endpoint) {
    $reply = Read-TogleNativeProbe $Endpoint 'list'
    return ($reply.result -eq 'sessions' -and @($reply.data | Where-Object { !$_.ended }).Count -gt 0)
}

function Get-TogleNativeHostInfo([string] $Endpoint) {
    $reply = Read-TogleNativeProbe $Endpoint 'host_info'
    if ($reply.result -ceq 'host_info' -and $reply.data.revision -is [string] -and
        $reply.data.revision.Length -gt 0 -and $reply.data.staged -is [bool] -and
        $reply.data.protocol -is [ValueType] -and $reply.data.protocol -match '^\d{1,5}$' -and
        $reply.data.store -is [ValueType] -and $reply.data.store -match '^\d{1,5}$') {
        return $reply.data
    }
}

function Get-TogleNativeWorkspacePath([string] $Path) {
    if ($Path -notmatch '^(?:[a-zA-Z]:[/\\]|[/\\]{2}[^/\\]+[/\\][^/\\]+)') {
        throw 'TOGLE_NATIVE_DEV_DATA needs an absolute path.'
    }
    $absolute = [IO.Path]::GetFullPath($Path)
    if ($absolute.Length -gt [IO.Path]::GetPathRoot($absolute).Length) {
        return $absolute.TrimEnd([char[]]@('/', '\'))
    }
    $absolute
}

function Get-TogleNativeEndpointKey([string] $Endpoint) {
    $digest = [Security.Cryptography.SHA256]::Create()
    try {
        $endpointBytes = $digest.ComputeHash([Text.Encoding]::UTF8.GetBytes($Endpoint))
        [BitConverter]::ToString($endpointBytes, 0, 12).Replace('-', '').ToLowerInvariant()
    } finally {
        $digest.Dispose()
    }
}

function Assert-TogleNativeBootstrapDirectory([string] $Path, [string] $Reason) {
    if ((Test-Path -LiteralPath $Path) -and
        (!(Test-Path -LiteralPath $Path -PathType Container) -or (Get-ChildItem -LiteralPath $Path -Force | Select-Object -First 1))) {
        throw $Reason
    }
}

function Get-TogleNativeEndpointOwner([string] $Endpoint, [string] $Workspace) {
    # Older records have no workspace path. Match the live pipe server to the process
    # holding host.lock before trusting any workspace supplied by the launcher.
    $pipe = [IO.Pipes.NamedPipeClientStream]::new('.', $Endpoint, 'InOut', 'Asynchronous')
    try {
        try {
            $pipe.Connect(250)
        } catch [TimeoutException] {
            return @{ Listening = $false; WorkspaceMatches = $false }
        }
        if (!('Togle.NativeWorkspaceOwner' -as [type])) {
            Add-Type -TypeDefinition @'
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;

namespace Togle {
    public static class NativeWorkspaceOwner {
        [StructLayout(LayoutKind.Sequential)]
        private struct ProcessIdentity {
            public uint Id;
            public System.Runtime.InteropServices.ComTypes.FILETIME Started;
        }

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        private struct ProcessInfo {
            public ProcessIdentity Process;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string App;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 64)] public string Service;
            public uint Type, Status, Session;
            [MarshalAs(UnmanagedType.Bool)] public bool Restartable;
        }

        [DllImport("kernel32.dll")]
        private static extern bool GetNamedPipeServerProcessId(SafePipeHandle pipe, out uint pid);
        [DllImport("rstrtmgr.dll", CharSet = CharSet.Unicode)]
        private static extern uint RmStartSession(out uint session, uint flags, StringBuilder key);
        [DllImport("rstrtmgr.dll", CharSet = CharSet.Unicode)]
        private static extern uint RmRegisterResources(uint session, uint files, string[] paths,
            uint applications, IntPtr processes, uint services, IntPtr names);
        [DllImport("rstrtmgr.dll")]
        private static extern uint RmGetList(uint session, out uint needed, ref uint count,
            [Out] ProcessInfo[] processes, ref uint reasons);
        [DllImport("rstrtmgr.dll")]
        private static extern uint RmEndSession(uint session);

        public static uint ServerProcess(SafePipeHandle pipe) {
            uint pid;
            return GetNamedPipeServerProcessId(pipe, out pid) ? pid : 0;
        }

        public static bool HoldsWorkspace(uint pid, string lockPath) {
            if (pid == 0) return false;
            uint session;
            if (RmStartSession(out session, 0, new StringBuilder(33)) != 0) return false;
            try {
                if (RmRegisterResources(session, 1, new[] { lockPath }, 0, IntPtr.Zero, 0, IntPtr.Zero) != 0) {
                    return false;
                }
                uint needed, count = 0, reasons = 0;
                // ERROR_MORE_DATA returns the size of the current process list.
                if (RmGetList(session, out needed, ref count, null, ref reasons) != 234) return false;
                if (needed == 0 || needed > 256) return false;
                count = needed;
                var processes = new ProcessInfo[count];
                if (RmGetList(session, out needed, ref count, processes, ref reasons) != 0) return false;
                using (var process = Process.GetProcessById((int)pid)) {
                    long started = process.StartTime.ToFileTimeUtc();
                    for (int i = 0; i < count; i++) {
                        var owner = processes[i].Process;
                        long ownerStarted = ((long)owner.Started.dwHighDateTime << 32) | (uint)owner.Started.dwLowDateTime;
                        if (owner.Id == pid && ownerStarted == started) return !process.HasExited;
                    }
                }
                return false;
            } catch (ArgumentException) {
                return false;
            } finally {
                RmEndSession(session);
            }
        }
    }
}
'@
        }
        $lockPath = Join-Path $Workspace 'host.lock'
        $serverProcess = [Togle.NativeWorkspaceOwner]::ServerProcess($pipe.SafePipeHandle)
        @{
            Listening = $true
            ProcessId = $serverProcess
            WorkspaceMatches = (Test-Path -LiteralPath $lockPath -PathType Leaf) -and
                [Togle.NativeWorkspaceOwner]::HoldsWorkspace($serverProcess, $lockPath)
        }
    } finally {
        $pipe.Dispose()
    }
}

function Copy-TogleNativeUpdateStream([IO.Stream] $InputStream, [string] $Destination, [long] $Size) {
    $output = [IO.File]::Open($Destination, 'CreateNew', 'Write', 'None')
    try {
        $buffer = [byte[]]::new(65536)
        $written = [long]0
        while (($read = $InputStream.Read($buffer, 0, $buffer.Length)) -gt 0) {
            $written += $read
            if ($written -gt $Size) { throw 'A Native host bundle file exceeded its verified size.' }
            $output.Write($buffer, 0, $read)
        }
        if ($written -ne $Size) { throw 'A Native host bundle file was incomplete.' }
    } finally {
        $output.Dispose()
    }
}

function Assert-TogleNativeBootstrapSignature([string] $Tag, [string] $Bundle, [string] $Manifest, [string] $Signature) {
    # Bootstrap shares the existing release pin from a trusted local checkout.
    # The bundle and manifest never supply the verifier or its key.
    $pin = Join-Path $PSScriptRoot 'release-key.pub'
    if (![IO.File]::Exists($pin)) { throw 'Run signed Native Dev bootstrap from a trusted Togle checkout.' }
    $keys = [regex]::Matches([IO.File]::ReadAllText($pin),
        '-----BEGIN PUBLIC KEY-----\s*([a-zA-Z0-9+/=\s]+?)-----END PUBLIC KEY-----')
    if ($keys.Count -ne 1) { throw 'The trusted Togle checkout has no valid release key.' }
    $key = [Convert]::FromBase64String($keys[0].Groups[1].Value)
    if (!('Togle.NativeBootstrapVerifier' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Security.Cryptography;

namespace Togle {
    public static class NativeBootstrapVerifier {
        private const uint X509AsnEncoding = 1;
        private static readonly IntPtr X509PublicKeyInfo = new IntPtr(8);
        private const uint DecodeAlloc = 0x8000;
        private const uint PadPkcs1 = 2;

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        private struct PaddingInfo {
            [MarshalAs(UnmanagedType.LPWStr)] public string Algorithm;
        }

        [DllImport("crypt32.dll")]
        private static extern bool CryptDecodeObjectEx(uint encoding, IntPtr type, byte[] raw,
            uint length, uint flags, IntPtr decode, out IntPtr decoded, ref uint size);
        [DllImport("crypt32.dll")]
        private static extern bool CryptImportPublicKeyInfoEx2(uint encoding, IntPtr decoded,
            uint flags, IntPtr aux, out IntPtr key);
        [DllImport("kernel32.dll")]
        private static extern IntPtr LocalFree(IntPtr memory);
        [DllImport("bcrypt.dll")]
        private static extern int BCryptVerifySignature(IntPtr key, ref PaddingInfo padding,
            byte[] hash, uint hashLength, byte[] signature, uint signatureLength, uint flags);
        [DllImport("bcrypt.dll")]
        private static extern int BCryptDestroyKey(IntPtr key);

        public static bool Verify(byte[] publicKey, byte[] data, byte[] signature) {
            uint decodedSize = 0;
            IntPtr decoded;
            if (!CryptDecodeObjectEx(X509AsnEncoding, X509PublicKeyInfo, publicKey,
                    (uint)publicKey.Length, DecodeAlloc, IntPtr.Zero, out decoded, ref decodedSize)) return false;
            try {
                IntPtr key;
                if (!CryptImportPublicKeyInfoEx2(X509AsnEncoding, decoded, 0, IntPtr.Zero, out key)) return false;
                try {
                    using (var sha = SHA256.Create()) {
                        byte[] hash = sha.ComputeHash(data);
                        var padding = new PaddingInfo { Algorithm = "SHA256" };
                        return BCryptVerifySignature(key, ref padding, hash, (uint)hash.Length,
                            signature, (uint)signature.Length, PadPkcs1) == 0;
                    }
                } finally {
                    BCryptDestroyKey(key);
                }
            } finally {
                LocalFree(decoded);
            }
        }
    }
}
'@
    }
    $signed = [IO.File]::ReadAllBytes($Manifest)
    if (![Togle.NativeBootstrapVerifier]::Verify($key, $signed, [IO.File]::ReadAllBytes($Signature))) {
        throw 'Signature verification failed. The Native host candidate was not staged.'
    }
    $details = [Text.UTF8Encoding]::new($false, $true).GetString($signed) | ConvertFrom-Json
    $name = [IO.Path]::GetFileName($Bundle)
    $entry = if ($details.assets) { $details.assets.PSObject.Properties[$name] }
    $asset = $entry.Value
    if (($details.schema -isnot [int] -and $details.schema -isnot [long]) -or
        $details.schema -ne 1 -or $details.tag -cne $Tag -or
        $entry.Name -cne $name -or $asset.sha256 -cnotmatch '\A[a-f0-9]{64}\z' -or
        ($asset.size -isnot [int] -and $asset.size -isnot [long]) -or $asset.size -le 0) {
        throw 'The signed release manifest does not describe this Native host bundle and tag.'
    }
    if ([IO.FileInfo]::new($Bundle).Length -ne $asset.size -or
        (Get-FileHash -LiteralPath $Bundle -Algorithm SHA256).Hash -ine $asset.sha256) {
        throw 'The Native host bundle does not match the signed release manifest.'
    }
}

function Assert-TogleNativeInstalledSignature(
    [string] $Verifier, [string] $Endpoint, [string] $Tag, [string] $Bundle,
    [string] $Manifest, [string] $Signature
) {
    $oldPreference = $ErrorActionPreference
    $oldExit = $global:LASTEXITCODE
    try {
        $ErrorActionPreference = 'Continue'
        $global:LASTEXITCODE = -1
        & $Verifier $Endpoint verify-update $Manifest $Signature $Tag $Bundle 2>$null | Out-Null
        if ($global:LASTEXITCODE -ne 0) { throw 'Signature verification failed. The Native host candidate was not staged.' }
    } finally {
        $global:LASTEXITCODE = $oldExit
        $ErrorActionPreference = $oldPreference
    }
}

function Expand-TogleNativeSignedHost(
    [string] $Verifier, [string] $Endpoint, [string] $Tag, [string] $Bundle,
    [string] $Manifest, [string] $Signature, [string] $StageDirectory, [bool] $Bootstrap, [bool] $Desktop
) {
    $architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()
    if ($architecture -notin 'x64', 'arm64') { throw 'Unsupported Windows host architecture.' }
    $kind = if ($Desktop) { 'desktop' } else { 'host' }
    $maximum = if ($Desktop) { 896MB } else { 384MB }
    $bundleName = "Togle-Native-$($Tag.Substring(1))-windows-$architecture-$kind.zip"
    if ([IO.Path]::GetFileName($Bundle) -cne $bundleName) {
        throw "Choose the Native Windows host bundle for $Tag and $architecture."
    }
    $bundleCopy = Join-Path $StageDirectory $bundleName
    $manifestCopy = Join-Path $StageDirectory 'togle-update.json'
    $signatureCopy = Join-Path $StageDirectory 'togle-update.json.sig'
    foreach ($file in @(
        @{ source = $Bundle; target = $bundleCopy; limit = $maximum },
        @{ source = $Manifest; target = $manifestCopy; limit = 128KB },
        @{ source = $Signature; target = $signatureCopy; limit = 1KB }
    )) {
        $resolved = (Resolve-Path -LiteralPath $file.source).ProviderPath
        $inputFile = [IO.File]::Open($resolved, 'Open', 'Read', 'Read')
        try {
            $size = $inputFile.Length
            if ($size -lt 1 -or $size -gt $file.limit) { throw 'A Native signed update file has an invalid size.' }
            Copy-TogleNativeUpdateStream $inputFile $file.target $size
        } finally {
            $inputFile.Dispose()
        }
    }
    # Authenticate the same private copy that will be opened as an archive.
    if ($Bootstrap) {
        Assert-TogleNativeBootstrapSignature $Tag $bundleCopy $manifestCopy $signatureCopy
    } else {
        Assert-TogleNativeInstalledSignature $Verifier $Endpoint $Tag $bundleCopy $manifestCopy $signatureCopy
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead($bundleCopy)
    try {
        $files = @(
            @{ name = 'togle-native-host.exe'; limit = 256MB },
            @{ name = 'ghostty-vt.dll'; limit = 128MB }
        )
        if ($Desktop) { $files += @{ name = 'togle-native-terminal.exe'; limit = 512MB } }
        $layoutError = if ($Desktop) {
            'The signed desktop bundle must contain only the Native client, host and Ghostty library.'
        } else { 'The signed bundle must contain only the Native host and Ghostty library.' }
        if ($zip.Entries.Count -ne $files.Count) {
            throw $layoutError
        }
        foreach ($file in $files) {
            $entry = $zip.GetEntry($file.name)
            if (!$entry -or $entry.FullName -cne $file.name -or $entry.Length -lt 1 -or $entry.Length -gt $file.limit) {
                throw $layoutError
            }
        }
        foreach ($file in $files) {
            $entry = $zip.GetEntry($file.name)
            $stream = $entry.Open()
            try {
                Copy-TogleNativeUpdateStream $stream (Join-Path $StageDirectory $file.name) $entry.Length
            } finally {
                $stream.Dispose()
            }
        }
    } finally {
        $zip.Dispose()
    }
    if ($Bootstrap) {
        # The now-authenticated first host must be able to verify later updates.
        $firstHost = Join-Path $StageDirectory 'togle-native-host.exe'
        Assert-TogleNativeInstalledSignature $firstHost $Endpoint $Tag $bundleCopy $manifestCopy $signatureCopy
    }
}

function Set-TogleNativeHost {
    [CmdletBinding(DefaultParameterSetName = 'Install')]
    param(
        [Parameter(Mandatory, ParameterSetName = 'Install')][string] $Executable,
        [Parameter(Mandatory, ParameterSetName = 'Install')][string] $Library,
        [Parameter(Mandatory, ParameterSetName = 'Resume')]
        [ValidatePattern('^[a-f0-9]{64}-[a-f0-9]{64}$')][string] $ResumeRevision,
        [Parameter(ParameterSetName = 'Resume')]
        [ValidatePattern('^[a-f0-9]{64}$')][string] $ResumeDesktop,
        [Parameter(Mandatory, ParameterSetName = 'Signed')][string] $SignedBundle,
        [Parameter(Mandatory, ParameterSetName = 'Signed')]
        [ValidatePattern('\Av[0-9]+\.[0-9]+\.[0-9]+(?:-beta\.[0-9]+)?\z')][string] $ReleaseTag,
        [Parameter(Mandatory, ParameterSetName = 'Signed')][string] $Manifest,
        [Parameter(Mandatory, ParameterSetName = 'Signed')][string] $Signature,
        [Parameter(ParameterSetName = 'Signed')][switch] $Bootstrap,
        [Parameter(Mandatory, ParameterSetName = 'DesktopRollback')][switch] $RollbackDesktop,
        [Parameter(Mandatory, ParameterSetName = 'DesktopOpen')][switch] $OpenDesktop,
        [Parameter(Mandatory)][string] $Endpoint,
        [Parameter(ParameterSetName = 'Install')][switch] $Rollback,
        [Parameter(ParameterSetName = 'Install')][switch] $PrepareReload,
        [switch] $PassThru
    )

    $ErrorActionPreference = 'Stop'
    if ($Endpoint -notmatch '^[a-zA-Z0-9-]{1,180}$') { throw 'Invalid Native Dev endpoint.' }
    if ($PrepareReload -and $Rollback) { throw 'Cannot prepare a live reload during rollback.' }
    $workspace = Get-TogleNativeWorkspacePath $(if ($env:TOGLE_NATIVE_DEV_DATA) {
        $env:TOGLE_NATIVE_DEV_DATA
    } else { Join-Path $env:LOCALAPPDATA 'togle-native-dev' })
    $endpointKey = Get-TogleNativeEndpointKey $Endpoint
    $legacyBase = Join-Path $PSScriptRoot "target/dev-launch/hosts/$endpointKey"
    $base = Join-Path $env:LOCALAPPDATA "togle-native-build/hosts/$endpointKey"
    [IO.Directory]::CreateDirectory($base) | Out-Null
    $recordPath = Join-Path $base 'revision.json'
    $gate = Join-Path $base 'validating'
    $limit = [DateTime]::UtcNow.AddSeconds(20)
    $lock = $null
    $record = $null
    $desktop = $null
    $requestedDesktop = $null
    $isDesktopBundle = $false
    $recoverDesktop = $false
    $desktopWasCommitted = $false
    $recoveredLaunch = $null
    $signedStage = $null
    $canRecordFailure = $false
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
        $legacyRecordPath = Join-Path $legacyBase 'revision.json'
        $recordExists = Test-Path -LiteralPath $recordPath
        $legacyRecordExists = Test-Path -LiteralPath $legacyRecordPath
        $record = if ($recordExists) {
            Get-Content -Raw -LiteralPath $recordPath | ConvertFrom-Json
        } elseif (!$ResumeRevision -and $legacyRecordExists) {
            Get-Content -Raw -LiteralPath $legacyRecordPath | ConvertFrom-Json
        }
        function Save-NativeUpdateRecord([string] $Current, [string] $Previous, [string] $Pending, [string] $Reason) {
            $state = @{ current = $Current; previous = $Previous; pending = $Pending; reason = $Reason; workspace = $workspace }
            if ($desktop.current -or $desktop.previous -or $desktop.pending) { $state.desktop = $desktop }
            $stage = Join-Path $base ([IO.Path]::GetRandomFileName())
            try {
                [IO.File]::WriteAllText($stage, ($state | ConvertTo-Json -Depth 4 -Compress))
                if (Test-Path -LiteralPath $recordPath) {
                    [IO.File]::Replace($stage, $recordPath, [NullString]::Value)
                } else {
                    [IO.File]::Move($stage, $recordPath)
                }
            } finally {
                if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage }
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
        function Get-DesktopClient([string] $Hash) {
            if ($Hash -notmatch '^[a-f0-9]{64}$') { throw 'Invalid Native Dev desktop revision.' }
            $client = Join-Path $base "desktop-clients/$Hash/togle-native-terminal.exe"
            if ((Get-FileHash -LiteralPath $client).Hash.ToLowerInvariant() -ne $Hash) {
                throw 'Native Dev desktop artifact verification failed.'
            }
            $client
        }
        function Get-DesktopLaunch($Choice, [string] $Revision) {
            $client = Get-DesktopClient $Choice.client
            $desktopFiles = Get-NativeFiles $Choice.host
            @{ Program = $client; Library = $desktopFiles.Ghostty; RecordPath = $recordPath; Revision = $Revision }
        }
        function Assert-DesktopHealth($Choice, $Files, [string] $State) {
            $client = Get-DesktopClient $Choice.client
            $arguments = @(('"' + $Files.Ghostty + '"'), 'check-desktop', $Endpoint, $Files.Revision, $State)
            $probe = Start-Process -FilePath $client -ArgumentList $arguments -WindowStyle Hidden -PassThru
            try {
                if (!$probe.WaitForExit(20000)) {
                    $probe.Kill()
                    $probe.WaitForExit(3000) | Out-Null
                    throw 'The Native Dev desktop did not finish its health check.'
                }
                if ($probe.ExitCode -ne 0) {
                    throw "The Native Dev desktop failed its health check (exit $($probe.ExitCode))."
                }
            } finally {
                $probe.Dispose()
            }
        }
        function Set-ActiveDesktop {
            if ($requestedDesktop -and ($desktop.current.host -ne $requestedDesktop.host -or
                $desktop.current.client -ne $requestedDesktop.client)) {
                $desktop.previous = $desktop.current
                $desktop.current = $requestedDesktop
            }
            $desktop.pending = $null
        }
        if ($ResumeRevision) {
            if ($ResumeRevision -ne $record.pending -or
                [string]$ResumeDesktop -ne [string]$record.desktop.pending.client) {
                if ($PassThru) { return @{ Superseded = $true; Pending = $false; RecordPath = $recordPath } }
                return
            }
            if ($record.workspace -and $record.workspace -ne $workspace) {
                throw 'This staged update belongs to a different Native Dev workspace.'
            }
            $candidate = $ResumeRevision
            # A read-only check avoids hashing both large Dev builds on every busy poll.
            if ($record.reason -eq 'Host has active sessions' -and (Test-TogleNativeSessionsActive $Endpoint)) {
                if ($PassThru) {
                    return @{
                        Revision = $candidate; DesktopRevision = $ResumeDesktop
                        Pending = $true; Reason = $record.reason; RecordPath = $recordPath
                    }
                }
                return
            }
        }

        $owner = Get-TogleNativeEndpointOwner $Endpoint $workspace
        $gatePresent = Test-Path -LiteralPath $gate
        if ($Bootstrap) {
            function Assert-BootstrapDirectories {
                Assert-TogleNativeBootstrapDirectory $workspace 'Signed Native Dev bootstrap requires an empty workspace directory.'
                Assert-TogleNativeBootstrapDirectory $legacyBase 'The endpoint has artifacts in an earlier Native Dev host cache.'
            }
            $cached = Get-ChildItem -LiteralPath $base -Directory | Where-Object Name -match '^[a-f0-9]{20}-[a-f0-9]{20}$'
            $desktopCached = Test-Path -LiteralPath (Join-Path $base 'desktop-clients')
            if ($recordExists -or $legacyRecordExists -or $owner.Listening -or $gatePresent -or $cached -or $desktopCached) {
                throw 'Signed Native Dev bootstrap requires an unused endpoint with no installed or staged host.'
            }
            Assert-BootstrapDirectories
        }
        if ($owner.Listening -and !$owner.WorkspaceMatches) {
            throw 'This endpoint belongs to a different Native Dev workspace, or its workspace could not be verified.'
        }
        if ($gatePresent) {
            $gateWorkspace = [IO.File]::ReadAllText($gate)
            if (($gateWorkspace -and $gateWorkspace -ne $workspace) -or
                (!$gateWorkspace -and !$owner.WorkspaceMatches -and $record.workspace -ne $workspace)) {
                throw 'This validation is waiting for its original Native Dev workspace.'
            }
        }
        if ($record -and $record.workspace -ne $workspace) {
            if ($record.workspace -and ($owner.Listening -or $gatePresent -or $Rollback -or $RollbackDesktop -or $OpenDesktop)) {
                throw 'This endpoint is already assigned to a different Native Dev workspace.'
            }
            if (!$owner.WorkspaceMatches -and !$gatePresent) {
                if ($Rollback -and $record.previous) { throw 'The workspace for this earlier rollback could not be verified.' }
                $record = $null
            }
        }

        $desktop = @{
            current = $record.desktop.current
            previous = $record.desktop.previous
            pending = $record.desktop.pending
        }
        if ($ResumeRevision) {
            if ($record.pending -ne $candidate) {
                if ($PassThru) { return @{ Superseded = $true; Pending = $false; RecordPath = $recordPath } }
                return
            }
            $requestedDesktop = $desktop.pending
            if ($requestedDesktop -and $requestedDesktop.host -ne $candidate) {
                throw 'The staged client does not match its Native Dev host.'
            }
        } elseif ($OpenDesktop) {
            $pendingPair = $record.pending -and $desktop.pending
            if ($gatePresent -or ($pendingPair -and !$owner.Listening)) {
                if (($gatePresent -and $gateWorkspace -ne $workspace) -or $record.workspace -ne $workspace) {
                    throw 'The validation gate could not be bound to this Native Dev desktop workspace.'
                }
                $recoverDesktop = $true
                $desktopWasCommitted = !$record.pending
                $candidate = if ($desktopWasCommitted) { $record.current } else { $record.pending }
                $requestedDesktop = if ($desktopWasCommitted) { $desktop.current } else { $desktop.pending }
                if (!$requestedDesktop -or $requestedDesktop.host -ne $candidate) {
                    throw 'The staged update has no matching signed Native Dev desktop revision.'
                }
                Get-DesktopClient $requestedDesktop.client | Out-Null
            } else {
                if (!$desktop.current -or !$record.current) { throw 'No signed Native Dev desktop is installed for this endpoint.' }
                $candidate = $record.current
            }
        } elseif ($RollbackDesktop) {
            $requestedDesktop = $desktop.previous
            if (!$requestedDesktop) { throw 'No signed Native Dev desktop rollback is recorded.' }
            $candidate = $requestedDesktop.host
        } elseif ($Rollback) {
            $candidate = $record.previous
            if (!$candidate) { throw 'No Native Dev rollback is recorded.' }
        } else {
            if ($SignedBundle) {
                $isDesktopBundle = [IO.Path]::GetFileName($SignedBundle) -cmatch '-desktop\.zip\z'
                $verifier = if (!$Bootstrap) {
                    if (!$record.current) { throw 'A signed update requires an installed trusted Native host.' }
                    (Get-NativeFiles $record.current).Program
                }
                $signedStage = Join-Path $base ('signed-' + [guid]::NewGuid().ToString('N'))
                [IO.Directory]::CreateDirectory($signedStage) | Out-Null
                Expand-TogleNativeSignedHost $verifier $Endpoint $ReleaseTag $SignedBundle $Manifest $Signature $signedStage $Bootstrap $isDesktopBundle
                if ($Bootstrap) {
                    Assert-BootstrapDirectories
                    if ((Get-TogleNativeEndpointOwner $Endpoint $workspace).Listening) {
                        throw 'Another host is now serving the Native Dev endpoint. The existing host was not stopped.'
                    }
                }
                $Executable = Join-Path $signedStage 'togle-native-host.exe'
                $Library = Join-Path $signedStage 'ghostty-vt.dll'
            }
            $hostHash = (Get-FileHash -LiteralPath $Executable).Hash.ToLowerInvariant()
            $libraryHash = (Get-FileHash -LiteralPath $Library).Hash.ToLowerInvariant()
            $candidate = "$hostHash-$libraryHash"
            if ($isDesktopBundle) {
                $sourceClient = Join-Path $signedStage 'togle-native-terminal.exe'
                $clientHash = (Get-FileHash -LiteralPath $sourceClient).Hash.ToLowerInvariant()
                $clientFolder = Join-Path $base "desktop-clients/$clientHash"
                $clientFile = Join-Path $clientFolder 'togle-native-terminal.exe'
                [IO.Directory]::CreateDirectory($clientFolder) | Out-Null
                if (!(Test-Path -LiteralPath $clientFile)) {
                    Move-Item -LiteralPath $sourceClient -Destination $clientFile
                }
                Get-DesktopClient $clientHash | Out-Null
                $requestedDesktop = @{ host = $candidate; client = $clientHash }
            }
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

        function Get-NativeStatus([string] $Client) {
            $info = Get-TogleNativeHostInfo $Endpoint
            if ($info) { return $info }
            # Older protocols can still answer through their own client.
            $ErrorActionPreference = 'Continue'
            $status = & $Client $Endpoint status 2>$null
            if ($LASTEXITCODE -eq 0) { ($status | ConvertFrom-Json).data }
        }
        function Show-CopyNotice {
            $words = 'Togle copies your data before this update. This can take a minute.'
            Write-Host $words
            # A shortcut starts this script without a window to read it in.
            try {
                Add-Type -AssemblyName System.Windows.Forms, System.Drawing
                $notice = [Windows.Forms.NotifyIcon]::new()
                $notice.Icon = [Drawing.SystemIcons]::Information
                $notice.Text = 'Togle'
                $notice.Visible = $true
                $notice.ShowBalloonTip(10000, 'Togle', $words, 'Info')
                $notice
            } catch { Write-Host 'Windows could not show this as a notification.' }
        }
        function Start-NativeHost($Files, [bool] $Staged) {
            $saved = @{
                TOGLE_GHOSTTY_VT = $env:TOGLE_GHOSTTY_VT
                TOGLE_NATIVE_UPDATE_GATE = $env:TOGLE_NATIVE_UPDATE_GATE
                TOGLE_NATIVE_HOST_REVISION = $env:TOGLE_NATIVE_HOST_REVISION
                TOGLE_NATIVE_DEV_DATA = $env:TOGLE_NATIVE_DEV_DATA
            }
            try {
                $env:TOGLE_GHOSTTY_VT = $Files.Ghostty
                $env:TOGLE_NATIVE_UPDATE_GATE = $gate
                $env:TOGLE_NATIVE_HOST_REVISION = $Files.Revision
                $env:TOGLE_NATIVE_DEV_DATA = $workspace
                $errorLog = Join-Path (Split-Path -Parent $Files.Program) 'host.stderr'
                $options = @{
                    FilePath = $Files.Program
                    ArgumentList = @($Endpoint, 'serve')
                    WindowStyle = 'Hidden'
                    RedirectStandardError = $errorLog
                    PassThru = $true
                }
                $process = Start-Process @options
                # The first start of a version copies the data before it
                # answers. That takes as long as the disk needs.
                $partial = Join-Path $workspace 'data-before-update.partial'
                $began = [DateTime]::UtcNow
                $limit = $began.AddMinutes(2)
                do {
                    Start-Sleep -Milliseconds 120
                    if ($process.HasExited) { break }
                    if (Test-Path -LiteralPath $partial -PathType Container) {
                        $limit = [DateTime]::UtcNow.AddMinutes(2)
                        if (!$said -and [DateTime]::UtcNow -ge $began.AddSeconds(2)) {
                            $said = $true
                            $notice = Show-CopyNotice
                        }
                        continue
                    }
                    $status = Get-NativeStatus $Files.Program
                    if ($status.revision -eq $Files.Revision -and [bool]$status.staged -eq $Staged) {
                        $owner = Get-TogleNativeEndpointOwner $Endpoint $workspace
                        if ($owner.ProcessId -eq $process.Id -and $owner.WorkspaceMatches) { return }
                    }
                } while ([DateTime]::UtcNow -lt $limit)
                if (!$process.HasExited) {
                    $process.Kill()
                    $process.WaitForExit(3000) | Out-Null
                }
                $reason = Get-Content -LiteralPath $errorLog -Encoding UTF8 -ErrorAction SilentlyContinue |
                    Where-Object { $_ -clike 'Error: *' } | Select-Object -Last 1
                if ($reason) { $reason = ' ' + $reason.Substring(7) }
                throw "Native Dev host failed its health check.$reason See $errorLog"
            } finally {
                if ($notice) { $notice.Dispose() }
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
        if ($Bootstrap -and $live) {
            throw 'Another host is now serving the Native Dev endpoint. The existing host was not stopped.'
        }
        if ($owner.Listening -and !$live) { throw 'The running Native Dev host did not answer its status check.' }
        if ($live) {
            $verified = Get-TogleNativeEndpointOwner $Endpoint $workspace
            if (!$verified.WorkspaceMatches -or ($owner.Listening -and $verified.ProcessId -ne $owner.ProcessId)) {
                throw 'The live Native Dev workspace could not be verified.'
            }
        }
        if ($recoverDesktop -and $live) {
            if (!$live.staged -or $live.revision -ne $candidate) {
                throw 'The running host does not match the staged Native Dev desktop.'
            }
            $running = Get-Process -Id $verified.ProcessId
            try {
                if (!$running.Path -or (Get-FileHash -LiteralPath $running.Path).Hash -ine ($candidate -split '-', 2)[0]) {
                    throw 'The staged Native Dev host files could not be verified.'
                }
            } finally {
                $running.Dispose()
            }
        }
        if ($OpenDesktop -and !$recoverDesktop) {
            if ($live -and $live.revision -ne $candidate) {
                throw 'The active Native Dev host does not match its recorded revision.'
            }
            $launch = Get-DesktopLaunch $desktop.current $candidate
            if (!$live) { Start-NativeHost $files $false }
            return $launch
        }
        if ($PrepareReload) {
            # Exercise the exact installed executable before the old window is
            # asked to close. No control requests, gate or revision record writes.
            $format = & $files.Program $Endpoint store-format
            if ($LASTEXITCODE -ne 0 -or $format -notmatch '^\d+$') { throw 'Unknown Native Dev store format.' }
            if ($live -and [string]$live.store -ne $format) { throw 'Native Dev needs an explicit store migration.' }
            return
        }
        $canRecordFailure = $true
        if ($live.revision -eq $candidate -and !$live.staged) {
            if ($requestedDesktop) { Assert-DesktopHealth $requestedDesktop $files 'active' }
            Set-ActiveDesktop
            if ($requestedDesktop -or $record.workspace -ne $workspace -or $record.pending -or $record.reason) {
                Save-NativeUpdateRecord $candidate $record.previous '' ''
            }
            if ($PassThru) { return @{ Revision = $candidate; Pending = $false; RecordPath = $recordPath } }
            return
        }
        $previous = $null
        $previousId = if ($desktopWasCommitted) {
            $record.previous
        } elseif (!$live.staged -and $live.revision -match '^[a-f0-9]{64}-[a-f0-9]{64}$') {
            $live.revision
        } else { $record.current }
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
        $reuseStaged = $live -and $live.staged -and $live.revision -eq $candidate -and $gatePresent
        if ($live -and !$reuseStaged) {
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
                    'A call is being written down',
                    'Meeting notes are being written',
                    'A calendar is being changed',
                    'An Inbox agent is still answering',
                    'Geni is still answering'
                )
                if (!$waiting) { throw "Could not stop Native Dev safely. $reason" }
                $desktop.pending = $requestedDesktop
                if ($record.workspace -ne $workspace -or $record.pending -ne $candidate -or $record.reason -ne $reason -or
                    [string]$record.desktop.pending.client -ne [string]$requestedDesktop.client) {
                    Save-NativeUpdateRecord $live.revision $record.previous $candidate $reason
                    Write-Host "Native Dev update staged. $reason"
                }
                if ($PassThru) {
                    return @{
                        Revision = $candidate; DesktopRevision = $requestedDesktop.client
                        Pending = $true; Reason = $reason; RecordPath = $recordPath
                    }
                }
                return
            }
            $limit = [DateTime]::UtcNow.AddSeconds(10)
            while (Get-NativeStatus $operator) {
                if ([DateTime]::UtcNow -gt $limit) { throw 'The prior Native Dev host is still stopping.' }
                Start-Sleep -Milliseconds 125
            }
        }

        if (!$desktopWasCommitted) {
            $desktop.pending = $requestedDesktop
            Save-NativeUpdateRecord $previousId $record.previous $candidate 'Checking the staged host.'
            [IO.File]::WriteAllText($gate, $workspace)
        }
        $canRecordFailure = $false
        $releaseGate = $false
        try {
            if (!$reuseStaged) { Start-NativeHost $files $true }
            if ($requestedDesktop) { Assert-DesktopHealth $requestedDesktop $files 'staged' }
            $rollbackRevision = if ($previous) { $previous.Revision } else { $record.previous }
            Set-ActiveDesktop
            Save-NativeUpdateRecord $candidate $rollbackRevision '' ''
            $releaseGate = $true
        } catch {
            $failure = $_
            $candidateOwner = Get-TogleNativeEndpointOwner $Endpoint $workspace
            if ($candidateOwner.Listening) {
                $staged = Get-NativeStatus $files.Program
                if ($staged.revision -ne $candidate -or !$staged.staged -or !$candidateOwner.WorkspaceMatches) {
                    throw 'Native Dev could not safely close the staged host for recovery.'
                }
                $process = Get-Process -Id $candidateOwner.ProcessId -ErrorAction SilentlyContinue
                $ErrorActionPreference = 'Continue'
                & $files.Program $Endpoint shutdown 2>$null | Out-Null
                $closed = $LASTEXITCODE -eq 0
                $ErrorActionPreference = 'Stop'
                if (!$closed -or ($process -and !$process.WaitForExit(10000))) {
                    throw 'Native Dev could not safely close the staged host for recovery.'
                }
            }
            if ($previous) { Start-NativeHost $previous $true }
            $lastPrevious = $record.previous
            if ($desktopWasCommitted) {
                $desktop.current = $record.desktop.previous
                $desktop.previous = $null
                $lastPrevious = ''
            } else {
                $desktop.current = $record.desktop.current
                $desktop.previous = $record.desktop.previous
            }
            $desktop.pending = $null
            Save-NativeUpdateRecord $previousId $lastPrevious '' $failure.Exception.Message
            $releaseGate = $true
            if ($recoverDesktop -and $previous -and $desktop.current) {
                $recoveredLaunch = Get-DesktopLaunch $desktop.current $previousId
            } else { throw $failure }
        } finally {
            if ($releaseGate -and (Test-Path -LiteralPath $gate)) { Remove-Item -LiteralPath $gate }
        }
        if ($recoveredLaunch) { return $recoveredLaunch }
        Write-Host "Native Dev host revision $($candidate.Substring(0, 12)) is active."
        # Its first answer without the gate comes after it took the data. Then
        # the copy of the earlier data has its place and the log names it.
        Get-NativeStatus $files.Program | Out-Null
        $errorLog = Join-Path (Split-Path -Parent $files.Program) 'host.stderr'
        Get-Content -LiteralPath $errorLog -Encoding UTF8 -ErrorAction SilentlyContinue |
            Where-Object { $_ -clike 'Togle copied your data*' } |
            ForEach-Object { Write-Host $_ }
        if ($recoverDesktop) { return (Get-DesktopLaunch $desktop.current $candidate) }
        if ($PassThru) { return @{ Revision = $candidate; Pending = $false; RecordPath = $recordPath } }
    } catch {
        if ($canRecordFailure -and $ResumeRevision -and $ResumeRevision -eq $record.pending) {
            $desktop.pending = $null
            Save-NativeUpdateRecord $record.current $record.previous '' $_.Exception.Message
        }
        throw
    } finally {
        try {
            if ($signedStage -and (Test-Path -LiteralPath $signedStage)) {
                foreach ($file in (Get-ChildItem -LiteralPath $signedStage -File -Force)) {
                    [IO.File]::Delete($file.FullName)
                }
                [IO.Directory]::Delete($signedStage)
            }
        } finally {
            $lock.Dispose()
        }
    }
}

function Wait-TogleNativeHost {
    param(
        [Parameter(Mandatory)][string] $Endpoint,
        [Parameter(Mandatory)][string] $Revision,
        [ValidatePattern('^[a-f0-9]{64}$')][string] $DesktopRevision,
        [ValidateRange(1, 60)][int] $PollSeconds = 5,
        [Diagnostics.Process] $Window
    )

    $request = @{ Endpoint = $Endpoint; ResumeRevision = $Revision; PassThru = $true }
    if ($DesktopRevision) { $request.ResumeDesktop = $DesktopRevision }
    do {
        if ($Window) {
            if ($Window.WaitForExit($PollSeconds * 1000)) { return }
        } else {
            Start-Sleep -Seconds $PollSeconds
        }
        $status = Set-TogleNativeHost @request
    } while ($status.Pending)
    $status
}

function Start-TogleNativeDesktop {
    param([Parameter(Mandatory)][string] $Endpoint, [switch] $PassThru, [switch] $CheckWorkspace)
    $launch = Set-TogleNativeHost -Endpoint $Endpoint -OpenDesktop
    $savedRecord = $env:TOGLE_NATIVE_HOST_UPDATE_RECORD
    try {
        $env:TOGLE_NATIVE_HOST_UPDATE_RECORD = $launch.RecordPath
        $library = '"' + $launch.Library + '"'
        if ($CheckWorkspace) {
            $arguments = @($library, 'check-desktop', $Endpoint, $launch.Revision, 'workspace')
            Start-Process -FilePath $launch.Program -ArgumentList $arguments -WindowStyle Hidden -PassThru:$PassThru
        } else {
            $arguments = @($library, 'workspace', $Endpoint)
            Start-Process -FilePath $launch.Program -ArgumentList $arguments -NoNewWindow -PassThru:$PassThru
        }
    } finally {
        [Environment]::SetEnvironmentVariable('TOGLE_NATIVE_HOST_UPDATE_RECORD', $savedRecord, 'Process')
    }
}
