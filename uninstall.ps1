# The optional purge is deliberately separate from the default uninstall.
param([switch] $RemoveUserData)
$ErrorActionPreference = 'Stop'

$installDir = [IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA 'VK-Cool-Lite'))
$destExe = Join-Path $installDir 'vk-cool-lite.exe'
$shortcutPath = Join-Path ([Environment]::GetFolderPath('Desktop')) 'VK-Cool Lite.lnk'
$taskName = 'VK-Cool-Lite'
$logonName = "VK-Cool-Lite-Logon-$env:USERNAME"

$running = @(Get-Process -Name 'vk-cool-lite' -ErrorAction SilentlyContinue)
if ($running | Where-Object { $_.Path -eq $destExe }) {
    throw "Exit VK-Cool Lite from the tray before uninstalling $destExe."
}
if (Test-Path -LiteralPath $installDir) {
    $installed = Get-Item -LiteralPath $installDir -Force
    if (-not $installed.PSIsContainer -or $installed.FullName -ne $installDir -or
        ($installed.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Refusing to uninstall through a linked or unexpected directory."
    }
}

# Windows PowerShell 5 can follow a junction during recursive removal.
# Verify the entire candidate tree before deleting anything from it.
function Test-VkLiteTree($Entry) {
    if (($Entry.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        -not $Entry.FullName.StartsWith("$installDir\", [StringComparison]::OrdinalIgnoreCase)) {
        throw "Refusing to remove a linked or unexpected path: $($Entry.FullName)"
    }
    if ($Entry.PSIsContainer) {
        foreach ($child in Get-ChildItem -LiteralPath $Entry.FullName -Force) {
            Test-VkLiteTree $child
        }
    }
}

$cleanup = @()
if ($RemoveUserData) {
    if ($running.Count -gt 0) {
        throw "Exit the portable copy from the tray before deleting shared data."
    }
    Write-Warning "This also removes shared settings, layouts, imported backgrounds and app bindings used by portable copies in $installDir."
    if ((Read-Host 'Type REMOVE to delete shared Lite data') -ceq 'REMOVE') {
        $files = @('config.json', 'a005-studio.json', 'mcvkc03.json', 'desktop.json',
            'front-library.json', 'square-library.json', 'selected-apps.json', 'square-transaction.json')
        $directories = @('assets', 'WebView_Admin', 'WebView_User')
        foreach ($name in ($files + $directories)) {
            $target = Join-Path $installDir $name
            if (-not (Test-Path -LiteralPath $target)) { continue }
            $item = Get-Item -LiteralPath $target -Force
            if ($item.FullName -ne $target -or $item.PSIsContainer -ne ($directories -contains $name)) {
                throw "Unexpected data path: $target"
            }
            Test-VkLiteTree $item
            $cleanup += $item
        }
    }
}

# Only remove tasks and shortcuts tied to this specific installation.
foreach ($name in $logonName, $taskName) {
    $task = Get-ScheduledTask -TaskPath '\' -TaskName $name -ErrorAction SilentlyContinue
    if ($task -and $task.Actions.Count -eq 1 -and $task.Actions[0].Execute -eq $destExe -and
        ($name -ne $logonName -or $task.Source -eq 'com.vkcool.lite.logon')) {
        Unregister-ScheduledTask -InputObject $task -Confirm:$false
    }
}
if (Test-Path -LiteralPath $shortcutPath -PathType Leaf) {
    $wsh = New-Object -ComObject WScript.Shell
    $link = $wsh.CreateShortcut($shortcutPath)
    $launcher = Join-Path $env:SystemRoot 'System32\schtasks.exe'
    if ($link.TargetPath -eq $destExe -or
        ($link.TargetPath -eq $launcher -and $link.WorkingDirectory -eq $installDir -and
         $link.Arguments -eq ('/run /tn "' + $taskName + '"'))) {
        Remove-Item -LiteralPath $shortcutPath -Force
    }
}
if (Test-Path -LiteralPath $destExe -PathType Leaf) {
    Remove-Item -LiteralPath $destExe -Force
}
foreach ($item in $cleanup) {
    $target = (Resolve-Path -LiteralPath $item.FullName).ProviderPath
    if ($target -ne $item.FullName -or (Split-Path -Parent $target) -ne $installDir) {
        throw "Unexpected resolved path: $target"
    }
    Remove-Item -LiteralPath $target -Force -Recurse:$item.PSIsContainer
}
if ($cleanup.Count) {
    Write-Host "Removed the installation and confirmed shared Lite data."
} else {
    Write-Host "Removed the installation. Shared user data was kept in $installDir."
}
