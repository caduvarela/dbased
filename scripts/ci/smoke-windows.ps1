# Starts the release exe, checks that it stays alive with a window and saves a picture of that
# window only.
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Output | Out-Null

Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Window {
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
}
'@
[Window]::SetProcessDPIAware() | Out-Null

$process = Start-Process -FilePath (Resolve-Path $Exe) -PassThru `
    -RedirectStandardError "$Output/stderr.txt" -RedirectStandardOutput "$Output/stdout.txt"
# @NOTE: without touching the handle now, PowerShell can lose the exit code.
$null = $process.Handle
try {
    Start-Sleep -Seconds 20
    $process.Refresh()
    if ($process.HasExited) {
        Get-Content "$Output/stderr.txt"
        throw "the app exited with code $($process.ExitCode)"
    }
    $handle = $process.MainWindowHandle
    if ($handle -eq [IntPtr]::Zero -or -not [Window]::IsWindowVisible($handle)) {
        throw 'the process is alive but has no visible window'
    }
    Write-Host "Window '$($process.MainWindowTitle)' after 20 s, responding: $($process.Responding)"
    if (-not $process.Responding) { throw 'the window does not respond' }

    [Window]::SetForegroundWindow($handle) | Out-Null
    Start-Sleep -Seconds 2
    $rect = New-Object Window+Rect
    [Window]::GetWindowRect($handle, [ref]$rect) | Out-Null
    $width = $rect.Right - $rect.Left
    $height = $rect.Bottom - $rect.Top
    Write-Host "Window size: ${width}x${height}"
    $bitmap = New-Object System.Drawing.Bitmap $width, $height
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $graphics.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $bitmap.Size)
    $bitmap.Save((Join-Path (Resolve-Path $Output) 'window.png'))
    $graphics.Dispose()
    $bitmap.Dispose()

    Get-CimInstance Win32_VideoController |
        ForEach-Object { Write-Host "Video adapter: $($_.Name)" }
    if (-not $process.CloseMainWindow()) { throw 'could not ask the window to close' }
    if (-not $process.WaitForExit(20000)) { throw 'the app did not exit after closing its window' }
    if ($process.ExitCode -ne 0) {
        Get-Content "$Output/stderr.txt"
        throw "the app exited with code $($process.ExitCode) after closing its window"
    }
    Write-Host 'Closed cleanly'
}
finally {
    if (-not $process.HasExited) { $process.Kill() }
}
