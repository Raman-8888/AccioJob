@echo off
setlocal enabledelayedexpansion

set "ROOT=%~dp0"
if "%ROOT:~-1%"=="\" set "ROOT=%ROOT:~0,-1%"

echo ==================================================
echo   Starting Twiggy Genie (Backend + MCP + Frontend)
echo ==================================================

set "BACKEND_DIR=%ROOT%\backend"
set "FRONTEND_DIR=%ROOT%\frontend"
set "DATA_DIR=%ROOT%\data"
set "TMP_DIR=%ROOT%\.tmp"
if not exist "%TMP_DIR%" mkdir "%TMP_DIR%"
set "TEMP=%TMP_DIR%"
set "TMP=%TMP_DIR%"

set "BACKEND_EXE=%BACKEND_DIR%\target\release\twiggy-genie-backend.exe"
if not exist "%BACKEND_EXE%" (
    set "BACKEND_EXE=%BACKEND_DIR%\target\debug\twiggy-genie-backend.exe"
)

if not exist "%BACKEND_EXE%" (
    echo [1/4] Building Rust backend...
    pushd "%BACKEND_DIR%"
    cargo build --bin twiggy-genie-backend
    if errorlevel 1 (
        echo Failed to build Rust backend. Ensure Rust and Visual Studio Build Tools are installed.
        popd
        pause
        exit /b 1
    )
    popd
    set "BACKEND_EXE=%BACKEND_DIR%\target\debug\twiggy-genie-backend.exe"
) else (
    echo [1/4] Found Rust backend binary: %BACKEND_EXE%
)

if not exist "%FRONTEND_DIR%\.env.local" (
    if exist "%FRONTEND_DIR%\.env.example" (
        echo [2/4] Creating frontend\.env.local from .env.example...
        copy /Y "%FRONTEND_DIR%\.env.example" "%FRONTEND_DIR%\.env.local" >nul
    )
) else (
    echo [2/4] Found frontend\.env.local
)

if not exist "%FRONTEND_DIR%\node_modules" (
    echo [3/4] Installing frontend dependencies...
    pushd "%FRONTEND_DIR%"
    call npm install
    if errorlevel 1 (
        echo Failed to install frontend dependencies.
        popd
        pause
        exit /b 1
    )
    popd
) else (
    echo [3/4] Found frontend\node_modules
)

echo [4/4] Launching Backend (port 8080) and Frontend (port 3000)...

if exist "%BACKEND_DIR%\.env" (
    for /f "usebackq eol=# tokens=1,* delims==" %%A in ("%BACKEND_DIR%\.env") do (
        if not "%%A"=="" set "%%A=%%B"
    )
)
set "PORT=8080"
set "DATABASE_PATH=%BACKEND_DIR%\twiggy_genie.db"

start "Twiggy Genie Backend (8080)" cmd /d /k "cd /d ""%BACKEND_DIR%"" && ""%BACKEND_EXE%"""

timeout /t 2 /nobreak >nul

start "Twiggy Genie Frontend (3000)" cmd /d /k "cd /d ""%FRONTEND_DIR%"" && npm run dev"

timeout /t 3 /nobreak >nul

echo.
echo   Backend / MCP : http://127.0.0.1:8080  (MCP at /mcp)
echo   Frontend UI   : http://127.0.0.1:3000
echo.
echo   Note: Add GROQ_API_KEY or GEMINI_API_KEY to frontend\.env.local for live LLM chat.
echo.

start "" "http://127.0.0.1:3000"
endlocal
