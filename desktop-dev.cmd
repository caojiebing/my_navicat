@echo off
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0.toolchain\local-build.ps1" npm run desktop:dev
if errorlevel 1 pause
