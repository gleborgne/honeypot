@echo off
rem Builds and opens HoneyPot. Works on a double-click. Arguments go to the app.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\start.ps1" %*
if errorlevel 1 (
  pause
  exit /b 1
)
