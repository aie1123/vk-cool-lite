$ErrorActionPreference = 'Stop'

# Auto-locate vk-cool-lite.exe relative to this script (supports both release zip and source build)
$candidates = @(
    (Join-Path $PSScriptRoot "vk-cool-lite.exe"),
    (Join-Path $PSScriptRoot "src-tauri\target\release\vk-cool-lite.exe")
)
$srcExe = $candidates | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
if (-not $srcExe) {
    throw "Could not find vk-cool-lite.exe next to this script or in src-tauri\target\release\."
}

$installDir = Join-Path $env:LOCALAPPDATA "VK-Cool-Lite"
$destExe = Join-Path $installDir "vk-cool-lite.exe"
$desktopDir = [Environment]::GetFolderPath('Desktop')
$shortcutPath = Join-Path $desktopDir "VK-Cool Lite.lnk"
$taskName = "VK-Cool-Lite"

# The portable EXE shares settings, but owns a separate binary and logon task.
# Never terminate an instance by process name or replace a foreign task/link.
$running = @(Get-Process -Name 'vk-cool-lite' -ErrorAction SilentlyContinue)
if ($running | Where-Object { $_.Path -eq $destExe }) {
    throw "Exit VK-Cool Lite from the tray before updating $destExe."
}
foreach ($path in $installDir, $destExe, $shortcutPath) {
    if ((Test-Path -LiteralPath $path) -and
        ((Get-Item -LiteralPath $path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Refusing to replace a linked path: $path"
    }
}
$previous = Get-ScheduledTask -TaskPath '\' -TaskName $taskName -ErrorAction SilentlyContinue
if ($previous -and ($previous.Actions.Count -ne 1 -or $previous.Actions[0].Execute -ne $destExe)) {
    throw "The task $taskName belongs to another installation."
}
$wsh = New-Object -ComObject WScript.Shell
$launcher = Join-Path $env:SystemRoot 'System32\schtasks.exe'
$arguments = "/run /tn `"$taskName`""
if (Test-Path -LiteralPath $shortcutPath) {
    $previousLink = $wsh.CreateShortcut($shortcutPath)
    if ($previousLink.TargetPath -ne $destExe -and
        ($previousLink.TargetPath -ne $launcher -or $previousLink.Arguments -ne $arguments -or
         $previousLink.WorkingDirectory -ne $installDir)) {
        throw "The desktop shortcut belongs to another installation."
    }
}
New-Item -ItemType Directory -Force -Path $installDir | Out-Null
if ($srcExe -ne $destExe) {
    Copy-Item -LiteralPath $srcExe -Destination $destExe -Force
}

# On-demand desktop shortcut only. The app manages logon separately by explicit opt-in.
$action = New-ScheduledTaskAction -Execute $destExe -WorkingDirectory $installDir
$principal = New-ScheduledTaskPrincipal -UserId $env:USERNAME -LogonType Interactive -RunLevel Highest
$settings = New-ScheduledTaskSettingsSet `
    -AllowStartIfOnBatteries `
    -DontStopIfGoingOnBatteries `
    -ExecutionTimeLimit ([TimeSpan]::Zero) `
    -MultipleInstances Parallel

Register-ScheduledTask `
    -TaskPath '\' -TaskName $taskName `
    -Action $action `
    -Principal $principal `
    -Settings $settings `
    -Description "VK-Cool Lite AIO LCD Controller (Elevated for PawnIO CPU temperature)" `
    -Force | Out-Null

# Create Desktop shortcut that triggers the task silently without UAC prompt or console flash
# Write to ASCII temp path first then Move-Item (avoids WScript.Shell ANSI codepage failures on Chinese OneDrive Desktop paths)
$tmpShortcut = Join-Path $env:TEMP ("VK-Cool-Lite-" + [guid]::NewGuid() + ".lnk")
$lnk = $wsh.CreateShortcut($tmpShortcut)
$lnk.TargetPath = $launcher
$lnk.Arguments = $arguments
$lnk.WorkingDirectory = $installDir
$lnk.IconLocation = "$destExe,0"
$lnk.WindowStyle = 7  # Minimized (prevents console window flash)
$lnk.Description = "VK-Cool Lite (Zero-GPU AIO LCD Controller)"
$lnk.Save()
Move-Item -LiteralPath $tmpShortcut -Destination $shortcutPath -Force

# Refresh Windows Shell icon cache so updated icon renders immediately on Desktop
Start-Process -FilePath "$env:SystemRoot\System32\ie4uinit.exe" -ArgumentList "-show" -WindowStyle Hidden -ErrorAction SilentlyContinue

if ($running.Count -eq 0) {
    Start-ScheduledTask -TaskPath '\' -TaskName $taskName
} else {
    Write-Host "Left the running portable copy unchanged. Use the shortcut after exiting it."
}

Write-Host "Done! Shortcut created at: $shortcutPath" -ForegroundColor Green
