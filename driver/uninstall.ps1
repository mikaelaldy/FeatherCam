[CmdletBinding()]
param(
    [switch]$Quiet
)

$ErrorActionPreference = 'Stop'

$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = [Security.Principal.WindowsPrincipal]::new($identity)
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run PowerShell as Administrator and rerun uninstall.ps1.'
}
if (-not [Environment]::Is64BitProcess) {
    throw 'Open 64-bit Windows PowerShell as Administrator and rerun uninstall.ps1.'
}

$dllPath = Join-Path $PSScriptRoot 'bin\UnityCaptureFilter64.dll'
$filterClsid = '{5C2CD55C-92AD-4999-8666-912BD3E70010}'
$propertiesClsid = '{5C2CD55C-92AD-4999-8666-912BD3E70011}'
$clsidRoot = 'HKLM:\SOFTWARE\Classes\CLSID'

# The CLSIDs are shared with other Unity Capture installations.
$registeredPaths = @(
    foreach ($clsid in @($filterClsid, $propertiesClsid)) {
        $serverKey = Join-Path $clsidRoot "$clsid\InprocServer32"
        if (Test-Path -LiteralPath $serverKey) {
            $registeredPath = (Get-Item -LiteralPath $serverKey).GetValue('')
            if ($registeredPath) {
                $registeredPath
            }
        }
    }
)
if ($dllPath -notin $registeredPaths) {
    if (-not $Quiet) {
        Write-Output "No Unity Capture classes are registered to '$dllPath'."
    }
    return
}
if ($registeredPaths | Where-Object { $_ -ne $dllPath }) {
    throw 'The Unity Capture classes point to different DLLs. Resolve the conflicting registration before uninstalling.'
}

$expectedHash = '72812F5363D8ECB45632253F8C8C888844B1B62E27616F3C8CC21064CCDE25E5'
if (-not (Test-Path -LiteralPath $dllPath -PathType Leaf)) {
    throw "Missing '$dllPath'. Run install.ps1 -DownloadOnly to restore the DLL, then rerun uninstall.ps1."
}
if ((Get-FileHash -LiteralPath $dllPath -Algorithm SHA256).Hash -ne $expectedHash) {
    throw "SHA256 mismatch for '$dllPath'. Move the file aside and run install.ps1 -DownloadOnly to restore the pinned DLL."
}

$regsvr32 = Join-Path $env:SystemRoot 'System32\regsvr32.exe'
$arguments = '/u /s "{0}"' -f $dllPath
$process = Start-Process -FilePath $regsvr32 -ArgumentList $arguments -WindowStyle Hidden -Wait -PassThru
if ($process.ExitCode -ne 0) {
    throw "regsvr32 failed to unregister '$dllPath' (exit code $($process.ExitCode))."
}

foreach ($clsid in @($filterClsid, $propertiesClsid)) {
    if (Test-Path -LiteralPath (Join-Path $clsidRoot $clsid)) {
        throw "COM class $clsid still exists after unregistration."
    }
}

if (-not $Quiet) {
    Write-Output "Unregistered Unity Capture filter $filterClsid and property page $propertiesClsid."
}
