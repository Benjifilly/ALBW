# Run on Windows x64 with the GNU Rust toolchain, GNU strip and Python 3.10+.
$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
try {
    $env:RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=build --remap-path-prefix=$($env:USERPROFILE.Replace('\','/'))=build"
    $env:CARGO_PROFILE_RELEASE_DEBUG = '0'
    $env:CARGO_PROFILE_RELEASE_STRIP = 'debuginfo'
    $env:FRESC_ICON = "$PWD/target/portable/no-private-icon.ico"
    if (Test-Path -LiteralPath $env:FRESC_ICON) { throw 'Release builds must not embed a private icon.' }
    cargo build --locked --release --bin zakuro --target-dir target/portable
    if ($LASTEXITCODE) { throw 'Release build failed' }
    python scripts/package-windows.py
    if ($LASTEXITCODE) { throw 'Packaging failed' }
    $archive = Join-Path $PWD 'dist/ALBW-Windows-x64.zip'
    $expected = ((Get-Content -LiteralPath "$archive.sha256" -Raw) -split '\s+')[0]
    if ($expected -ne (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash) {
        throw 'Portable package checksum mismatch'
    }
} finally {
    Pop-Location
}
