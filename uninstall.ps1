$ErrorActionPreference = 'Stop'

$installDir = Join-Path $env:LOCALAPPDATA "VK-Cool-Lite"
$desktopDir = [Environment]::GetFolderPath('Desktop')
$shortcutPath = Join-Path $desktopDir "VK-Cool Lite.lnk"
$taskName = "VK-Cool-Lite"
$logonName = "VK-Cool-Lite-Logon-$env:USERNAME"

Write-Host "Stopping running VK-Cool Lite process..." -ForegroundColor Cyan
Get-Process -Name "vk-cool-lite" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 400

# Only remove a logon entry owned by this installation. Leave portable copies alone.
$logon = Get-ScheduledTask -TaskPath '\' -TaskName $logonName -ErrorAction SilentlyContinue
if ($logon -and $logon.Source -eq 'com.vkcool.lite.logon' -and
    $logon.Actions.Count -eq 1 -and $logon.Actions[0].Execute -eq (Join-Path $installDir 'vk-cool-lite.exe')) {
    Unregister-ScheduledTask -InputObject $logon -Confirm:$false
    Write-Host "Removed login task: $logonName" -ForegroundColor Green
}

if (Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue) {
    Unregister-ScheduledTask -TaskName $taskName -Confirm:$false
    Write-Host "Removed scheduled task (auto-start disabled): $taskName" -ForegroundColor Green
} else {
    Write-Host "Scheduled task not found (already removed)." -ForegroundColor Yellow
}

if (Test-Path -LiteralPath $shortcutPath) {
    Remove-Item -LiteralPath $shortcutPath -Force
    Write-Host "Removed desktop shortcut: $shortcutPath" -ForegroundColor Green
}

if (Test-Path -LiteralPath $installDir) {
    Remove-Item -LiteralPath $installDir -Recurse -Force -ErrorAction SilentlyContinue
    if (Test-Path -LiteralPath $installDir) {
        Write-Host "Warning: Some files in $installDir are still locked; remove manually after reboot." -ForegroundColor Yellow
    } else {
        Write-Host "Removed local program & config directory: $installDir" -ForegroundColor Green
    }
}

Write-Host "`nVK-Cool Lite uninstalled cleanly. Press any key to exit..." -ForegroundColor Green
$null = $Host.UI.RawUI.ReadKey('NoEcho,IncludeKeyDown')
