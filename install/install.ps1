# Installs Togle Native Preview for the person who runs it, with no administrator rights. The package comes from a
# GitHub release and is checked against Togle's release key before anything in it runs. Every update is checked with
# the same key.
# scripts/release-key.mjs native-windows-installer writes the key, the release and the updater into this script and
# saves it as install-native-windows.ps1.
& {
  $ErrorActionPreference = 'Stop'
  $ProgressPreference = 'SilentlyContinue'
  $Modulus = '__TOGLE_RELEASE_MODULUS__'
  $Exponent = '__TOGLE_RELEASE_EXPONENT__'
  $ChannelUrl = 'https://api.github.com/repos/togle-app/togle/releases/__TOGLE_RELEASE_TARGET__'
  $ProductName = 'Togle Native Preview'
  $Stable = $ChannelUrl.EndsWith('/releases/latest')
  $Releases = if ($env:TOGLE_INSTALL_RELEASES) { $env:TOGLE_INSTALL_RELEASES } else { $ChannelUrl }
  $NoStable = 'No stable Windows release of Togle is available yet.'
  $Headers = @{ 'User-Agent' = 'togle-install' }

  if ($Modulus.StartsWith('__')) { throw 'This install script has no release key written in. Get it from a published Togle release.' }
  [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

  # RSA-3072, SHA-256, PKCS #1 v1.5: the signature release-key.mjs makes.
  function Test-Signature([byte[]]$Data, [byte[]]$Signature) {
    $parameters = New-Object System.Security.Cryptography.RSAParameters
    $parameters.Modulus = [Convert]::FromBase64String($Modulus)
    $parameters.Exponent = [Convert]::FromBase64String($Exponent)
    $rsa = New-Object System.Security.Cryptography.RSACng
    try {
      $rsa.ImportParameters($parameters)
      return $rsa.VerifyData($Data, $Signature, [System.Security.Cryptography.HashAlgorithmName]::SHA256, [System.Security.Cryptography.RSASignaturePadding]::Pkcs1)
    } finally { $rsa.Dispose() }
  }

  function Install-NativeDesktop([string] $Folder, [string] $Tag, [string] $Bundle, [string] $Manifest, [string] $Signature) {
    $bootstrap = Join-Path $Folder 'bootstrap'
    $worker = Join-Path $bootstrap 'update-windows.ps1'
    $pin = Join-Path $bootstrap 'release-key.pub'
    $encoding = [Text.UTF8Encoding]::new($true)
    $source = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('__TOGLE_RELEASE_WINDOWS_WORKER__'))
    $install = Join-Path $env:LOCALAPPDATA 'togle-native-preview'
    $workspace = Join-Path $install 'workspace'
    $endpoint = 'togle-native-preview-' + [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    $originalData = $env:TOGLE_NATIVE_DEV_DATA
    try {
      foreach ($directory in @($install, $workspace)) {
        if (Test-Path -LiteralPath $directory) {
          $item = Get-Item -LiteralPath $directory -Force
          if (!$item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Choose regular folders for the Native Preview installation and workspace.'
          }
        }
      }
      [IO.Directory]::CreateDirectory($bootstrap) | Out-Null
      [IO.File]::WriteAllText($worker, $source, $encoding)
      [IO.File]::WriteAllText($pin, '__TOGLE_RELEASE_WINDOWS_PUBLIC_KEY__')
      . $worker
      $env:TOGLE_NATIVE_DEV_DATA = $workspace
      $record = Join-Path $env:LOCALAPPDATA ('togle-native-build/hosts/' + (Get-TogleNativeEndpointKey $endpoint) + '/revision.json')
      $status = Set-TogleNativeHost -SignedBundle $Bundle -ReleaseTag $Tag -Manifest $Manifest -Signature $Signature `
        -Endpoint $endpoint -Bootstrap:(![IO.File]::Exists($record)) -PassThru

      $open = @'
$ErrorActionPreference = 'Stop'
$endpoint = 'togle-native-preview-' + [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$originalData = $env:TOGLE_NATIVE_DEV_DATA
try {
    $env:TOGLE_NATIVE_DEV_DATA = Join-Path $PSScriptRoot 'workspace'
    Start-TogleNativeDesktop -Endpoint $endpoint -CheckWorkspace:$CheckWorkspace -PassThru:$CheckWorkspace
} finally {
    [Environment]::SetEnvironmentVariable('TOGLE_NATIVE_DEV_DATA', $originalData, 'Process')
}
'@
      $startScript = @('param([switch] $CheckWorkspace)', $source, $open) -join [Environment]::NewLine
      $startCommand = '@"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "%~dp0start-native-desktop.ps1"'
      [IO.Directory]::CreateDirectory($install) | Out-Null
      foreach ($file in @(
        @{ name = 'start-native-desktop.ps1'; text = $startScript; encoding = $encoding },
        @{ name = 'Open Togle Native Preview.cmd'; text = $startCommand; encoding = [Text.Encoding]::ASCII }
      )) {
        $destination = Join-Path $install $file.name
        $staged = Join-Path $install ([IO.Path]::GetRandomFileName())
        try {
          [IO.File]::WriteAllText($staged, $file.text + [Environment]::NewLine, $file.encoding)
          if ([IO.File]::Exists($destination)) {
            [IO.File]::Replace($staged, $destination, [NullString]::Value)
          } else {
            [IO.File]::Move($staged, $destination)
          }
        } finally { [IO.File]::Delete($staged) }
      }
      if ($status.Pending) { Write-Host 'The update is staged. Run the installer again once the preview workspace is idle.' }
      Write-Host "Open Togle Native Preview with `"$(Join-Path $install 'Open Togle Native Preview.cmd')`"."
    } finally {
      [Environment]::SetEnvironmentVariable('TOGLE_NATIVE_DEV_DATA', $originalData, 'Process')
      foreach ($path in @($worker, $pin)) {
        if ([IO.File]::Exists($path)) { [IO.File]::Delete($path) }
      }
      if ([IO.Directory]::Exists($bootstrap)) { [IO.Directory]::Delete($bootstrap) }
    }
  }

  # A fresh curl invocation resumes the bytes already written after a broken connection.
  function Save-ReleaseAsset($Asset, [string]$Destination, [switch]$Resume, [long]$expected = $Asset.size) {
    $curl = Join-Path ([Environment]::SystemDirectory) 'curl.exe'
    for ($attempt = 1; $attempt -le 4; $attempt++) {
      try {
        if ([IO.File]::Exists($curl)) {
          $range = @()
          if ($Resume -and [IO.File]::Exists($Destination)) { $range = @('--continue-at', '-') }
          & $curl -q --fail --location --silent --connect-timeout 20 --speed-limit 1 --speed-time 90 --user-agent togle-install @range --output $Destination -- $Asset.browser_download_url
          $code = $LASTEXITCODE
          if ($code -ne 0) {
            # A server can decline a range. Request the whole file on the next attempt.
            if ($range.Count -and $code -in 22, 33, 36) { [IO.File]::Delete($Destination) }
            throw "curl exited with code $code."
          }
        } else {
          Invoke-WebRequest -Uri $Asset.browser_download_url -OutFile $Destination -Headers $Headers -UseBasicParsing
        }
        $length = (Get-Item -LiteralPath $Destination).Length
        if ($length -eq 0 -or ($expected -gt 0 -and $length -ne $expected)) {
          if ($expected -gt 0 -and $length -gt $expected) { [IO.File]::Delete($Destination) }
          throw "Received $length bytes. Expected $expected."
        }
        return
      } catch {
        if ($attempt -eq 4) { throw "Could not download $($Asset.name) after four attempts. $($_.Exception.Message)" }
        Write-Host "Retrying the download of $($Asset.name)..."
        Start-Sleep -Seconds $attempt
      }
    }
  }

  for ($attempt = 1; $attempt -le 3; $attempt++) {
    try { $release = Invoke-RestMethod -Uri $Releases -Headers $Headers; break }
    catch {
      if ($_.Exception.Response.StatusCode -eq 404) {
        if ($Stable) { throw $NoStable }
        throw
      }
      if ($attempt -eq 3) { throw }
      Start-Sleep -Seconds $attempt
    }
  }
  if ($release.draft) { throw 'This release is a draft.' }
  $tag = [string]$release.tag_name
  if ($Stable -and ($release.prerelease -or $tag -cmatch '-beta\.')) { throw $NoStable }
  if ($tag -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+(?:-beta\.[0-9]+)?$') { throw 'Could not read the Togle release version.' }
  if (-not $Stable) {
    $pinned = [Uri]::UnescapeDataString(($ChannelUrl -split '/')[-1])
    if ($tag -cne $pinned) { throw "Expected Togle $pinned, but the release listing returned $tag." }
  }
  $version = $tag.Substring(1)
  $architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()
  if ($architecture -notin 'x64', 'arm64') { throw 'Togle Native Desktop has no build for this Windows architecture.' }
  $name = "Togle-Native-$version-windows-$architecture-desktop.zip"
  $installer = $release.assets | Where-Object { $_.name -ceq $name } | Select-Object -First 1
  if (-not $installer) { throw "Togle $tag has no Windows installer." }
  $manifest = $release.assets | Where-Object { $_.name -ceq 'togle-update.json' } | Select-Object -First 1
  $signature = $release.assets | Where-Object { $_.name -ceq 'togle-update.json.sig' } | Select-Object -First 1
  if (-not $manifest -or -not $signature) { throw "Togle $tag has no signed installer manifest." }

  $folder = Join-Path ([IO.Path]::GetTempPath()) ('togle-install-' + [Guid]::NewGuid())
  New-Item -ItemType Directory -Path $folder | Out-Null
  $file = Join-Path $folder $name
  $manifestFile = Join-Path $folder 'togle-update.json'
  $signatureFile = $manifestFile + '.sig'
  try {
    Save-ReleaseAsset $manifest $manifestFile
    Save-ReleaseAsset $signature $signatureFile
    $signed = [IO.File]::ReadAllBytes($manifestFile)
    if (-not (Test-Signature $signed ([IO.File]::ReadAllBytes($signatureFile)))) {
      throw 'The download does not match Togle''s release key, so nothing was installed.'
    }
    $details = [Text.Encoding]::UTF8.GetString($signed) | ConvertFrom-Json
    if ($details.tag -cne $tag) { throw 'The signed release version does not match the selected release.' }
    $asset = if ($details.assets) { $details.assets.PSObject.Properties[$name] }
    $entry = $asset.Value
    if ($details.schema -ne 1 -or $asset.Name -cne $name -or $entry.sha256 -cnotmatch '^[a-f0-9]{64}$' -or
        ($entry.size -isnot [int] -and $entry.size -isnot [long]) -or $entry.size -le 0) {
      throw 'The signed release details do not describe this installer.'
    }
    if ($entry.size -gt 896MB) { throw 'The signed Native Desktop bundle is too large.' }
    Write-Host "Downloading $ProductName $tag..."
    Save-ReleaseAsset $installer $file -Resume -expected $entry.size
    if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ine $entry.sha256) {
      throw 'The installer does not match the signed release.'
    }
    Write-Host 'Signature checked.'
    if ($env:TOGLE_INSTALL_DRY_RUN -eq '1') { Write-Host "Checked, not installed: $name"; return }
    Install-NativeDesktop $folder $tag $file $manifestFile $signatureFile
  } finally {
    Remove-Item -LiteralPath $file, $manifestFile, $signatureFile -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $folder -ErrorAction SilentlyContinue
  }
}
