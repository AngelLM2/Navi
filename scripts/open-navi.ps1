# Opens navi.exe for real, looks at the screen, and leaves: what only Windows can prove.
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force prints | Out-Null
$env:NAVI_SETTINGS = Join-Path $env:RUNNER_TEMP 'navi\settings.toml'
# First without the character, to see what is behind the window's corners.
New-Item -ItemType Directory -Force (Split-Path $env:NAVI_SETTINGS) | Out-Null
"[pet]`nrest = `"hidden`"" | Set-Content $env:NAVI_SETTINGS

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
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr window);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [StructLayout(LayoutKind.Sequential)] public struct Box { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Box box);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr window, StringBuilder text, int size);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
    public static void Click(int x, int y) {
        SetCursorPos(x, y); System.Threading.Thread.Sleep(150);
        mouse_event(2, 0, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(60); mouse_event(4, 0, 0, 0, UIntPtr.Zero);
    }
    public static IntPtr Shown(uint wanted, string name = "Navi") {
        IntPtr found = IntPtr.Zero;
        EnumWindows((window, extra) => {
            uint process; GetWindowThreadProcessId(window, out process);
            var title = new StringBuilder(64); GetWindowText(window, title, 64);
            if (process == wanted && IsWindowVisible(window) && !IsIconic(window) && title.ToString() == name) { found = window; return false; }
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

# The corners, 8 pixels in, and the middle of the left side: what color each has now.
function Get-Colors($box) {
    $places = @(
        @(($box.Left + 8), ($box.Top + 8)), @(($box.Right - 9), ($box.Top + 8)),
        @(($box.Left + 8), ($box.Bottom - 9)), @(($box.Right - 9), ($box.Bottom - 9)),
        @(($box.Left + 8), [int](($box.Top + $box.Bottom) / 2)))
    $dot = New-Object System.Drawing.Bitmap 1, 1
    $pen = [System.Drawing.Graphics]::FromImage($dot)
    foreach ($place in $places) {
        $pen.CopyFromScreen($place[0], $place[1], 0, 0, $dot.Size)
        $dot.GetPixel(0, 0).Name
    }
    $pen.Dispose(); $dot.Dispose()
}

# How much of one processor core it used in some seconds with nobody touching it.
function Get-Work($what) {
    $navi.Refresh(); $before = $navi.TotalProcessorTime.TotalSeconds
    Start-Sleep 12
    $navi.Refresh(); $used = $navi.TotalProcessorTime.TotalSeconds - $before
    '{0}: {1:N2}% of one core, {2:N0} MB' -f $what, ($used / 12 * 100), ($navi.WorkingSet64 / 1MB)
}

function Wait-Shown($wanted, $what, $name = 'Navi') {
    foreach ($i in 1..60) {
        $shown = [Screen2]::Shown($navi.Id, $name) -ne [IntPtr]::Zero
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
    $box = New-Object Screen2+Box
    [Screen2]::GetWindowRect([Screen2]::Shown($navi.Id), [ref]$box) | Out-Null
    $with = Get-Colors $box
    [Screen2]::Press(0x1B)                  # Esc
    if ($front) {
        Wait-Shown $false 'Esc hides it'
        Start-Sleep 1
        Get-Work 'hidden'
        $without = Get-Colors $box
        Write-Host "with Navi: $with; without: $without"
        if ("$($with[0..3])" -ne "$($without[0..3])") { throw 'failed: the corners are not round' }
        if ($with[4] -eq $without[4]) { throw 'failed: the window was not drawn' }
        Write-Host 'ok: what is behind shows at the corners'
    }
    [Screen2]::Press(0x11, 0x10, 0x20)      # Ctrl+Shift+Space
    Wait-Shown $true 'the hotkey shows it'
    Start-Sleep 1
    Get-Work 'open, idle'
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

# And now as people get it: out of use, it is the character.
$env:NAVI_SETTINGS = Join-Path $env:RUNNER_TEMP 'mascote\settings.toml'
New-Item -ItemType Directory -Force (Split-Path $env:NAVI_SETTINGS) | Out-Null
"[pet]`nsleeps_after = 1" | Set-Content $env:NAVI_SETTINGS
$pet = 'Navi, mascote'
$navi = Start-Process target/release/navi.exe -PassThru
try {
    Wait-Shown $true 'the window shows'
    Start-Sleep 1
    [Screen2]::Press(0x1B)                  # Esc
    Wait-Shown $true 'the character comes out' $pet
    Wait-Shown $false 'the window is gone'
    $window = [Screen2]::Shown($navi.Id, $pet)
    if ([Screen2]::GetForegroundWindow() -eq $window) { throw 'failed: the character took the keyboard' }
    Start-Sleep 1
    Save-Screen '3-mascote'
    Get-Work 'the character, awake'
    Start-Sleep 58
    Save-Screen '4-mascote-dormindo'
    Get-Work 'the character, asleep'
    $box = New-Object Screen2+Box
    [Screen2]::GetWindowRect($window, [ref]$box) | Out-Null
    $area = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    if ($box.Right -gt $area.Right -or $box.Bottom -gt $area.Bottom) { throw 'failed: it is out of the screen' }
    [Screen2]::Click($box.Right - 50, $box.Bottom - 38)
    Wait-Shown $true 'a click opens the window'
    Wait-Shown $false 'and the character is gone' $pet
    Start-Sleep 1
    Save-Screen '5-aberto-do-mascote'
} finally {
    if (-not $navi.HasExited) { $navi.Kill() }
}
