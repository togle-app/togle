function Test-TogleNativeSessionsActive([string] $Endpoint) {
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
                    throw 'The host did not reply to the session check.'
                }
                $offset += $read.Result
            }
            ,$bytes
        }
        $pipe.Connect(250)
        $request = [Text.Encoding]::UTF8.GetBytes('{"version":1,"action":{"action":"list"}}')
        $header = [BitConverter]::GetBytes([uint32]$request.Length)
        $pipe.Write($header, 0, $header.Length)
        $pipe.Write($request, 0, $request.Length)
        $pipe.Flush()
        $size = [BitConverter]::ToUInt32((Read-UpdateBytes 4), 0)
        if ($size -eq 0 -or $size -gt 512KB) { return $false }
        $reply = [Text.Encoding]::UTF8.GetString((Read-UpdateBytes $size)) | ConvertFrom-Json
        return ($reply.result -eq 'sessions' -and @($reply.data | Where-Object { !$_.ended }).Count -gt 0)
    } catch {
        return $false
    } finally {
        $pipe.Dispose()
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
    $pin = Join-Path (Split-Path -Parent $PSScriptRoot) 'src/main/release-key.ts'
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
    [string] $Manifest, [string] $Signature, [string] $StageDirectory, [bool] $Bootstrap
) {
    $architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()
    if ($architecture -notin 'x64', 'arm64') { throw 'Unsupported Windows host architecture.' }
    $bundleName = "Togle-Native-$($Tag.Substring(1))-windows-$architecture-host.zip"
    if ([IO.Path]::GetFileName($Bundle) -cne $bundleName) {
        throw "Choose the Native Windows host bundle for $Tag and $architecture."
    }
    $bundleCopy = Join-Path $StageDirectory $bundleName
    $manifestCopy = Join-Path $StageDirectory 'togle-update.json'
    $signatureCopy = Join-Path $StageDirectory 'togle-update.json.sig'
    foreach ($file in @(
        @{ source = $Bundle; target = $bundleCopy; limit = 384MB },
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
        if ($zip.Entries.Count -ne $files.Count) {
            throw 'The signed bundle must contain only the Native host and Ghostty library.'
        }
        foreach ($file in $files) {
            $entry = $zip.GetEntry($file.name)
            if (!$entry -or $entry.FullName -cne $file.name -or $entry.Length -lt 1 -or $entry.Length -gt $file.limit) {
                throw 'The signed bundle must contain only the Native host and Ghostty library.'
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
        [Parameter(Mandatory, ParameterSetName = 'Signed')][string] $SignedBundle,
        [Parameter(Mandatory, ParameterSetName = 'Signed')]
        [ValidatePattern('\Av[0-9]+\.[0-9]+\.[0-9]+(?:-beta\.[0-9]+)?\z')][string] $ReleaseTag,
        [Parameter(Mandatory, ParameterSetName = 'Signed')][string] $Manifest,
        [Parameter(Mandatory, ParameterSetName = 'Signed')][string] $Signature,
        [Parameter(ParameterSetName = 'Signed')][switch] $Bootstrap,
        [Parameter(Mandatory)][string] $Endpoint,
        [Parameter(ParameterSetName = 'Install')][switch] $Rollback,
        [switch] $PassThru
    )

    $ErrorActionPreference = 'Stop'
    if ($Endpoint -notmatch '^[a-zA-Z0-9-]{1,180}$') { throw 'Invalid Native Dev endpoint.' }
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
        if ($ResumeRevision) {
            if ($ResumeRevision -ne $record.pending) {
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
                    return @{ Revision = $candidate; Pending = $true; Reason = $record.reason; RecordPath = $recordPath }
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
            if ($recordExists -or $legacyRecordExists -or $owner.Listening -or $gatePresent -or $cached) {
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
            if ($record.workspace -and ($owner.Listening -or $gatePresent -or $Rollback)) {
                throw 'This endpoint is already assigned to a different Native Dev workspace.'
            }
            if (!$owner.WorkspaceMatches -and !$gatePresent) {
                if ($Rollback -and $record.previous) { throw 'The workspace for this earlier rollback could not be verified.' }
                $record = $null
            }
        }

        if ($ResumeRevision) {
            if ($record.pending -ne $candidate) {
                if ($PassThru) { return @{ Superseded = $true; Pending = $false; RecordPath = $recordPath } }
                return
            }
        } elseif ($Rollback) {
            $candidate = $record.previous
            if (!$candidate) { throw 'No Native Dev rollback is recorded.' }
        } else {
            if ($SignedBundle) {
                $verifier = if (!$Bootstrap) {
                    if (!$record.current) { throw 'A signed update requires an installed trusted Native host.' }
                    (Get-NativeFiles $record.current).Program
                }
                $signedStage = Join-Path $base ('signed-' + [guid]::NewGuid().ToString('N'))
                [IO.Directory]::CreateDirectory($signedStage) | Out-Null
                Expand-TogleNativeSignedHost $verifier $Endpoint $ReleaseTag $SignedBundle $Manifest $Signature $signedStage $Bootstrap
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
            $ErrorActionPreference = 'Continue'
            $status = & $Client $Endpoint status 2>$null
            if ($LASTEXITCODE -eq 0) { ($status | ConvertFrom-Json).data }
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
                $limit = [DateTime]::UtcNow.AddSeconds(10)
                do {
                    Start-Sleep -Milliseconds 120
                    if ($process.HasExited) { break }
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
                throw "Native Dev host failed its health check. See $errorLog"
            } finally {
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
        $canRecordFailure = $true
        if ($live.revision -eq $candidate -and !$live.staged) {
            if ($record.workspace -ne $workspace -or $record.pending -or $record.reason) {
                Save-NativeUpdateRecord $candidate $record.previous '' ''
            }
            if ($PassThru) { return @{ Revision = $candidate; Pending = $false; RecordPath = $recordPath } }
            return
        }
        $previous = $null
        $previousId = if (!$live.staged -and $live.revision -match '^[a-f0-9]{64}-[a-f0-9]{64}$') {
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
        if ($live -and $live.staged -and $live.revision -eq $candidate -and $gatePresent) {
            $rollbackRevision = if ($previous) { $previous.Revision } else { $record.previous }
            Save-NativeUpdateRecord $candidate $rollbackRevision '' ''
            Remove-Item -LiteralPath $gate
            if ($PassThru) { return @{ Revision = $candidate; Pending = $false; RecordPath = $recordPath } }
            return
        }
        if ($live) {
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
                    'Geni is still answering'
                )
                if (!$waiting) { throw "Could not stop Native Dev safely. $reason" }
                if ($record.workspace -ne $workspace -or $record.pending -ne $candidate -or $record.reason -ne $reason) {
                    Save-NativeUpdateRecord $live.revision $record.previous $candidate $reason
                    Write-Host "Native Dev update staged. $reason"
                }
                if ($PassThru) {
                    return @{ Revision = $candidate; Pending = $true; Reason = $reason; RecordPath = $recordPath }
                }
                return
            }
            $limit = [DateTime]::UtcNow.AddSeconds(10)
            while (Get-NativeStatus $operator) {
                if ([DateTime]::UtcNow -gt $limit) { throw 'The prior Native Dev host is still stopping.' }
                Start-Sleep -Milliseconds 125
            }
        }

        Save-NativeUpdateRecord $previousId $record.previous $candidate 'Checking the staged host.'
        [IO.File]::WriteAllText($gate, $workspace)
        try {
            Start-NativeHost $files $true
            $rollbackRevision = if ($previous) { $previous.Revision } else { $record.previous }
            Save-NativeUpdateRecord $candidate $rollbackRevision '' ''
        } catch {
            $failure = $_
            $ErrorActionPreference = 'Continue'
            $staged = Get-NativeStatus $files.Program
            if ($staged.revision -eq $candidate -and $staged.staged -and
                (Get-TogleNativeEndpointOwner $Endpoint $workspace).WorkspaceMatches) {
                & $files.Program $Endpoint shutdown 2>$null | Out-Null
            }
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
        if ($PassThru) { return @{ Revision = $candidate; Pending = $false; RecordPath = $recordPath } }
    } catch {
        if ($canRecordFailure -and $ResumeRevision -and $ResumeRevision -eq $record.pending) {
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
        [ValidateRange(1, 60)][int] $PollSeconds = 5,
        [Diagnostics.Process] $Window
    )

    do {
        if ($Window) {
            if ($Window.WaitForExit($PollSeconds * 1000)) { return }
        } else {
            Start-Sleep -Seconds $PollSeconds
        }
        $status = Set-TogleNativeHost -Endpoint $Endpoint -ResumeRevision $Revision -PassThru
    } while ($status.Pending)
    $status
}
