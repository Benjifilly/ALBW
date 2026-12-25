# Invoked only for an explicit player build, on a fresh unsigned worker.
# The resulting game client credentials are recoverable by every recipient.
param(
    [Parameter(Mandatory=$true)][string]$Worker
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Security
if (-not ('AlbwPlayerResource' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class AlbwPlayerResource {
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern IntPtr BeginUpdateResource(string path, bool discard);
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern bool UpdateResource(IntPtr file, IntPtr type, IntPtr id, ushort lang, byte[] bytes, uint length);
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern bool EndUpdateResource(IntPtr file, bool discard);
    public static void Write(string path, byte[] bytes) {
        int col = 0, rows = 1;
        foreach (byte value in bytes) {
            if (value == 10 && col >= 8) { col = 0; rows++; }
            else if (value < 33 || value > 126 || ++col > 64) throw new Exception("Invalid client profile");
        }
        if (rows != 5 || col < 8) throw new Exception("Invalid client profile");
        IntPtr file = BeginUpdateResource(path, false);
        if (file == IntPtr.Zero) throw new Exception("Cannot open worker");
        bool wrote = false;
        try {
            wrote = UpdateResource(file, new IntPtr(10), new IntPtr(181), 0, bytes, (uint)bytes.Length);
        } finally {
            if (!EndUpdateResource(file, !wrote) || !wrote) throw new Exception("Cannot write player resource");
        }
    }
}
'@
}
$filename = 'eos-player.dat'
$file = Join-Path $env:LOCALAPPDATA "ALBW\$filename"
if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing $filename for requested profile" }
$plain = [Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($file), $null, 'CurrentUser')
try {
    [AlbwPlayerResource]::Write((Resolve-Path -LiteralPath $Worker).Path, $plain)
} finally {
    [Array]::Clear($plain, 0, $plain.Length)
}
