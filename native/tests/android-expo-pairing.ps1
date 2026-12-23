param(
    [Parameter(Mandatory)] [string] $Sdk,
    [Parameter(Mandatory)] [string] $Jdk,
    [Parameter(Mandatory)] [ValidatePattern('^emulator-[0-9]+$')] [string] $Emulator,
    [Parameter(Mandatory)] [string] $Output,
    [string] $Adb = (Join-Path $Sdk 'platform-tools/adb.exe'),
    [string] $GradleCache = (Join-Path $env:USERPROFILE '.gradle/caches/modules-2/files-2.1')
)

$ErrorActionPreference = 'Stop'
$suffix = [Guid]::NewGuid().ToString('N').Substring(0, 8)
$package = "app.togle.fixture.expopairing$suffix"
$logTag = "TogleExpo$suffix"
$folder = Join-Path ([IO.Directory]::CreateDirectory($Output).FullName) "android-expo-$suffix"
$bin = Join-Path $Jdk 'bin'
$tools = Join-Path $Sdk 'build-tools/36.0.0'
$platform = Join-Path $Sdk 'platforms/android-36/android.jar'
$adb = (Resolve-Path -LiteralPath $Adb).Path
$root = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$env:JAVA_HOME = (Resolve-Path -LiteralPath $Jdk).Path
$env:Path = "$bin;$env:Path"

function Invoke-Checked([string] $Tool, [string[]] $Values) {
    & $Tool @Values
    if ($LASTEXITCODE -ne 0) { throw "$Tool exited with code $LASTEXITCODE" }
}

function Wait-ForFixture([string] $Message) {
    for ($attempt = 0; $attempt -lt 20; $attempt++) {
        $log = Invoke-Checked $adb @('-s', $Emulator, 'logcat', '-d', '-s', "${logTag}:I")
        if ($log -like "*$Message*") { return }
        if ($log -like '*Fixture failed:*') { throw ($log -join [Environment]::NewLine) }
        Start-Sleep -Seconds 1
    }
    throw "No fixture result for $package"
}

$api = Invoke-Checked $adb @('-s', $Emulator, 'shell', 'getprop', 'ro.build.version.sdk')
if ([int] $api -lt 24) { throw 'Use an Android API 24 or newer emulator for this upgrade rehearsal.' }
if ((& $adb -s $Emulator shell pm path $package) -like 'package:*') { throw 'The generated fixture ID is in use.' }

$jars = foreach ($name in 'datastore-preferences-proto', 'datastore-preferences-external-protobuf') {
    $where = Join-Path $GradleCache "androidx.datastore/$name/1.2.1"
    $jar = @(Get-ChildItem -LiteralPath $where -Recurse -File -Filter "$name-1.2.1.jar")
    if ($jar.Count -ne 1) { throw "Expected the Expo-pinned AndroidX $name jar in the Gradle cache." }
    $jar[0].FullName
}

$classes = [IO.Directory]::CreateDirectory((Join-Path $folder 'classes')).FullName
$assets = [IO.Directory]::CreateDirectory((Join-Path $folder 'assets')).FullName
$reader = Join-Path $root 'native/android-replay/android/src/betaMigration/java/app/togle/devhost/ExpoPairing.java'
Copy-Item -LiteralPath (Join-Path $root 'native/reach/tests/legacy-phone-fixture.json') -Destination (Join-Path $assets 'pairing.json')
$source = Join-Path $PSScriptRoot 'android-expo-pairing/PairingFixture.java'
$classpath = (@($platform) + $jars) -join ';'
Invoke-Checked "$bin/javac.exe" @('-source', '8', '-target', '8', '-cp', $classpath, '-d', $classes, $source, $reader)
Invoke-Checked "$bin/jar.exe" @('cf', (Join-Path $folder 'fixture.jar'), '-C', $classes, '.')
Invoke-Checked "$tools/d8.bat" (@('--lib', $platform, '--min-api', '24', '--output', $folder, (Join-Path $folder 'fixture.jar')) + $jars)

$password = 'togle-fixture-only'
$installed = $false
Push-Location -LiteralPath $folder
try {
    Invoke-Checked "$bin/keytool.exe" @('-genkeypair', '-keystore', 'fixture.p12', '-storepass', $password,
        '-keypass', $password, '-alias', 'fixture', '-dname', 'CN=Togle Expo Pairing Fixture', '-keyalg', 'RSA',
        '-keysize', '2048', '-validity', '1')
    foreach ($version in 1, 2) {
        $manifest = @"
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="$package" android:versionCode="$version">
  <uses-sdk android:minSdkVersion="24" android:targetSdkVersion="28"/>
  <application android:label="Togle Expo pairing fixture">
    <activity android:name="app.togle.devhost.PairingFixture" android:exported="true"/>
  </application>
</manifest>
"@
        [IO.File]::WriteAllText((Join-Path $folder 'AndroidManifest.xml'), $manifest)
        Invoke-Checked "$tools/aapt.exe" @('package', '-f', '-M', 'AndroidManifest.xml', '-I', $platform,
            '-A', $assets, '-F', "unsigned-$version.apk")
        Invoke-Checked "$tools/aapt.exe" @('add', "unsigned-$version.apk", 'classes.dex')
        Invoke-Checked "$tools/zipalign.exe" @('-f', '4', "unsigned-$version.apk", "aligned-$version.apk")
        Invoke-Checked "$tools/apksigner.bat" @('sign', '--ks', 'fixture.p12', '--ks-pass', "pass:$password",
            '--out', "fixture-$version.apk", "aligned-$version.apk")
    }
    Invoke-Checked $adb @('-s', $Emulator, 'install', (Join-Path $folder 'fixture-1.apk'))
    $installed = $true
    $activity = "$package/app.togle.devhost.PairingFixture"
    Invoke-Checked $adb @('-s', $Emulator, 'shell', 'am', 'start', '-n', $activity, '--ez', 'write', 'true')
    Wait-ForFixture 'Expo-format DataStore written'
    Invoke-Checked $adb @('-s', $Emulator, 'install', '-r', (Join-Path $folder 'fixture-2.apk'))
    Invoke-Checked $adb @('-s', $Emulator, 'shell', 'am', 'start', '-n', $activity)
    Wait-ForFixture 'Signed replacement reopened the original KeyStore pairing and preserved ciphertext'
    Write-Output 'The signed Android upgrade preserved and reopened the synthetic Expo pairing.'
} finally {
    if ($installed) { & $adb -s $Emulator uninstall $package | Out-Null }
    $key = Join-Path $folder 'fixture.p12'
    if (Test-Path -LiteralPath $key) { Remove-Item -LiteralPath $key -Force }
    Pop-Location
}
