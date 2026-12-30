param([string]$Install = "$env:ProgramFiles\Rainmeter")
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..").Path
$binary = Join-Path $Install 'Rainmeter.exe'
if ((Get-Item $binary).VersionInfo.FileVersion -ne '5.0.3.5430') {
    throw 'The reference requires Rainmeter 5.0.3.5430'
}
if (Get-Process Rainmeter -ErrorAction SilentlyContinue) {
    throw 'Use a desktop without a running Rainmeter instance'
}
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class SkinWindow {
    public delegate bool Visitor(IntPtr window, IntPtr parameter);
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect { public int left, top, right, bottom; }
    [DllImport("user32.dll")] static extern bool EnumWindows(Visitor visitor, IntPtr parameter);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    public static IntPtr SetDpi(IntPtr context) => SetThreadDpiAwarenessContext(context);
    public static Rect Find(uint pid) {
        Rect found = default(Rect);
        EnumWindows((window, _) => {
            uint owner;
            Rect r;
            GetWindowThreadProcessId(window, out owner);
            if (owner == pid && IsWindowVisible(window) && GetWindowRect(window, out r)
                && r.right - r.left == 256 && r.bottom - r.top == 256) {
                found = r;
                return false;
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
}
'@
$work = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ("stellarmeter-" + [guid]::NewGuid()))
$previous = [SkinWindow]::SetDpi([IntPtr]::new(-4))
try {
    foreach ($item in @('Rainmeter.exe','Rainmeter.exe.config','Rainmeter.dll','Languages','Defaults')) {
        Copy-Item -LiteralPath (Join-Path $Install $item) -Destination $work.FullName -Recurse
    }
    $skin = New-Item -ItemType Directory -Path "$work\Skins\Reference" -Force
    Copy-Item -LiteralPath "$root\tests\fixtures\pixels\Reference.ini" -Destination $skin.FullName
    @"
[Rainmeter]
SkinPath=$work\Skins\
DisableVersionCheck=1
HardwareAcceleration=0
TrayIcon=0
[Reference]
Active=1
WindowX=50
WindowY=50
AlwaysOnTop=2
"@ | Set-Content -LiteralPath "$work\Rainmeter.ini" -Encoding Unicode
    $app = Start-Process -FilePath "$work\Rainmeter.exe" -WorkingDirectory $work.FullName -WindowStyle Hidden -PassThru
    for ($i = 0; $i -lt 80; $i++) {
        Start-Sleep -Milliseconds 100
        if ($app.HasExited) { throw 'Rainmeter exited before rendering the reference' }
        $rect = [SkinWindow]::Find($app.Id)
        if ($rect.right -gt $rect.left) { break }
    }
    if ($rect.right -eq $rect.left) { throw 'Reference skin was not visible at 100% scale' }
    Start-Sleep -Milliseconds 600
    $bitmap = [Drawing.Bitmap]::new(256,256)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    $graphics.CopyFromScreen($rect.left,$rect.top,0,0,$bitmap.Size)
    $pixels = [byte[]]::new(256*256*4)
    for ($y = 0; $y -lt 256; $y++) {
        for ($x = 0; $x -lt 256; $x++) {
            $p = $bitmap.GetPixel($x,$y)
            $i = 4 * ($y * 256 + $x)
            $pixels[$i] = $p.R
            $pixels[$i+1] = $p.G
            $pixels[$i+2] = $p.B
            $pixels[$i+3] = 255
        }
    }
    if ($bitmap.GetPixel(0,0).Name -ne 'ff132333' -or $bitmap.GetPixel(255,160).Name -ne 'ffffffff') {
        throw 'Reference capture was obstructed or rendered incorrectly'
    }
    $env:STELLARMETER_REFERENCE_RGBA = "$work\reference.rgba"
    [IO.File]::WriteAllBytes($env:STELLARMETER_REFERENCE_RGBA, $pixels)
    cargo test --manifest-path "$root\Cargo.toml" --locked rainmeter_5_0_3_reference -- --nocapture
    if ($LASTEXITCODE -ne 0) { throw 'Pixel comparison failed' }
} finally {
    [void][SkinWindow]::SetDpi($previous)
    if ($graphics) { $graphics.Dispose() }
    if ($bitmap) { $bitmap.Dispose() }
    if ($app -and !$app.HasExited) { $app.Kill(); $app.WaitForExit() }
    Remove-Item Env:STELLARMETER_REFERENCE_RGBA -ErrorAction SilentlyContinue
    if ($work.FullName -eq (Resolve-Path -LiteralPath $work.FullName).Path -and $work.Name -match '^stellarmeter-[a-f0-9-]{36}$' -and $work.Parent.FullName -eq [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath())) {
        Remove-Item -LiteralPath $work.FullName -Recurse -Force
    }
}
