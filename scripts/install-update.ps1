# Embedded in the Windows portable build. Only accepts the known distribution files.
$ErrorActionPreference = 'Stop'
$root = [IO.Path]::GetFullPath($env:ALBW_INSTALL_ROOT)
$archive = Join-Path $root '.albw-update.zip'
$exe = Join-Path $root 'ALBW.exe'
$log = Join-Path $root 'albw-update.log'
$sha = $env:ALBW_INSTALL_SHA
$zip = $null
$stream = $null
$lock = $null
$staged = @()
$installed = @()
$success = $false
try {
    if ($sha -notmatch '^[0-9a-fA-F]{64}$' -or !(Test-Path -LiteralPath (Join-Path $root 'ALBW.portable') -PathType Leaf)) { throw 'Invalid installation' }
    foreach ($name in @('.git', 'Cargo.toml')) {
        if (Test-Path -LiteralPath (Join-Path $root $name)) { throw 'Refusing to overwrite source files' }
    }
    $parent = Get-Process -Id ([int]$env:ALBW_PARENT_PID) -ErrorAction SilentlyContinue
    if ($parent -and !$parent.WaitForExit(60000)) { throw 'Application still running' }
    $lock = [IO.File]::Open((Join-Path $root '.albw-install.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
    # A second local player may still have the same executable open.
    for ($i = 0; $i -lt 60; $i++) {
        $other = Get-Process -Name ALBW -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }
        if (!$other) { break }
        Start-Sleep -Seconds 2
    }
    if ($other) { throw 'Another player is still using this installation' }
    Add-Type -AssemblyName System.IO.Compression
    if ([IO.File]::GetAttributes($archive) -band [IO.FileAttributes]::ReparsePoint) { throw 'Unexpected link' }
    $stream = [IO.File]::Open($archive, 'Open', 'Read', 'Read')
    $hasher = [Security.Cryptography.SHA256]::Create()
    try { $actual = [BitConverter]::ToString($hasher.ComputeHash($stream)).Replace('-', '') }
    finally { $hasher.Dispose() }
    if ($actual -ne $sha) { throw 'Invalid package digest' }
    $stream.Position = 0
    $zip = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Read)
    $files = @('LICENSE', 'NOTICE.md', 'Cinzel-OFL.txt', 'THIRD-PARTY.txt', 'README.txt',
        'overrides/albw_coop.c', 'overrides/albw_enemy.c', 'overrides/albw_eur.h',
        'overrides/albw_hooks.c', 'overrides/albw_item.c', 'overrides/albw_life.c',
        'overrides/albw_prog.c', 'overrides/albw_wall.c', 'overrides/albw_world.c', 'ALBW.exe')
    $suffix = [guid]::NewGuid().ToString('N')
    $buffer = New-Object byte[] 65536
    foreach ($name in $files) {
        $matches = @($zip.Entries | Where-Object { $_.FullName -ceq $name })
        if ($matches.Count -ne 1) { throw "Invalid entry $name" }
        $entry = $matches[0]
        $max = if ($name -eq 'ALBW.exe') { 300MB } else { 16MB }
        if ($entry.Length -lt 1 -or $entry.Length -gt $max) { throw "Invalid entry $name" }
        $dest = Join-Path $root $name
        $dir = [IO.Path]::GetDirectoryName($dest)
        if (([IO.File]::GetAttributes($dir) -band [IO.FileAttributes]::ReparsePoint) -or
            ([IO.File]::GetAttributes($dest) -band [IO.FileAttributes]::ReparsePoint)) { throw 'Unexpected link' }
        $item = @{ Dest = $dest; New = "$dest.$suffix.new"; Backup = "$dest.$suffix.bak" }
        $staged += $item
        $inputStream = $entry.Open()
        try {
            $outputStream = [IO.File]::Open($item.New, 'CreateNew', 'Write', 'None')
            try {
                [int64]$written = 0
                while (($read = $inputStream.Read($buffer, 0, $buffer.Length)) -gt 0) {
                    $written += $read
                    if ($written -gt $max) { throw "Entry exceeds limit $name" }
                    $outputStream.Write($buffer, 0, $read)
                }
                if ($written -ne $entry.Length) { throw "Entry size mismatch $name" }
            } finally { $outputStream.Dispose() }
        } finally { $inputStream.Dispose() }
    }
    foreach ($item in $staged) {
        [IO.File]::Replace($item.New, $item.Dest, $item.Backup)
        $installed += $item
    }
    $success = $true
} catch {
    $message = $_.Exception.Message
    for ($i = $installed.Count - 1; $i -ge 0; $i--) {
        $item = $installed[$i]
        try { [IO.File]::Replace($item.Backup, $item.Dest, $item.New) }
        catch { $message += " | Restore $($item.Backup) manually" }
    }
    Add-Content -LiteralPath $log -Value ("{0:u} {1}" -f [datetime]::UtcNow, $message)
} finally {
    if ($zip) { $zip.Dispose() }
    if ($stream) { $stream.Dispose() }
    if ($lock) { $lock.Dispose() }
    foreach ($item in $staged) {
        [IO.File]::Delete($item.New)
        if ($success) { [IO.File]::Delete($item.Backup) }
    }
    if ($success) { [IO.File]::Delete($archive) }
}
if (!$success) { exit 1 }
