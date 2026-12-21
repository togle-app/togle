param(
    [string] $Endpoint = ("togle-native-dev-" + [Security.Principal.WindowsIdentity]::GetCurrent().User.Value),
    [switch] $PassThru,
    [switch] $CheckWorkspace
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'dev-services.ps1')
Set-TogleNativeDevServices
. (Join-Path $PSScriptRoot 'update-windows.ps1')
Start-TogleNativeDesktop -Endpoint $Endpoint -PassThru:$PassThru -CheckWorkspace:$CheckWorkspace
