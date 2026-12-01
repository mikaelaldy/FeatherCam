[CmdletBinding()]
param(
    [switch]$DownloadOnly,
    [switch]$Quiet,
    [ValidateLength(1, 199)]
    [string]$DeviceName
)

$ErrorActionPreference = 'Stop'

if (-not $DownloadOnly) {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = [Security.Principal.WindowsPrincipal]::new($identity)
    if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'Run PowerShell as Administrator and rerun install.ps1. Use -DownloadOnly to fetch the DLL without elevation.'
    }
    if (-not [Environment]::Is64BitProcess) {
        throw 'Open 64-bit Windows PowerShell as Administrator and rerun install.ps1.'
    }
}

$customName = $PSBoundParameters.ContainsKey('DeviceName')
if ($customName -and ([string]::IsNullOrWhiteSpace($DeviceName) -or $DeviceName -match '["\p{Cc}]|\\$|/i:UnityCaptureDevices=')) {
    throw 'DeviceName must contain visible text, avoid quotes, control characters and /i:UnityCaptureDevices=, and cannot end with a backslash.'
}

$dllName = 'UnityCaptureFilter64.dll'
$dllUrl = 'https://raw.githubusercontent.com/schellingb/UnityCapture/3ed54c325e0ad71afcf4f246c07e5e17b3d7f2d2/Install/UnityCaptureFilter64.dll'
$expectedHash = '72812F5363D8ECB45632253F8C8C888844B1B62E27616F3C8CC21064CCDE25E5'
$binDir = Join-Path $PSScriptRoot 'bin'
$dllPath = Join-Path $binDir $dllName

if (Test-Path -LiteralPath $dllPath -PathType Leaf) {
    $hash = (Get-FileHash -LiteralPath $dllPath -Algorithm SHA256).Hash
    if ($hash -ne $expectedHash) {
        throw "SHA256 mismatch for '$dllPath'. Move the file aside and rerun install.ps1 to download the pinned DLL."
    }
} else {
    New-Item -ItemType Directory -Path $binDir -Force | Out-Null
    $downloadPath = Join-Path $binDir ([guid]::NewGuid().ToString() + '.tmp')
    try {
        Invoke-WebRequest -UseBasicParsing -Uri $dllUrl -OutFile $downloadPath
        $hash = (Get-FileHash -LiteralPath $downloadPath -Algorithm SHA256).Hash
        if ($hash -ne $expectedHash) {
            throw "SHA256 mismatch for the downloaded $dllName. Expected $expectedHash, got $hash."
        }
        Move-Item -LiteralPath $downloadPath -Destination $dllPath
    } finally {
        if (Test-Path -LiteralPath $downloadPath) {
            Remove-Item -LiteralPath $downloadPath
        }
    }
}

if (-not $Quiet) {
    Write-Output "Verified $dllPath"
    Write-Output "SHA256 $hash"
}
if ($DownloadOnly) {
    return
}

$filterClsid = '{5C2CD55C-92AD-4999-8666-912BD3E70010}'
$propertiesClsid = '{5C2CD55C-92AD-4999-8666-912BD3E70011}'
$clsidRoot = 'HKLM:\SOFTWARE\Classes\CLSID'
$regsvr32 = Join-Path $env:SystemRoot 'System32\regsvr32.exe'
$arguments = '/s "{0}"' -f $dllPath
if ($customName) {
    # UnityCapture reads the /i option from the raw command line in DllRegisterServer.
    $arguments += ' "/i:UnityCaptureName={0}"' -f $DeviceName
}

$process = Start-Process -FilePath $regsvr32 -ArgumentList $arguments -WindowStyle Hidden -Wait -PassThru
if ($process.ExitCode -ne 0) {
    throw "regsvr32 failed to register '$dllPath' (exit code $($process.ExitCode))."
}

foreach ($clsid in @($filterClsid, $propertiesClsid)) {
    $serverKey = Join-Path $clsidRoot "$clsid\InprocServer32"
    if ((Test-Path -LiteralPath $serverKey) -and (Get-ItemPropertyValue -LiteralPath $serverKey -Name '(default)') -eq $dllPath) {
        continue
    }
    throw "Could not verify COM registration for $clsid at '$serverKey' with DLL '$dllPath'."
}

if (-not $Quiet) {
    Write-Output "Registered Unity Capture filter $filterClsid and property page $propertiesClsid."
    Write-Output 'Restart any open Chrome or Edge windows after the initial registration, then select the camera in your app.'
}
