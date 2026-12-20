param(
    [Parameter(Mandatory)] [string] $Sdk,
    [Parameter(Mandatory)] [string] $Ndk,
    [Parameter(Mandatory)] [string] $Jdk,
    [Parameter(Mandatory)] [string] $Ghostty,
    [ValidateSet("x86_64", "arm64-v8a")] [string] $Abi = "x86_64",
    [switch] $Workspace
)

$ErrorActionPreference = "Stop"

function Invoke-TogleBuildTool {
    param([string] $Program, [string[]] $Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "$Program exited with code $LASTEXITCODE"
    }
}

$native = Split-Path -Parent $PSScriptRoot
if ($Workspace) {
    . (Join-Path $native "dev-services.ps1")
    Set-TogleNativeDevServices
}
$linkers = Join-Path $Ndk "toolchains/llvm/prebuilt/windows-x86_64/bin"
$env:ANDROID_HOME = (Resolve-Path -LiteralPath $Sdk).Path
$env:ANDROID_NDK_HOME = (Resolve-Path -LiteralPath $Ndk).Path
$env:JAVA_HOME = (Resolve-Path -LiteralPath $Jdk).Path
$tools = Join-Path $env:ANDROID_HOME "build-tools/36.0.0"
$platform = Join-Path $env:ANDROID_HOME "platforms/android-35/android.jar"
$ghosttyLibrary = (Resolve-Path -LiteralPath $Ghostty).Path
$targetDir = if ($env:CARGO_TARGET_DIR) {
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($env:CARGO_TARGET_DIR)
} else {
    Join-Path $env:LOCALAPPDATA "togle-native-android-build"
}
$variant = if ($Workspace) { "workspace" } else { "replay" }
$output = Join-Path $targetDir "android-$variant/$Abi"
$libraries = Join-Path $output "lib/$Abi"
[IO.Directory]::CreateDirectory($libraries) | Out-Null

if ($Abi -eq "x86_64") {
    $target = "x86_64-linux-android"
    $env:CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER = Join-Path $linkers "x86_64-linux-android28-clang.cmd"
    $env:CC_x86_64_linux_android = $env:CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER
    $env:AR_x86_64_linux_android = Join-Path $linkers "llvm-ar.exe"
} else {
    $target = "aarch64-linux-android"
    $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = Join-Path $linkers "aarch64-linux-android28-clang.cmd"
    $env:CC_aarch64_linux_android = $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER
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

$unsigned = Join-Path $output "unsigned.apk"
$aligned = Join-Path $output "aligned.apk"
$apk = Join-Path $output $(if ($Workspace) { "Togle-Native-Dev.apk" } else { "Togle-Native-Dev-Replay.apk" })
$manifest = Join-Path $PSScriptRoot "AndroidManifest.xml"
if ($Workspace) {
    $workspaceManifest = Join-Path $output "AndroidManifest.xml"
    $xml = New-Object System.Xml.XmlDocument
    $xml.Load($manifest)
    $xml.DocumentElement.SetAttribute("package", "app.togle.native.dev")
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
Invoke-TogleBuildTool (Join-Path $tools "aapt2.exe") @(
    "link", "-I", $platform, "--manifest", $manifest, "-o", $unsigned)
Invoke-TogleBuildTool (Join-Path $env:JAVA_HOME "bin/jar.exe") @("uf", $unsigned, "-C", $output, "lib")
Invoke-TogleBuildTool (Join-Path $tools "zipalign.exe") @("-f", "4", $unsigned, $aligned)
Invoke-TogleBuildTool (Join-Path $tools "apksigner.bat") @(
    "sign", "--ks", $key, "--ks-key-alias", "togle-native-debug", "--ks-pass", "pass:android", "--out", $apk, $aligned)
Invoke-TogleBuildTool (Join-Path $tools "apksigner.bat") @("verify", $apk)
Write-Output $apk
