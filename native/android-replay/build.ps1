param(
    [Parameter(Mandatory)] [string] $Sdk,
    [Parameter(Mandatory)] [string] $Ndk,
    [Parameter(Mandatory)] [string] $Jdk,
    [Parameter(Mandatory)] [string] $Ghostty,
    [ValidateSet("x86_64", "arm64-v8a")] [string] $Abi = "x86_64",
    [string] $Gradle,
    [switch] $Workspace,
    [switch] $Fixture,
    [ValidateSet("dev", "beta", "production")] [string] $ReleaseChannel = "dev",
    [string] $VersionName,
    [int] $VersionCode,
    [int] $PreviousVersionCode,
    [string] $DevSigningTarget
)

$ErrorActionPreference = "Stop"
$windowsHost = [Environment]::OSVersion.Platform -eq [PlatformID]::Win32NT
$exe = if ($windowsHost) { ".exe" } else { "" }
$batch = if ($windowsHost) { ".bat" } else { "" }
$cmd = if ($windowsHost) { ".cmd" } else { "" }
$cacheHome = if ($windowsHost) { $env:LOCALAPPDATA } else { Join-Path $HOME ".cache" }
$ndkHost = if ($windowsHost) { "windows-x86_64" } elseif ($IsMacOS) { "darwin-x86_64" } elseif ($IsLinux) { "linux-x86_64" } else { throw "Unsupported Android build host." }
$releaseChannel = $ReleaseChannel.ToLowerInvariant()
$releaseBuild = $releaseChannel -ne "dev"
$signingPasswordNames = @("TOGLE_NATIVE_ANDROID_RELEASE_STORE_PASSWORD", "TOGLE_NATIVE_ANDROID_RELEASE_KEY_PASSWORD")

function Invoke-TogleBuildTool {
    param([string] $Program, [string[]] $Arguments, [switch] $UseReleasePasswords)
    $passwords = @{}
    try {
        if (!$UseReleasePasswords) {
            foreach ($name in $signingPasswordNames) {
                $passwords[$name] = [Environment]::GetEnvironmentVariable($name)
                [Environment]::SetEnvironmentVariable($name, $null, "Process")
            }
        }
        & $Program @Arguments
        if ($LASTEXITCODE -ne 0) {
            throw "$Program exited with code $LASTEXITCODE"
        }
    } finally {
        foreach ($name in $passwords.Keys) {
            [Environment]::SetEnvironmentVariable($name, $passwords[$name], "Process")
        }
    }
}

function Get-TogleAndroidDevKey {
    param([string] $SigningTarget, [string] $LegacyTarget)
    $key = Join-Path $SigningTarget "android-replay/debug.keystore"
    if ([IO.File]::Exists($key)) { return $key }
    $folder = Split-Path -Parent $key
    [IO.Directory]::CreateDirectory($folder) | Out-Null
    $pending = Join-Path $folder (".key-" + [guid]::NewGuid().ToString("N") + ".keystore")
    try {
        $legacyKey = Join-Path $LegacyTarget "android-replay/debug.keystore"
        if ([IO.File]::Exists($legacyKey)) {
            [IO.File]::Copy($legacyKey, $pending)
        } else {
            Invoke-TogleBuildTool (Join-Path $env:JAVA_HOME "bin/keytool$exe") @(
                "-genkeypair", "-keystore", $pending, "-storepass", "android", "-keypass", "android",
                "-alias", "togle-native-debug", "-keyalg", "RSA", "-keysize", "2048", "-validity", "3650",
                "-dname", "CN=Togle Native Dev") | Out-Null
        }
        try { [IO.File]::Move($pending, $key) }
        catch [IO.IOException] { if (![IO.File]::Exists($key)) { throw } }
    } finally {
        if ([IO.File]::Exists($pending)) { Remove-Item -LiteralPath $pending }
    }
    return $key
}

function Get-TogleAndroidReleaseServices {
    param([string] $Channel)
    $betaOrigin = "https://ipqnsfzjepjhdbbpwjfu.supabase.co"
    $betaRelay = "wss://togle-courier.togle.app/v1"
    $productionRelayHost = "prod-relay.togle.app"
    if ($Channel -eq "beta") {
        $account = $env:TOGLE_ACCOUNT_SUPABASE_URL
        $public = $env:TOGLE_ACCOUNT_SUPABASE_KEY
        $relay = $betaRelay
    } else {
        $account = $env:TOGLE_PRODUCTION_ACCOUNT_URL
        $public = $env:TOGLE_PRODUCTION_ACCOUNT_KEY
        $relay = $env:TOGLE_PRODUCTION_RELAY
    }
    $accountUri = $null
    $relayUri = $null
    if (![Uri]::TryCreate($account, [UriKind]::Absolute, [ref]$accountUri) -or
        $accountUri.Scheme -ne "https" -or $accountUri.IsLoopback -or $accountUri.Host.EndsWith(".") -or
        $accountUri.AbsolutePath -ne "/" -or $accountUri.UserInfo -or $accountUri.Query -or $accountUri.Fragment -or
        ![Uri]::TryCreate($relay, [UriKind]::Absolute, [ref]$relayUri) -or
        $relayUri.Scheme -ne "wss" -or !$relayUri.IsDefaultPort -or
        $relayUri.AbsolutePath -ne "/v1" -or $relayUri.UserInfo -or $relayUri.Query -or $relayUri.Fragment) {
        throw "Configure an HTTPS account origin and the WSS Togle relay for the selected release channel."
    }
    $origin = $accountUri.GetLeftPart([UriPartial]::Authority)
    if (($Channel -eq "beta" -and $origin -ne $betaOrigin) -or
        ($Channel -eq "production" -and ($accountUri.Host -eq ([Uri]$betaOrigin).Host -or $relayUri.Host -cne $productionRelayHost))) {
        throw "Use the account and relay for the selected release channel."
    }
    $isPublic = $public -cmatch '^sb_publishable_[A-Za-z0-9_-]+$'
    if (!$isPublic -and $public -cmatch '^[A-Za-z0-9_-]+\.([A-Za-z0-9_-]+)\.[A-Za-z0-9_-]+$') {
        try {
            $claims = $Matches[1].Replace('-', '+').Replace('_', '/')
            $claims += '=' * ((4 - ($claims.Length % 4)) % 4)
            $isPublic = (([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($claims)) | ConvertFrom-Json).role -ceq 'anon')
        } catch { $isPublic = $false }
    }
    if (!$isPublic) { throw "Use the release account service's publishable or anon client key." }
    @{
        TOGLE_NATIVE_ACCOUNT_URL = $origin
        TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY = $public
        TOGLE_NATIVE_RELAY_URL = $relayUri.AbsoluteUri
    }
}

function Assert-TogleAndroidLibrary {
    param([string] $ReadElf, [string] $Library, [string] $Architecture, [switch] $Require16KiB)
    $name = [IO.Path]::GetFileName($Library)
    $headers = Invoke-TogleBuildTool $ReadElf @("--wide", "--file-header", "--program-headers", $Library)
    $machine = if ($Architecture -eq "arm64-v8a") { "AArch64" } else { "Advanced Micro Devices X86-64" }
    if (!($headers -match "^\s*Machine:\s+$machine\s*$")) { throw "$name does not match $Architecture." }
    if (!$Require16KiB) { return }
    $segments = @($headers | Select-String '^\s*LOAD\s+.*\s0x([0-9a-fA-F]+)\s*$')
    if (!$segments.Count -or @($segments | Where-Object {
        [Convert]::ToInt64($_.Matches[0].Groups[1].Value, 16) -lt 16384
    }).Count) {
        throw "$name needs 16 KiB ELF segment alignment for release."
    }
}

function Get-TogleGradle {
    $version = "9.4.1"
    $cache = if ($env:CARGO_TARGET_DIR) { Join-Path $env:CARGO_TARGET_DIR "android-tools" } else { Join-Path $cacheHome "togle-native-android-build/tools" }
    $program = Join-Path $cache "gradle-$version/bin/gradle$batch"
    if (Test-Path -LiteralPath $program) { return $program }
    $gradleHome = if ($env:GRADLE_USER_HOME) { $env:GRADLE_USER_HOME } else { Join-Path $HOME ".gradle" }
    $wrapperCache = Join-Path $gradleHome "wrapper/dists/gradle-$version-bin"
    if (Test-Path -LiteralPath $wrapperCache) {
        $bundled = Get-ChildItem -LiteralPath $wrapperCache -Recurse -File -Filter "gradle$batch" |
            Select-Object -First 1
        if ($bundled) { return $bundled.FullName }
    }
    [IO.Directory]::CreateDirectory($cache) | Out-Null
    $archive = Join-Path $cache "gradle-$version-bin.zip"
    $expected = "2ab2958f2a1e51120c326cad6f385153bb11ee93b3c216c5fccebfdfbb7ec6cb"
    if (!(Test-Path -LiteralPath $archive) -or (Get-FileHash -Algorithm SHA256 -LiteralPath $archive).Hash -ine $expected) {
        Invoke-WebRequest -UseBasicParsing -Uri "https://services.gradle.org/distributions/gradle-$version-bin.zip" -OutFile $archive
    }
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath $archive).Hash -ine $expected) {
        throw "The Gradle distribution checksum did not match"
    }
    Expand-Archive -LiteralPath $archive -DestinationPath $cache -Force
    if (!$windowsHost) { Invoke-TogleBuildTool chmod @("+x", $program) }
    return $program
}

$native = Split-Path -Parent $PSScriptRoot
if ($releaseBuild) {
    if ($PSBoundParameters.ContainsKey("DevSigningTarget")) { throw "Use -DevSigningTarget only for Dev builds." }
    if ($Workspace -or $Fixture) { throw "Release builds already include the workspace. Omit -Workspace and -Fixture." }
    $versionPattern = if ($releaseChannel -eq "beta") { '^[0-9]+\.[0-9]+\.[0-9]+-beta\.[0-9]+$' } else { '^[0-9]+\.[0-9]+\.[0-9]+$' }
    if ($VersionName -cnotmatch $versionPattern -or !$PSBoundParameters.ContainsKey("PreviousVersionCode") -or
        $PreviousVersionCode -lt 0 -or $VersionCode -le $PreviousVersionCode -or $VersionCode -gt 2100000000) {
        throw "Supply a channel version name and a version code strictly above the last published code (maximum 2100000000)."
    }
    if (!$PSBoundParameters.ContainsKey("Abi")) { $Abi = "arm64-v8a" }
    $releaseKey = $env:TOGLE_NATIVE_ANDROID_RELEASE_KEYSTORE
    $releaseAlias = $env:TOGLE_NATIVE_ANDROID_RELEASE_KEY_ALIAS
    if (!$releaseKey -or !(Test-Path -LiteralPath $releaseKey -PathType Leaf) -or !$releaseAlias -or
        !$env:TOGLE_NATIVE_ANDROID_RELEASE_STORE_PASSWORD -or !$env:TOGLE_NATIVE_ANDROID_RELEASE_KEY_PASSWORD) {
        throw "Set TOGLE_NATIVE_ANDROID_RELEASE_KEYSTORE, TOGLE_NATIVE_ANDROID_RELEASE_KEY_ALIAS and the release store and key password environment variables."
    }
    $releaseKey = (Resolve-Path -LiteralPath $releaseKey).Path
    $releaseServices = Get-TogleAndroidReleaseServices $releaseChannel
} elseif ($PSBoundParameters.ContainsKey("VersionName") -or $PSBoundParameters.ContainsKey("VersionCode") -or
    $PSBoundParameters.ContainsKey("PreviousVersionCode")) {
    throw "Version settings are available for Beta and production release builds."
}
if ($Fixture) { $Workspace = $true }
if ($Workspace) {
    . (Join-Path $native "dev-services.ps1")
    Set-TogleNativeDevServices
}
$linkers = Join-Path $Ndk "toolchains/llvm/prebuilt/$ndkHost/bin"
$env:ANDROID_HOME = (Resolve-Path -LiteralPath $Sdk).Path
$env:ANDROID_NDK_HOME = (Resolve-Path -LiteralPath $Ndk).Path
$env:JAVA_HOME = (Resolve-Path -LiteralPath $Jdk).Path
$tools = Join-Path $env:ANDROID_HOME "build-tools/36.0.0"
$ghosttyLibrary = (Resolve-Path -LiteralPath $Ghostty).Path
$readElf = Join-Path $linkers "llvm-readelf$exe"
Assert-TogleAndroidLibrary $readElf $ghosttyLibrary $Abi -Require16KiB:$releaseBuild
$targetDir = if ($env:CARGO_TARGET_DIR) {
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($env:CARGO_TARGET_DIR)
} else {
    Join-Path $cacheHome $(if ($releaseBuild) { "togle-native-android-release-build" } else { "togle-native-android-build" })
}
$variant = if ($releaseBuild) { "release-$releaseChannel/$VersionCode" } elseif ($Fixture) { "workspace-fixture" } elseif ($Workspace) { "workspace" } else { "replay" }
$output = Join-Path $targetDir "android-$variant/$Abi"
$libraries = Join-Path $output "lib/$Abi"
[IO.Directory]::CreateDirectory($libraries) | Out-Null

if ($Abi -eq "x86_64") {
    $target = "x86_64-linux-android"
    $env:CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER = Join-Path $linkers "x86_64-linux-android28-clang$cmd"
    $env:CC_x86_64_linux_android = $env:CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER
    $env:CXX_x86_64_linux_android = Join-Path $linkers "x86_64-linux-android28-clang++$cmd"
    $env:AR_x86_64_linux_android = Join-Path $linkers "llvm-ar$exe"
} else {
    $target = "aarch64-linux-android"
    $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = Join-Path $linkers "aarch64-linux-android28-clang$cmd"
    $env:CC_aarch64_linux_android = $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER
    $env:CXX_aarch64_linux_android = Join-Path $linkers "aarch64-linux-android28-clang++$cmd"
    $env:AR_aarch64_linux_android = Join-Path $linkers "llvm-ar$exe"
}

$cargo = (Get-Command "cargo$exe" -ErrorAction SilentlyContinue).Source
if (!$cargo) {
    $cargo = Join-Path $HOME ".cargo/bin/cargo$exe"
    if (!(Test-Path -LiteralPath $cargo -PathType Leaf)) { throw "Install Rust with rustup to build Native Dev." }
}
$nativeConfig = @{ TOGLE_NATIVE_ANDROID_RELEASE_CHANNEL = $releaseChannel }
if ($releaseBuild) { $nativeConfig += $releaseServices }
$savedConfig = @{}
Push-Location -LiteralPath $native
try {
    $cargoArgs = @("build", "--locked", "--release", "-p", "togle-native-android-replay",
        "--target", $target, "--target-dir", $targetDir)
    if ($Workspace -or $releaseBuild) { $cargoArgs += @("--features", "workspace-client") }
    if ($releaseBuild) {
        $cargoArgs[0] = "rustc"
        $cargoArgs += @("--lib", "--", "-C", "link-arg=-Wl,-z,max-page-size=16384", "-C", "link-arg=-Wl,-z,common-page-size=16384")
    }
    foreach ($name in $nativeConfig.Keys) {
        $savedConfig[$name] = [Environment]::GetEnvironmentVariable($name)
        [Environment]::SetEnvironmentVariable($name, $nativeConfig[$name], "Process")
    }
    Invoke-TogleBuildTool $cargo $cargoArgs
} finally {
    foreach ($name in $savedConfig.Keys) {
        [Environment]::SetEnvironmentVariable($name, $savedConfig[$name], "Process")
    }
    Pop-Location
}

$nativeLibrary = Join-Path $targetDir "$target/release/libtogle_native_android_replay.so"
Assert-TogleAndroidLibrary $readElf $nativeLibrary $Abi -Require16KiB:$releaseBuild
Copy-Item -LiteralPath $nativeLibrary -Destination $libraries -Force
Copy-Item -LiteralPath $ghosttyLibrary -Destination (Join-Path $libraries "libghostty-vt.so") -Force

$aligned = Join-Path $output "aligned.apk"
$apk = Join-Path $output $(if ($Fixture) { "Togle-Native-Dev-Fixture.apk" } elseif ($Workspace) { "Togle-Native-Dev.apk" } else { "Togle-Native-Dev-Replay.apk" })
$manifest = Join-Path $PSScriptRoot "AndroidManifest.xml"
$application = "app.togle.native.dev.replay"
if ($Workspace -or $releaseBuild) {
    $application = if ($Fixture) { "app.togle.native.dev.fixture" } else { "app.togle.native.dev" }
    $workspaceManifest = Join-Path $output "AndroidManifest.xml"
    $xml = New-Object System.Xml.XmlDocument
    $xml.Load($manifest)
    $androidNs = "http://schemas.android.com/apk/res/android"
    $app = $xml.DocumentElement.SelectSingleNode("application")
    foreach ($permission in @("INTERNET", "ACCESS_NETWORK_STATE", "CAMERA")) {
        $element = $xml.CreateElement("uses-permission")
        [void]$element.SetAttribute("name", $androidNs, "android.permission.$permission")
        [void]$xml.DocumentElement.InsertBefore($element, $app)
    }
    foreach ($feature in @("camera", "camera.autofocus", "camera.any")) {
        $element = $xml.CreateElement("uses-feature")
        [void]$element.SetAttribute("name", $androidNs, "android.hardware.$feature")
        [void]$element.SetAttribute("required", $androidNs, "false")
        [void]$xml.DocumentElement.InsertBefore($element, $app)
    }
    $scanner = $xml.CreateElement("activity")
    [void]$scanner.SetAttribute("name", $androidNs, "app.togle.devhost.PairingScannerActivity")
    [void]$scanner.SetAttribute("exported", $androidNs, "false")
    [void]$scanner.SetAttribute("screenOrientation", $androidNs, "portrait")
    [void]$app.AppendChild($scanner)
    if ($releaseBuild) {
        $application = if ($releaseChannel -eq "beta") { "app.togle.mobile" } else { "app.togle.mobile.production" }
        $appLabel = if ($releaseChannel -eq "beta") { "Togle Beta" } else { "Togle" }
        $xml.DocumentElement.SelectSingleNode("application").GetAttributeNode("label", "http://schemas.android.com/apk/res/android").Value = $appLabel
    }
    $xml.Save($workspaceManifest)
    $manifest = $workspaceManifest
}
$gradleProgram = if ($Gradle) { (Resolve-Path -LiteralPath $Gradle).Path } else { Get-TogleGradle }
$gradleOutput = Join-Path $output "gradle"
$gradleArgs = @(
    "--project-dir", (Join-Path $PSScriptRoot "android"),
    "--project-cache-dir", (Join-Path $output "gradle-cache"),
    "--console=plain", "--no-problems-report", "-PtogleBuildDir=$gradleOutput", "-PtogleManifest=$manifest",
    "-PtogleApplicationId=$application", "-PtogleLibraries=$(Split-Path -Parent $libraries)")
if ($releaseBuild) {
    $gradleArgs += @("-PtogleVersionCode=$VersionCode", "-PtogleVersionName=$VersionName")
    $bundle = $releaseChannel -eq "production"
    $extension = if ($bundle) { "aab" } else { "apk" }
    $artifact = Join-Path $output "Togle-Native-$VersionName-$Abi.$extension"
    $signed = Join-Path $output (".signed-" + [guid]::NewGuid().ToString("N") + ".$extension")
    try {
        if ($bundle) {
            Invoke-TogleBuildTool $gradleProgram ($gradleArgs + "bundleRelease")
            $unsigned = Join-Path $gradleOutput "outputs/bundle/release/togle-native-dev-release.aab"
            $jarSigner = Join-Path $env:JAVA_HOME "bin/jarsigner$exe"
            Invoke-TogleBuildTool $jarSigner @("-keystore", $releaseKey,
                "-storepass:env", $signingPasswordNames[0], "-keypass:env", $signingPasswordNames[1],
                "-signedjar", $signed, $unsigned, $releaseAlias) -UseReleasePasswords
            Invoke-TogleBuildTool $jarSigner @("-verify", "-strict", "-keystore", $releaseKey,
                "-storepass:env", $signingPasswordNames[0], $signed, $releaseAlias) -UseReleasePasswords
        } else {
            Invoke-TogleBuildTool $gradleProgram ($gradleArgs + "assembleRelease")
            $unsigned = Join-Path $gradleOutput "outputs/apk/release/togle-native-dev-release-unsigned.apk"
            Invoke-TogleBuildTool (Join-Path $tools "zipalign$exe") @("-f", "-P", "16", "4", $unsigned, $aligned)
            Invoke-TogleBuildTool (Join-Path $tools "apksigner$batch") @("sign", "--ks", $releaseKey, "--ks-key-alias", $releaseAlias,
                "--ks-pass", "env:$($signingPasswordNames[0])", "--key-pass", "env:$($signingPasswordNames[1])",
                "--v4-signing-enabled", "false", "--out", $signed, $aligned) -UseReleasePasswords
            Invoke-TogleBuildTool (Join-Path $tools "apksigner$batch") @("verify", $signed)
            Invoke-TogleBuildTool (Join-Path $tools "zipalign$exe") @("-c", "-P", "16", "4", $signed)
        }
        Move-Item -LiteralPath $signed -Destination $artifact -Force
    } finally {
        if (Test-Path -LiteralPath $signed) { Remove-Item -LiteralPath $signed }
    }
    Write-Output $artifact
    return
}
$signingTarget = if ($DevSigningTarget) {
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($DevSigningTarget)
} else { $targetDir }
$key = Get-TogleAndroidDevKey $signingTarget (Join-Path $native "target")
Invoke-TogleBuildTool $gradleProgram ($gradleArgs + "assembleRelease")
$unsigned = Join-Path $gradleOutput "outputs/apk/release/togle-native-dev-release-unsigned.apk"
Invoke-TogleBuildTool (Join-Path $tools "zipalign$exe") @("-f", "4", $unsigned, $aligned)
$signed = Join-Path $output (".signed-" + [guid]::NewGuid().ToString("N") + ".apk")
try {
    Invoke-TogleBuildTool (Join-Path $tools "apksigner$batch") @(
        "sign", "--ks", $key, "--ks-key-alias", "togle-native-debug", "--ks-pass", "pass:android",
        "--v4-signing-enabled", "false", "--out", $signed, $aligned)
    Invoke-TogleBuildTool (Join-Path $tools "apksigner$batch") @("verify", $signed)
    if ([IO.File]::Exists($apk)) { [IO.File]::Replace($signed, $apk, [NullString]::Value) }
    else { [IO.File]::Move($signed, $apk) }
} finally {
    if (Test-Path -LiteralPath $signed) { Remove-Item -LiteralPath $signed }
}
Write-Output $apk
