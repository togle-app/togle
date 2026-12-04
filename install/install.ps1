# Installs Togle on Windows for the person who runs it, with no administrator rights: a release from GitHub,
# checked against Togle's release key before it runs. The key is written in when the script is published; it is the
# same key every update is checked with.
#   Stable: powershell -NoProfile -Command "iex (irm https://togle.app/stable/install.ps1 -ErrorAction Stop)"
#   Beta:   powershell -NoProfile -Command "iex (irm https://togle.app/beta/install.ps1 -ErrorAction Stop)"
& {
  $ErrorActionPreference = 'Stop'
  $ProgressPreference = 'SilentlyContinue'
  $Modulus = '__TOGLE_RELEASE_MODULUS__'
  $Exponent = '__TOGLE_RELEASE_EXPONENT__'
  $ChannelUrl = 'https://api.github.com/repos/togle-app/togle/releases/__TOGLE_RELEASE_TARGET__'
  $ProductName = if ('__TOGLE_RELEASE_INSTALL_CHANNEL__' -eq 'beta') { 'Togle Beta' } else { 'Togle' }
  $Stable = $ChannelUrl.EndsWith('/releases/latest')
  $Releases = if ($env:TOGLE_INSTALL_RELEASES) { $env:TOGLE_INSTALL_RELEASES } else { $ChannelUrl }
  $NoStable = 'No stable Windows release of Togle Free is available yet. For the Windows beta, use https://togle.app/beta/install.ps1.'
  $Headers = @{ 'User-Agent' = 'togle-install' }

  if ($Modulus.StartsWith('__')) { throw 'This install script has no release key written in. Get install.ps1 from a published Togle Free release.' }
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
  $names = @("Togle.Setup.$version.exe", "Togle Setup $version.exe")
  $installer = $release.assets | Where-Object { $_.name -cin $names } | Select-Object -First 1
  if (-not $installer) { throw "Togle $tag has no Windows installer." }
  $manifest = $release.assets | Where-Object { $_.name -ceq 'togle-update.json' } | Select-Object -First 1
  $signature = $release.assets | Where-Object { $_.name -ceq 'togle-update.json.sig' } | Select-Object -First 1
  if (-not $manifest -or -not $signature) { throw "Togle $tag has no signed installer manifest." }

  $folder = Join-Path ([IO.Path]::GetTempPath()) ('togle-install-' + [Guid]::NewGuid())
  New-Item -ItemType Directory -Path $folder | Out-Null
  $file = Join-Path $folder 'TogleSetup.exe'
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
    $asset = if ($details.assets) { $details.assets.PSObject.Properties[$installer.name] }
    $entry = $asset.Value
    if ($details.schema -ne 1 -or $asset.Name -cne $installer.name -or $entry.sha256 -cnotmatch '^[a-f0-9]{64}$' -or
        ($entry.size -isnot [int] -and $entry.size -isnot [long]) -or $entry.size -le 0) {
      throw 'The signed release details do not describe this installer.'
    }
    Write-Host "Downloading $ProductName $tag..."
    Save-ReleaseAsset $installer $file -Resume -expected $entry.size
    if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ine $entry.sha256) {
      throw 'The installer does not match the signed release.'
    }
    Write-Host 'Signature checked.'
    if ($env:TOGLE_INSTALL_DRY_RUN -eq '1') { Write-Host "Checked, not installed: $($installer.name)"; return }
    $process = Start-Process -FilePath $file -ArgumentList '/S' -WindowStyle Hidden -Wait -PassThru
    if ($process.ExitCode -ne 0) { throw "The installer stopped with code $($process.ExitCode)." }
    Write-Host "$ProductName is installed. Open it from the Start menu, then hold F9 and talk."
  } finally {
    Remove-Item -LiteralPath $file, $manifestFile, $signatureFile -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $folder -ErrorAction SilentlyContinue
  }
}
