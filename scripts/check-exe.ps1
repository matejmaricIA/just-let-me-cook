# Checks a built cook.exe (SPEC.md 6 and 9): at most 10 MB, the frying pan in
# it as icon resource 1 (build.rs links it in), and no Visual C++ runtime DLL
# needed. Fails with exit code 1 otherwise. Used by .github/workflows/ci.yml
# and release.yml; works the same on a local build.
#
#   .\scripts\check-exe.ps1 target\release\cook.exe
#   .\scripts\check-exe.ps1 target\debug\cook.exe -IconOnly    # a debug build is far over 10 MB
#
# 10 MB is 10 x 1024 x 1024 bytes, the unit Explorer and docs/ use. The icon
# is read back with LoadLibraryEx and FindResource: what Windows itself sees.

param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [long]$MaxBytes = 10MB,
    # Skip the size limit (for a debug build, which CI builds to check the icon).
    [switch]$IconOnly
)

$ErrorActionPreference = 'Stop'
$path = (Resolve-Path $Exe).Path
$failed = $false
function Fail([string]$message) {
    if ($env:GITHUB_ACTIONS) { Write-Host "::error::$message" } else { Write-Host "FAILED: $message" -ForegroundColor Red }
    $script:failed = $true
}

$size = (Get-Item $path).Length
$line = '{0}: {1:N0} bytes ({2:N2} MB)' -f (Split-Path $path -Leaf), $size, ($size / 1MB)
if ($IconOnly) {
    Write-Host "$line, size not checked"
} elseif ($size -gt $MaxBytes) {
    Fail ('{0}, over the limit of {1:N0} bytes' -f $line, $MaxBytes)
} else {
    Write-Host ('{0}, within the limit of {1:N0} bytes' -f $line, $MaxBytes)
}

if (-not ('CookExe' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class CookExe {
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern IntPtr LoadLibraryExW(string path, IntPtr file, uint flags);
    [DllImport("kernel32.dll")] static extern bool FreeLibrary(IntPtr module);
    [DllImport("kernel32.dll")] static extern IntPtr FindResourceW(IntPtr module, IntPtr name, IntPtr type);
    [DllImport("kernel32.dll")] static extern IntPtr LoadResource(IntPtr module, IntPtr info);
    [DllImport("kernel32.dll")] static extern IntPtr LockResource(IntPtr data);
    [DllImport("kernel32.dll")] static extern uint SizeofResource(IntPtr module, IntPtr info);

    const uint AsDatafile = 0x2, AsImageResource = 0x20;
    const int RtIcon = 3, RtGroupIcon = 14;

    // The sizes (in pixels) of the images in icon group 1, or null if the
    // exe has no such group. Throws if an image the group names is missing.
    public static int[] IconSizes(string path) {
        IntPtr module = LoadLibraryExW(path, IntPtr.Zero, AsDatafile | AsImageResource);
        if (module == IntPtr.Zero) throw new Win32Exception();
        try {
            IntPtr info = FindResourceW(module, (IntPtr)1, (IntPtr)RtGroupIcon);
            if (info == IntPtr.Zero) return null;
            int length = (int)SizeofResource(module, info);
            var group = new byte[length];
            Marshal.Copy(LockResource(LoadResource(module, info)), group, 0, length);
            // GRPICONDIR: reserved, type, count; then 14-byte entries whose
            // first byte is the width (0 = 256) and last two the RT_ICON id.
            int count = BitConverter.ToUInt16(group, 4);
            var sizes = new int[count];
            for (int i = 0; i < count; i++) {
                int at = 6 + 14 * i;
                sizes[i] = group[at] == 0 ? 256 : group[at];
                int id = BitConverter.ToUInt16(group, at + 12);
                if (FindResourceW(module, (IntPtr)id, (IntPtr)RtIcon) == IntPtr.Zero)
                    throw new Exception("icon image " + id + " is missing");
            }
            return sizes;
        } finally {
            FreeLibrary(module);
        }
    }
}
'@
}

$sizes = [CookExe]::IconSizes($path)
if ($null -eq $sizes -or $sizes.Count -eq 0) {
    Fail 'no icon: icon group resource 1 is missing'
} else {
    Write-Host "icon: $($sizes.Count) images, $(($sizes | ForEach-Object { "$_ px" }) -join ', ')"
}

# The Visual C++ runtime isn't part of Windows, so cook.exe mustn't need its
# DLLs (an MSVC build links it in with +crt-static, see .cargo/config.toml).
# DLL names are plain ASCII in the import table.
$text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($path))
$runtime = @('vcruntime140', 'msvcp140') | Where-Object { $text.IndexOf($_, [StringComparison]::OrdinalIgnoreCase) -ge 0 }
if ($runtime) {
    Fail "needs the Visual C++ runtime: imports $($runtime -join ', ')"
} else {
    Write-Host 'runtime: no Visual C++ runtime DLLs needed'
}

if ($failed) { exit 1 }
exit 0
