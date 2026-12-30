# Windows functional test. Read both the application's first icon group and
# the images returned by the shell. Do not clear or rebuild any icon cache.
param(
    [Parameter(Mandatory=$true)][string]$Exe,
    [Parameter(Mandatory=$true)][string]$OutDir,
    [string]$Reference = 'apps/desktop/src-tauri/icons/icon.ico'
)
$ErrorActionPreference = 'Stop'
$exeFile = (Resolve-Path -LiteralPath $Exe).ProviderPath
$icoFile = (Resolve-Path -LiteralPath $Reference).ProviderPath
if (Test-Path -LiteralPath $OutDir) { throw 'Choose a new output directory' }
$folder = (New-Item -ItemType Directory -Path $OutDir).FullName
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class SophyIconReader {
    [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
    public struct FileInfo {
        public IntPtr hIcon; public int iIcon; public uint attrs;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst=260)] public string displayName;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst=80)] public string typeName;
    }
    [DllImport("shell32.dll", CharSet=CharSet.Unicode)]
    public static extern IntPtr SHGetFileInfo(string name, uint attrs, out FileInfo info, uint size, uint flags);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    public static extern uint PrivateExtractIcons(string file, int start, int width, int height,
        out IntPtr icon, out uint id, uint n, uint flags);
    [DllImport("user32.dll")]
    public static extern bool DestroyIcon(IntPtr icon);
}
'@

function Read-SophyFileIcon([string]$File, [int]$Size) {
    $handle = [IntPtr]::Zero
    if ($Size -eq 0 -or $Size -eq 1) {
        # SHGFI_ICON with SHGFI_LARGEICON or SHGFI_SMALLICON
        $info = New-Object SophyIconReader+FileInfo
        $bytes = [Runtime.InteropServices.Marshal]::SizeOf($info)
        if (![SophyIconReader]::SHGetFileInfo($File,0,[ref]$info,$bytes,(0x100+$Size))) {
            throw 'Windows shell lookup failed'
        }
        $handle = $info.hIcon
    } else {
        [uint32]$id = 0
        if ([SophyIconReader]::PrivateExtractIcons($File,0,$Size,$Size,[ref]$handle,[ref]$id,1,0) -ne 1) {
            throw "Missing first icon group at $Size px"
        }
    }
    try {
        $icon = [System.Drawing.Icon]::FromHandle($handle)
        try { return $icon.ToBitmap() } finally { $icon.Dispose() }
    } finally {
        [void][SophyIconReader]::DestroyIcon($handle)
    }
}

function Get-SophyPngHash([Drawing.Bitmap]$Image) {
    $buffer = New-Object System.IO.MemoryStream
    try {
        $Image.Save($buffer, [Drawing.Imaging.ImageFormat]::Png)
        $buffer.Position = 0
        return (Get-FileHash -InputStream $buffer -Algorithm SHA256).Hash.ToLowerInvariant()
    } finally { $buffer.Dispose() }
}

$results = foreach ($size in @(0,1,16,24,32,48,64,72,96,128,256)) {
    $source = if ($size -eq 0) {'shell-large'} elseif ($size -eq 1) {'shell-small'} else {"exe-$size"}
    $actual = Read-SophyFileIcon $exeFile $size
    try {
        $width = $actual.Width
        if ($width -ne $actual.Height -or ($size -gt 1 -and $width -ne $size)) { throw "Unexpected size for $source" }
        $actual.Save((Join-Path $folder "$source.png"), [Drawing.Imaging.ImageFormat]::Png)
        # Use the same Windows API on both sides. Shell image lists perform
        # an extra premultiplied-alpha conversion at the rounded corners.
        $expected = Read-SophyFileIcon $icoFile $size
        try {
            $digest = Get-SophyPngHash $actual
            [ordered]@{source=$source; width=$width; sha256=$digest; matches_ico=($digest -eq (Get-SophyPngHash $expected))}
        } finally { $expected.Dispose() }
    } finally { $actual.Dispose() }
}
$failed = @($results | Where-Object { !$_.matches_ico })
$summary = [ordered]@{
    status = $(if ($failed.Count) { 'FAIL' } else { 'PASS' })
    launcher = [IO.Path]::GetFileName($exeFile)
    desktop_sha256 = (Get-FileHash -LiteralPath $exeFile -Algorithm SHA256).Hash.ToLowerInvariant()
    reference_sha256 = (Get-FileHash -LiteralPath $icoFile -Algorithm SHA256).Hash.ToLowerInvariant()
    images = $results
}
$summary | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $folder 'summary.json') -Encoding ASCII
if ($failed.Count) { throw "Unexpected icons: $($failed.source -join ', ')" }
Write-Output "PASS $($results.Count) native Windows icons match icon.ico"
