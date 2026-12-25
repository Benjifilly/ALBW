# Windows x64 only. PlayerProfile explicitly embeds a game client.
[CmdletBinding(DefaultParameterSetName='Offline')]
param(
    [Parameter(Mandatory=$true)][string]$SdkZip,
    [Parameter(ParameterSetName='Online', Mandatory=$true)][switch]$Online,
    [Parameter(ParameterSetName='Pair', Mandatory=$true)][ValidateSet('Host','Join')][string]$Peer,
    [Parameter(ParameterSetName='Pair')][switch]$ForceRelay,
    [Parameter(ParameterSetName='Build', Mandatory=$true)][string]$BuildWorker,
    [Parameter(ParameterSetName='Build')][switch]$PlayerProfile
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..\target\tmp\eos'))
[void][IO.Directory]::CreateDirectory($root)
$build = Join-Path $root ([IO.Path]::GetRandomFileName())
[void][IO.Directory]::CreateDirectory($build)
try {
    $zip = [IO.Compression.ZipFile]::OpenRead((Resolve-Path -LiteralPath $SdkZip).Path)
    try {
        foreach ($entry in $zip.Entries) {
            if ($entry.FullName -cnotmatch '^SDK/(Include/([A-Za-z0-9_-]+/)*[A-Za-z0-9_.-]+\.(h|inl)|Bin/EOSSDK-Win64-Shipping\.dll|Lib/EOSSDK-Win64-Shipping\.lib)$') { continue }
            $output = Join-Path $build $entry.FullName
            [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($output))
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry,$output)
        }
    } finally { $zip.Dispose() }

    $sdk = Join-Path $build 'SDK'
    $dll = Join-Path $sdk 'Bin\EOSSDK-Win64-Shipping.dll'
    $signature = Get-AuthenticodeSignature -LiteralPath $dll
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '(^|, )O=Epic Games Inc\.,') {
        throw 'Epic Games signature verification failed'
    }
    $program = Join-Path $sdk 'Bin\albw-eos-probe.exe'
    $flags = @()
    if ($PlayerProfile) { $flags = @('-DALBW_PLAYER', '-s') }
    & gcc @flags -std=c11 -O2 -Wall -Wextra -Werror -isystem "$sdk\Include" "$PSScriptRoot\probe.c" "$sdk\Lib\EOSSDK-Win64-Shipping.lib" -lcrypt32 -lbcrypt -o $program
    if ($LASTEXITCODE) { throw 'EOS probe compilation failed' }
    if ($PlayerProfile) {
        & "$PSScriptRoot\embed-player.ps1" -Worker $program
        & $program --check-player
        if ($LASTEXITCODE) { throw 'Worker configuration check failed' }
    }
    $mode = if ($Online) { '--test' } else { '--offline' }
    Push-Location (Join-Path $sdk 'Bin')
    try {
        if ($Peer) {
            $arguments = @('--' + $Peer.ToLowerInvariant())
            if ($ForceRelay) { $arguments += '--relay' }
            & $program @arguments
        } else {
            & $program $mode
        }
        if ($LASTEXITCODE) { throw "EOS probe failed ($LASTEXITCODE)" }
    } finally { Pop-Location }
    if ($BuildWorker) {
        $dest = [IO.Path]::GetFullPath($BuildWorker)
        [void][IO.Directory]::CreateDirectory($dest)
        Copy-Item -LiteralPath $dll -Destination $dest
        Copy-Item -LiteralPath $program -Destination (Join-Path $dest 'ALBW-Online.exe')
        Write-Output 'Optional ALBW Internet worker built.'
    }
} finally {
    # This directory was created above and contains only this run's SDK and helper.
    $actual = (Resolve-Path -LiteralPath $build).Path
    if ([IO.Path]::GetDirectoryName($actual) -eq $root -and $actual -eq $build) {
        Remove-Item -LiteralPath $actual -Recurse -Force
    }
}
