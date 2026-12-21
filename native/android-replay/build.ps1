param(
    [Parameter(Mandatory)] [string] $Sdk,
    [Parameter(Mandatory)] [string] $Ndk,
    [Parameter(Mandatory)] [string] $Jdk,
    [Parameter(Mandatory)] [string] $Ghostty,
    [ValidateSet("x86_64", "arm64-v8a")] [string] $Abi = "x86_64",
    [string] $Gradle,
    [switch] $Workspace,
    [switch] $Fixture
)

$ErrorActionPreference = "Stop"

function Invoke-TogleBuildTool {
    param([string] $Program, [string[]] $Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "$Program exited with code $LASTEXITCODE"
    }
}

function Get-TogleGradle {
    $version = "9.4.1"
    $cache = Join-Path $env:LOCALAPPDATA "togle-native-android-build/tools"
    $program = Join-Path $cache "gradle-$version/bin/gradle.bat"
    if (Test-Path -LiteralPath $program) { return $program }
    $wrapperCache = Join-Path $env:USERPROFILE ".gradle/wrapper/dists/gradle-$version-bin"
    if (Test-Path -LiteralPath $wrapperCache) {
        $bundled = Get-ChildItem -LiteralPath $wrapperCache -Recurse -Filter gradle.bat |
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
    return $program
}

$native = Split-Path -Parent $PSScriptRoot
if ($Fixture) { $Workspace = $true }
if ($Workspace) {
    . (Join-Path $native "dev-services.ps1")
    Set-TogleNativeDevServices
}
$linkers = Join-Path $Ndk "toolchains/llvm/prebuilt/windows-x86_64/bin"
$env:ANDROID_HOME = (Resolve-Path -LiteralPath $Sdk).Path
$env:ANDROID_NDK_HOME = (Resolve-Path -LiteralPath $Ndk).Path
$env:JAVA_HOME = (Resolve-Path -LiteralPath $Jdk).Path
$tools = Join-Path $env:ANDROID_HOME "build-tools/36.0.0"
$ghosttyLibrary = (Resolve-Path -LiteralPath $Ghostty).Path
$targetDir = if ($env:CARGO_TARGET_DIR) {
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($env:CARGO_TARGET_DIR)
} else {
    Join-Path $env:LOCALAPPDATA "togle-native-android-build"
}
$variant = if ($Fixture) { "workspace-fixture" } elseif ($Workspace) { "workspace" } else { "replay" }
$output = Join-Path $targetDir "android-$variant/$Abi"
$libraries = Join-Path $output "lib/$Abi"
[IO.Directory]::CreateDirectory($libraries) | Out-Null

if ($Abi -eq "x86_64") {
    $target = "x86_64-linux-android"
    $env:CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER = Join-Path $linkers "x86_64-linux-android28-clang.cmd"
    $env:CC_x86_64_linux_android = $env:CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER
    $env:CXX_x86_64_linux_android = Join-Path $linkers "x86_64-linux-android28-clang++.cmd"
    $env:AR_x86_64_linux_android = Join-Path $linkers "llvm-ar.exe"
} else {
    $target = "aarch64-linux-android"
    $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = Join-Path $linkers "aarch64-linux-android28-clang.cmd"
    $env:CC_aarch64_linux_android = $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER
    $env:CXX_aarch64_linux_android = Join-Path $linkers "aarch64-linux-android28-clang++.cmd"
    $env:AR_aarch64_linux_android = Join-Path $linkers "llvm-ar.exe"
}

Push-Location -LiteralPath $native
try {
    $cargoArgs = @("build", "--locked", "--release", "-p", "togle-native-android-replay",
        "--target", $target, "--target-dir", $targetDir)
    if ($Workspace) { $cargoArgs += @("--features", "workspace-client") }
    Invoke-TogleBuildTool cargo.exe $cargoArgs
} finally {
    Pop-Location
}

Copy-Item -LiteralPath (Join-Path $targetDir "$target/release/libtogle_native_android_replay.so") -Destination $libraries -Force
Copy-Item -LiteralPath $ghosttyLibrary -Destination (Join-Path $libraries "libghostty-vt.so") -Force

$aligned = Join-Path $output "aligned.apk"
$apk = Join-Path $output $(if ($Fixture) { "Togle-Native-Dev-Fixture.apk" } elseif ($Workspace) { "Togle-Native-Dev.apk" } else { "Togle-Native-Dev-Replay.apk" })
$manifest = Join-Path $PSScriptRoot "AndroidManifest.xml"
$application = "app.togle.native.dev.replay"
if ($Workspace) {
    $application = if ($Fixture) { "app.togle.native.dev.fixture" } else { "app.togle.native.dev" }
    $workspaceManifest = Join-Path $output "AndroidManifest.xml"
    $xml = New-Object System.Xml.XmlDocument
    $xml.Load($manifest)
    foreach ($permission in @("android.permission.INTERNET", "android.permission.RECORD_AUDIO")) {
        $element = $xml.CreateElement("uses-permission")
        $name = $xml.CreateAttribute("android", "name", "http://schemas.android.com/apk/res/android")
        $name.Value = $permission
        [void]$element.Attributes.Append($name)
        [void]$xml.DocumentElement.InsertBefore($element, $xml.DocumentElement.SelectSingleNode("application"))
    }
    $xml.Save($workspaceManifest)
    $manifest = $workspaceManifest
}
$key = Join-Path $targetDir "android-replay/debug.keystore"
if (!(Test-Path -LiteralPath $key)) {
    [IO.Directory]::CreateDirectory((Split-Path -Parent $key)) | Out-Null
    $legacyKey = Join-Path $native "target/android-replay/debug.keystore"
    if (Test-Path -LiteralPath $legacyKey) {
        Copy-Item -LiteralPath $legacyKey -Destination $key
    }
}
if (!(Test-Path -LiteralPath $key)) {
    Invoke-TogleBuildTool (Join-Path $env:JAVA_HOME "bin/keytool.exe") @(
        "-genkeypair", "-keystore", $key, "-storepass", "android", "-keypass", "android",
        "-alias", "togle-native-debug", "-keyalg", "RSA", "-keysize", "2048", "-validity", "3650",
        "-dname", "CN=Togle Native Dev")
}
$gradleProgram = if ($Gradle) { (Resolve-Path -LiteralPath $Gradle).Path } else { Get-TogleGradle }
$gradleOutput = Join-Path $output "gradle"
Invoke-TogleBuildTool $gradleProgram @(
    "--project-dir", (Join-Path $PSScriptRoot "android"),
    "--project-cache-dir", (Join-Path $output "gradle-cache"),
    "--console=plain", "--no-problems-report", "-PtogleBuildDir=$gradleOutput", "-PtogleManifest=$manifest",
    "-PtogleApplicationId=$application", "-PtogleLibraries=$(Split-Path -Parent $libraries)",
    "assembleRelease")
$unsigned = Join-Path $gradleOutput "outputs/apk/release/togle-native-dev-release-unsigned.apk"
Invoke-TogleBuildTool (Join-Path $tools "zipalign.exe") @("-f", "4", $unsigned, $aligned)
Invoke-TogleBuildTool (Join-Path $tools "apksigner.bat") @(
    "sign", "--ks", $key, "--ks-key-alias", "togle-native-debug", "--ks-pass", "pass:android", "--out", $apk, $aligned)
Invoke-TogleBuildTool (Join-Path $tools "apksigner.bat") @("verify", $apk)
Write-Output $apk
