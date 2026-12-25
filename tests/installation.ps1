# Run with powershell -NoProfile -File tests\installation.ps1
# This harness runs the two scripts with an in-memory file, process, task and
# shell model. It must never access a real shortcut, scheduled task or process.
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$installer = Join-Path $repo 'install_shortcut.ps1'
$uninstaller = Join-Path $repo 'uninstall.ps1'

function Assert-VkLiteTest($condition, $message) {
    if (-not $condition) { throw $message }
}
function Assert-VkLiteThrows([scriptblock] $Operation, [string] $Expected) {
    try { & $Operation } catch {
        if ($_.Exception.Message -notlike "*$Expected*") { throw }
        return
    }
    throw "Expected rejection containing $Expected"
}

# Fail before executing the subject if a new command has not been reviewed.
$mocked = @(
    'Get-Process', 'Stop-Process', 'Get-ScheduledTask', 'Unregister-ScheduledTask',
    'Register-ScheduledTask', 'New-ScheduledTaskAction', 'New-ScheduledTaskPrincipal',
    'New-ScheduledTaskSettingsSet', 'Start-ScheduledTask', 'New-Object', 'Start-Process',
    'Test-Path', 'Get-Item', 'Get-ChildItem', 'New-Item', 'Remove-Item', 'Copy-Item',
    'Move-Item', 'Start-Sleep', 'Read-Host', 'Resolve-Path'
)
foreach ($subject in $installer, $uninstaller) {
    $tokens = $null
    $errors = $null
    $ast = [System.Management.Automation.Language.Parser]::ParseFile($subject, [ref]$tokens, [ref]$errors)
    Assert-VkLiteTest ($errors.Count -eq 0) "Cannot parse $subject"
    $safe = @('Join-Path', 'Where-Object', 'Select-Object', 'Out-Null', 'Write-Host',
        'Write-Warning', 'Split-Path', 'Test-VkLiteTree', 'Test-VkLiteShortcut')
    $commands = $ast.FindAll({param($node) $node -is [System.Management.Automation.Language.CommandAst]}, $true)
    foreach ($command in $commands) {
        $name = $command.GetCommandName()
        Assert-VkLiteTest ($name -and ($mocked -contains $name -or $safe -contains $name)) "Unreviewed command in $subject - $name"
    }
}

function Stop-Process { throw 'Process termination was attempted' }
function Get-Process { $model.processes }
function Start-Sleep {}
function Read-Host { $model.answer }
function Get-ScheduledTask {
    param($TaskPath, $TaskName, $ErrorAction)
    if ($TaskPath -eq '\' -or -not $TaskPath) { $model.tasks[$TaskName] }
}
function Unregister-ScheduledTask {
    param($InputObject, $TaskName, $TaskPath, $Confirm)
    if ($InputObject) { $TaskName = $InputObject.TaskName }
    $model.tasks.Remove($TaskName)
}
function New-ScheduledTaskAction {
    param($Execute, $WorkingDirectory)
    [pscustomobject]@{Execute = $Execute; WorkingDirectory = $WorkingDirectory}
}
function New-ScheduledTaskPrincipal {}
function New-ScheduledTaskSettingsSet {}
function Register-ScheduledTask {
    param($TaskName, $Action, $Principal, $Settings, $Description, $TaskPath, [switch] $Force)
    $model.tasks[$TaskName] = [pscustomobject]@{TaskName = $TaskName; Actions = @($Action)}
}
function Start-ScheduledTask { $model.started = $true }
function Start-Process {}
function Test-Path {
    param($LiteralPath, $Path, $PathType)
    if (-not $LiteralPath) { $LiteralPath = $Path }
    if ($LiteralPath -eq (Join-Path $repo 'vk-cool-lite.exe')) { return $true }
    if ($LiteralPath -like '*.lnk') { return $model.shortcut }
    return $model.files.ContainsKey($LiteralPath)
}
function Get-Item {
    param($LiteralPath, [switch] $Force)
    $attrs = [System.IO.FileAttributes]::Normal
    if ($LiteralPath -eq $model.link) { $attrs = [System.IO.FileAttributes]::ReparsePoint }
    [pscustomobject]@{ FullName = $LiteralPath; Attributes = $attrs; PSIsContainer = $model.files[$LiteralPath] -eq 'dir' }
}
function Resolve-Path {
    param($LiteralPath)
    [pscustomobject]@{Path = $LiteralPath; ProviderPath = $LiteralPath}
}
function Get-ChildItem {
    param($LiteralPath, [switch] $Force)
    foreach ($entry in $model.files.Keys) {
        if ((Split-Path -Parent $entry) -eq $LiteralPath) { Get-Item -LiteralPath $entry }
    }
}
function New-Item {
    param($ItemType, $Path, [switch] $Force)
    $model.files[$Path] = 'dir'
}
function Remove-Item {
    param($LiteralPath, [switch] $Recurse, [switch] $Force)
    if ($LiteralPath -like '*.lnk') { $model.shortcut = $false; return }
    Assert-VkLiteTest ($LiteralPath -like "$root\*") "Unexpected delete outside install directory - $LiteralPath"
    $model.files.Remove($LiteralPath)
}
function Copy-Item {
    param($LiteralPath, $Destination, [switch] $Force)
    $model.files[$Destination] = 'installed'
}
function Move-Item { $model.shortcut = $true }
function New-Object {
    param($ComObject)
    Assert-VkLiteTest ($ComObject -eq 'WScript.Shell') 'Unrecognized COM object'
    $shell = [pscustomobject]@{}
    $shell | Add-Member ScriptMethod CreateShortcut {
        param($path)
        if ($model.shortcut -and $path -like '*VK-Cool Lite.lnk') { return $model.lnk }
        $lnk = [pscustomobject]@{TargetPath=''; Arguments=''; WorkingDirectory=''; IconLocation=''; WindowStyle=0; Description=''}
        $lnk | Add-Member ScriptMethod Save { $model.lnk = $this }
        $lnk
    }
    $shell
}

foreach ($name in $mocked) {
    Assert-VkLiteTest ((Get-Command $name).CommandType -eq 'Function') "Missing mock $name"
}

$original = $env:LOCALAPPDATA
try {
    $env:LOCALAPPDATA = 'C:\VkLite-Simulated-Profile'
    $root = Join-Path $env:LOCALAPPDATA 'VK-Cool-Lite'
    $exe = Join-Path $root 'vk-cool-lite.exe'
    $cfg = Join-Path $root 'config.json'
    $assets = Join-Path $root 'assets'
    $custom = Join-Path $root 'keep.txt'
    $other = 'D:\Portable\vk-cool-lite.exe'
    $launch = 'VK-Cool-Lite'
    $logon = "VK-Cool-Lite-Logon-$env:USERNAME"
    $model = @{
        files = @{$root='dir'; $exe='old'; $cfg='config'; $assets='dir'; $custom='private'}
        processes = @([pscustomobject]@{Path=$other}); tasks = @{}
        shortcut = $false; started = $false; link = $null; answer = 'NO'
    }
    & $installer
    Assert-VkLiteTest ($model.files[$exe] -eq 'installed') 'Installation missed the target'
    Assert-VkLiteTest ($model.shortcut -and $model.tasks[$launch].Actions[0].Execute -eq $exe) 'Bad task or shortcut'
    Assert-VkLiteTest (-not $model.started) 'Portable copy was interrupted'
    $model.tasks[$logon] = [pscustomobject]@{TaskName=$logon; Source='com.vkcool.lite.logon'; Actions=@([pscustomobject]@{Execute=$other})}
    & $uninstaller
    Assert-VkLiteTest (-not $model.files.ContainsKey($exe) -and -not $model.shortcut) 'Installed executable or shortcut remained'
    Assert-VkLiteTest (-not $model.tasks.ContainsKey($launch) -and $model.tasks.ContainsKey($logon)) 'Wrong scheduler task removed'
    Assert-VkLiteTest ($model.files[$cfg] -eq 'config' -and $model.files[$assets] -eq 'dir') 'Shared settings were lost'
    $model.processes = @([pscustomobject]@{Path=$exe})
    Assert-VkLiteThrows { & $installer } 'tray'
    Assert-VkLiteThrows { & $uninstaller } 'tray'
    $model.processes = @()
    & $installer
    Assert-VkLiteTest $model.started 'A clean install should start the app'
    & $installer
    $model.lnk.TargetPath = $other
    Assert-VkLiteThrows { & $installer } 'another'
    $model.tasks[$launch].Actions[0].Execute = $other
    Assert-VkLiteThrows { & $installer } 'another'
    & $uninstaller
    Assert-VkLiteTest ($model.tasks.ContainsKey($launch) -and $model.shortcut) 'Removed a foreign task or shortcut'
    $model.processes = @([pscustomobject]@{Path=$other})
    Assert-VkLiteThrows { & $uninstaller -RemoveUserData } 'portable'
    $model.processes = @()
    & $uninstaller -RemoveUserData
    Assert-VkLiteTest ($model.files[$cfg] -eq 'config') 'Deleted data without confirmation'
    $model.answer = 'REMOVE'
    $model.link = $assets
    Assert-VkLiteThrows { & $uninstaller -RemoveUserData } 'link'
    $model.link = Join-Path $assets 'linked-directory'
    $model.files[$model.link] = 'dir'
    Assert-VkLiteThrows { & $uninstaller -RemoveUserData } 'link'
    $model.files.Remove($model.link)
    $model.link = $null
    & $uninstaller -RemoveUserData
    Assert-VkLiteTest (-not $model.files.ContainsKey($cfg) -and -not $model.files.ContainsKey($assets)) 'Confirmed cleanup did not run'
    Assert-VkLiteTest ($model.files[$custom] -eq 'private') 'Cleanup touched unrelated content'
    Write-Host 'PASS installation, identity guards, portable coexistence and opt-in cleanup (simulation)'
} finally {
    $env:LOCALAPPDATA = $original
}
