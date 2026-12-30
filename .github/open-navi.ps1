# Opens navi.exe for real, looks at the screen, and leaves: what only Windows can prove.
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force prints | Out-Null
$env:NAVI_SETTINGS = Join-Path $env:RUNNER_TEMP 'navi\settings.toml'

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class Screen2 {
    public delegate bool Each(IntPtr window, IntPtr extra);
    [DllImport("user32.dll")] public static extern bool EnumWindows(Each each, IntPtr extra);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr window, StringBuilder text, int size);
    public static IntPtr Shown(uint wanted) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((window, extra) => {
            uint process; GetWindowThreadProcessId(window, out process);
            var title = new StringBuilder(64); GetWindowText(window, title, 64);
            if (process == wanted && IsWindowVisible(window) && title.ToString() == "Navi") { found = window; return false; }
            return true;
        }, IntPtr.Zero);
        return found;
    }
    public static void Press(params byte[] keys) {
        foreach (var key in keys) keybd_event(key, 0, 0, UIntPtr.Zero);
        for (int i = keys.Length - 1; i >= 0; i--) keybd_event(keys[i], 0, 2, UIntPtr.Zero);
    }
}
'@

function Save-Screen($name) {
    $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = New-Object System.Drawing.Bitmap $area.Width, $area.Height
    $pen = [System.Drawing.Graphics]::FromImage($picture)
    $pen.CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
    $picture.Save((Join-Path (Resolve-Path prints) "$name.png"))
    $pen.Dispose(); $picture.Dispose()
}

function Wait-Shown($wanted, $what) {
    foreach ($i in 1..60) {
        $shown = [Screen2]::Shown($navi.Id) -ne [IntPtr]::Zero
        if ($shown -eq $wanted) { Write-Host "ok: $what"; return }
        Start-Sleep -Milliseconds 250
    }
    Save-Screen 'falhou'
    throw "failed: $what"
}

$navi = Start-Process target/release/navi.exe -PassThru
try {
    Wait-Shown $true 'the window shows'
    Start-Sleep 2
    Save-Screen '1-aberto'
    $front = [Screen2]::GetForegroundWindow() -eq [Screen2]::Shown($navi.Id)
    Write-Host "in front: $front"
    [Screen2]::Press(0x1B)                  # Esc
    if ($front) { Wait-Shown $false 'Esc hides it' }
    [Screen2]::Press(0x11, 0x10, 0x20)      # Ctrl+Shift+Space
    Wait-Shown $true 'the hotkey shows it'
    Start-Sleep 1
    [Screen2]::Press(0x11, 0xBC)            # Ctrl+,
    Start-Sleep 2
    Save-Screen '2-ajustes'
    $second = Start-Process target/release/navi.exe -PassThru
    if (-not $second.WaitForExit(10000)) { $second.Kill(); throw 'failed: a second Navi stayed open' }
    Write-Host 'ok: a second Navi leaves'
    $navi.Refresh()
    if ($navi.HasExited) { throw 'failed: Navi closed by itself' }
    '{0:N0} MB in use' -f ($navi.WorkingSet64 / 1MB)
    '{0:N1} MB navi.exe' -f ((Get-Item target/release/navi.exe).Length / 1MB)
} finally {
    if (-not $navi.HasExited) { $navi.Kill() }
}
