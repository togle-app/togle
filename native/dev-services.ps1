function Set-TogleNativeDevServices {
    $repository = Split-Path -Parent $PSScriptRoot
    $values = @{}
    $known = @("TOGLE_DEV_ACCOUNT_URL", "TOGLE_DEV_ACCOUNT_KEY", "TOGLE_DEV_RELAY")
    foreach ($file in @("dist-dev/services.env", ".env.dev")) {
        $path = Join-Path $repository $file
        if (!(Test-Path -LiteralPath $path)) { continue }
        foreach ($line in Get-Content -LiteralPath $path) {
            if ($line -match '^\s*([A-Z0-9_]+)\s*=\s*(.*)$' -and $Matches[1] -in $known) {
                $values[$Matches[1]] = $Matches[2].Trim().Trim('"', "'")
            }
        }
    }
    foreach ($name in $known) {
        $value = [Environment]::GetEnvironmentVariable($name)
        if ($value) { $values[$name] = $value }
    }
    if (!$env:TOGLE_NATIVE_ACCOUNT_URL) { $env:TOGLE_NATIVE_ACCOUNT_URL = $values["TOGLE_DEV_ACCOUNT_URL"] }
    if (!$env:TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY) { $env:TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY = $values["TOGLE_DEV_ACCOUNT_KEY"] }
    if (!$env:TOGLE_NATIVE_RELAY_URL) { $env:TOGLE_NATIVE_RELAY_URL = $values["TOGLE_DEV_RELAY"] }
    $public = $env:TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY
    if (!$public -or $public -match '^sb_publishable_[A-Za-z0-9_-]+$') { return }
    try {
        $parts = $public.Split('.')
        if ($parts.Length -ne 3 -or $parts[1] -notmatch '^[A-Za-z0-9_-]+$') { throw "Invalid client key" }
        $body = $parts[1].Replace('-', '+').Replace('_', '/')
        $body += '=' * ((4 - ($body.Length % 4)) % 4)
        $role = ([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($body)) | ConvertFrom-Json).role
        if ($role -eq 'anon') { return }
    } catch {
        # Use the same error for malformed and privileged credentials.
    }
    throw "Use the Dev account service's publishable or anon client key."
}
