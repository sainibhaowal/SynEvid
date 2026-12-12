@echo off
rem SynEvid desktop launcher (cmd).
rem Clears ELECTRON_RUN_AS_NODE inherited from parent shells/tools, which
rem makes `require('electron')` return the Node.js path instead of the
rem Electron binary (see apps\desktop-electron\scripts\start.js).
set "ELECTRON_RUN_AS_NODE="
setlocal
cd /d "%~dp0..\apps\desktop-electron"
node scripts\start.js %*
exit /b %ERRORLEVEL%
