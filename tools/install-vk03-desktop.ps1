#Requires -RunAsAdministrator
# Optional MCVKC03 driver staging. Does not create a persistent display adapter.
# https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/tag/26.12.3
[CmdletBinding()]
param([Parameter(Mandatory)][string]$DriverFolder)

$ErrorActionPreference = 'Stop'
if (-not [Environment]::Is64BitProcess -or $env:PROCESSOR_ARCHITECTURE -ne 'AMD64') {
    throw 'Run in 64-bit PowerShell on Windows x64.'
}
$folder = (Get-Item -LiteralPath $DriverFolder).FullName
$expected = @{
    'MttVDD.cat' = 'EE3501E3120210E16CF198B57CAC55B23F4AD41A58F597199D99C47D6A5F5AC8'
    'MttVDD.dll' = 'B0E39E6EA01171F1DCA7B047D09100400F40883CE6A4FE1B37EB80AC095D7828'
    'MttVDD.inf' = '2CB2BBF71A3174BC37E5E12BE245EB8B767B6B3AAC0AB2B36DA55CCC61F943B9'
}
foreach ($name in $expected.Keys) {
    if ((Get-FileHash -LiteralPath (Join-Path $folder $name) -Algorithm SHA256).Hash -ne $expected[$name]) {
        throw "Unexpected driver file: $name"
    }
}
if ((Get-AuthenticodeSignature -LiteralPath (Join-Path $folder 'MttVDD.cat')).Status -ne 'Valid') {
    throw 'The driver catalog signature is not valid.'
}
$dest = 'C:\VirtualDisplayDriver'
if ((Test-Path -LiteralPath $dest) -or (Test-Path -LiteralPath 'HKLM:\SOFTWARE\MikeTheTech\VirtualDisplayDriver')) {
    throw 'Existing MttVDD configuration detected. Keep it intact and check its modes manually.'
}
# Index zero is preferred. Include a 2x mode for Windows builds that reject 360p.
$settings = @'
<?xml version="1.0" encoding="utf-8"?>
<vdd_settings>
  <monitors><count>1</count></monitors>
  <gpu><friendlyname>default</friendlyname></gpu>
  <resolutions>
    <resolution><width>960</width><height>360</height><refresh_rate>60</refresh_rate></resolution>
    <resolution><width>1920</width><height>720</height><refresh_rate>60</refresh_rate></resolution>
  </resolutions>
  <logging><logging>false</logging><debuglogging>false</debuglogging></logging>
  <colour><ColourFormat>RGB</ColourFormat></colour>
  <cursor><HardwareCursor>true</HardwareCursor><CursorMaxX>128</CursorMaxX><CursorMaxY>128</CursorMaxY></cursor>
</vdd_settings>
'@
& "$env:SystemRoot\System32\pnputil.exe" /add-driver (Join-Path $folder 'MttVDD.inf')
if ($LASTEXITCODE -ne 0) { throw "Driver staging failed: $LASTEXITCODE" }
New-Item -ItemType Directory -Path $dest | Out-Null
New-Item -ItemType File -Path (Join-Path $dest 'vdd_settings.xml') -Value $settings | Out-Null
Write-Output 'MttVDD staged for VK-Cool Lite. No permanent display added.'
