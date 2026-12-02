[CmdletBinding()]
param(
    [ValidatePattern('^[0-9][0-9A-Za-z.+-]*$')]
    [string]$AppVersion,
    [switch]$InstallCompiler
)

$ErrorActionPreference = 'Stop'

$compiler = (Get-Command iscc.exe -CommandType Application -ErrorAction SilentlyContinue).Source
if (-not $compiler) {
    $compiler = Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'
}
if (-not (Test-Path -LiteralPath $compiler -PathType Leaf) -and $InstallCompiler) {
    choco install innosetup --version=6.7.1 --no-progress -y
    if ($LASTEXITCODE -ne 0) {
        throw "Chocolatey could not install Inno Setup 6 (exit code $LASTEXITCODE)."
    }
}
if (-not (Test-Path -LiteralPath $compiler -PathType Leaf)) {
    throw 'Install Inno Setup 6.3 or newer in the Inno Setup 6 series and add ISCC.exe to PATH.'
}

$driverInstaller = Join-Path $PSScriptRoot '..\driver\install.ps1'
& powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File $driverInstaller -DownloadOnly
if ($LASTEXITCODE -ne 0) {
    throw "The Unity Capture DLL could not be downloaded or verified (exit code $LASTEXITCODE)."
}

$compilerArgs = @()
if ($AppVersion) {
    $compilerArgs += "/DAppVersion=$AppVersion"
}
$compilerArgs += Join-Path $PSScriptRoot 'FeatherCam.iss'
& $compiler @compilerArgs
if ($LASTEXITCODE -ne 0) {
    throw "Inno Setup compilation failed (exit code $LASTEXITCODE)."
}
