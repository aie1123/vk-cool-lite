@echo off
setlocal
set "app=%~dp0src-tauri\target\release\vk-cool-lite.exe"
if not exist "%app%" set "app=%~dp0portable\vk-cool-lite.exe"
if not exist "%app%" (
  echo Build vk-cool-lite first. See VK03.md.
  pause
  exit /b 1
)
if /I "%~1"=="--live" (
  start "" "%app%" --vk03-live
) else (
  start "" "%app%" --vk03
)
