@echo off
setlocal EnableExtensions EnableDelayedExpansion

if defined RSLIVE_REPO (
  set "REPO=%RSLIVE_REPO%"
) else if defined YT_CHAT_TUI_REPO (
  set "REPO=%YT_CHAT_TUI_REPO%"
) else (
  set "REPO=dtg-lucifer/yt-rschat"
)

set "BIN_NAME=rslive.exe"
if defined INSTALL_DIR (
  set "TARGET_DIR=%INSTALL_DIR%"
) else (
  set "TARGET_DIR=%LOCALAPPDATA%\Programs\rslive"
)

if defined RSLIVE_VERSION (
  set "VERSION=%RSLIVE_VERSION%"
) else if defined YT_CHAT_TUI_VERSION (
  set "VERSION=%YT_CHAT_TUI_VERSION%"
) else (
  set "VERSION=latest"
)

:parse_args
if "%~1"=="" goto after_args
if /i "%~1"=="-v" goto arg_version
if /i "%~1"=="--version" goto arg_version
if /i "%~1"=="-d" goto arg_dir
if /i "%~1"=="--dir" goto arg_dir
if /i "%~1"=="-h" goto show_help
if /i "%~1"=="--help" goto show_help
if /i "%~1"=="/?" goto show_help
echo Error: Unknown option "%~1" >&2
goto show_help_err

:arg_version
if "%~2"=="" (
  echo Error: %~1 requires an argument >&2
  exit /b 1
)
set "VERSION=%~2"
shift
shift
goto parse_args

:arg_dir
if "%~2"=="" (
  echo Error: %~1 requires an argument >&2
  exit /b 1
)
set "TARGET_DIR=%~2"
shift
shift
goto parse_args

:show_help
echo Install rslive from GitHub Releases (Windows x86_64).
echo.
echo Usage:
echo   install.bat [--version ^<tag^>] [--dir ^<install_dir^>]
echo.
echo Options:
echo   -v, --version ^<tag^>   Release tag to install (e.g. v1.2.0). Defaults to latest.
echo   -d, --dir ^<dir^>       Target directory added to User PATH. Defaults to %%LOCALAPPDATA%%\Programs\rslive.
echo   -h, --help            Show this help message.
echo.
echo Environment variables:
echo   RSLIVE_VERSION        Same as --version
echo   INSTALL_DIR           Same as --dir
echo   RSLIVE_REPO           GitHub repository (default: %REPO%)
exit /b 0

:show_help_err
call :show_help
exit /b 1

:after_args
where powershell.exe >nul 2>nul
if errorlevel 1 (
  echo Error: required command 'powershell.exe' not found in PATH. >&2
  exit /b 1
)

set "HAS_CURL=0"
where curl.exe >nul 2>nul
if not errorlevel 1 set "HAS_CURL=1"

set "ARCH=%PROCESSOR_ARCHITECTURE%"
if defined PROCESSOR_ARCHITEW6432 set "ARCH=%PROCESSOR_ARCHITEW6432%"
if /i not "%ARCH%"=="AMD64" if /i not "%ARCH%"=="ARM64" (
  echo Error: unsupported Windows architecture '%ARCH%' ^(supported: AMD64, ARM64 via x64 emulation^). >&2
  exit /b 1
)

if /i "%VERSION%"=="latest" (
  set "LATEST_URL=https://github.com/%REPO%/releases/latest"
  if "%HAS_CURL%"=="1" (
    for /f "delims=" %%U in ('curl.exe -fsSL -o NUL -w "%%{url_effective}" "!LATEST_URL!"') do set "EFFECTIVE_URL=%%U"
  ) else (
    for /f "delims=" %%U in ('powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; $req = [Net.HttpWebRequest]::Create($env:LATEST_URL); $req.AllowAutoRedirect = $true; $resp = $req.GetResponse(); $u = $resp.ResponseUri.AbsoluteUri; $resp.Close(); Write-Output $u"') do set "EFFECTIVE_URL=%%U"
  )
  if not defined EFFECTIVE_URL (
    echo Error: failed to query latest release from https://github.com/%REPO%/releases. >&2
    exit /b 1
  )
  echo "!EFFECTIVE_URL!" | findstr /C:"/releases/tag/" >nul
  if errorlevel 1 (
    echo Error: no published releases found at https://github.com/%REPO%/releases. >&2
    exit /b 1
  )
  for %%A in ("!EFFECTIVE_URL:/=" "!") do set "TAG=%%~A"
) else (
  if /i "%VERSION:~0,1%"=="v" (
    set "TAG=%VERSION%"
  ) else (
    set "TAG=v%VERSION%"
  )
)

set "ARCHIVE=rslive-%TAG%-windows-x86_64.zip"
set "BASE_URL=https://github.com/%REPO%/releases/download/%TAG%"
set "ARCHIVE_URL=%BASE_URL%/%ARCHIVE%"
set "CHECKSUM_URL=%BASE_URL%/SHA256SUMS.txt"

set "TMP_DIR=%TEMP%\rslive-install-%RANDOM%-%RANDOM%"
set "EXTRACT_DIR=%TMP_DIR%\extract"
mkdir "%EXTRACT_DIR%" >nul 2>nul
if errorlevel 1 (
  echo Error: failed to create temporary directory "%TMP_DIR%". >&2
  exit /b 1
)

echo Downloading rslive %TAG% (windows-x86_64)...
if "%HAS_CURL%"=="1" (
  curl.exe -fL --progress-bar "%ARCHIVE_URL%" -o "%TMP_DIR%\%ARCHIVE%"
) else (
  set "DL_URL=%ARCHIVE_URL%"
  set "DL_OUT=%TMP_DIR%\%ARCHIVE%"
  powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference='Stop'; [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; Invoke-WebRequest -UseBasicParsing -Uri $env:DL_URL -OutFile $env:DL_OUT"
)
if errorlevel 1 (
  echo Error: failed to download %ARCHIVE_URL%. >&2
  rmdir /s /q "%TMP_DIR%" >nul 2>nul
  exit /b 1
)

set "SUMS_OK=0"
if "%HAS_CURL%"=="1" (
  curl.exe -fsSL "%CHECKSUM_URL%" -o "%TMP_DIR%\SHA256SUMS.txt" >nul 2>nul
  if not errorlevel 1 set "SUMS_OK=1"
) else (
  set "DL_URL=%CHECKSUM_URL%"
  set "DL_OUT=%TMP_DIR%\SHA256SUMS.txt"
  powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference='Stop'; [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; Invoke-WebRequest -UseBasicParsing -Uri $env:DL_URL -OutFile $env:DL_OUT" >nul 2>nul
  if not errorlevel 1 set "SUMS_OK=1"
)
if "%SUMS_OK%"=="1" (
  set "SUMS_FILE=%TMP_DIR%\SHA256SUMS.txt"
  set "ARCHIVE_NAME=%ARCHIVE%"
  set "ARCHIVE_PATH=%TMP_DIR%\%ARCHIVE%"
  powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference='Stop'; $sums = Get-Content -Path $env:SUMS_FILE; $match = $sums | Where-Object { $_ -match ('[ *]' + [regex]::Escape($env:ARCHIVE_NAME) + '$') } | Select-Object -First 1; if ($match) { $expected = ($match -split '\s+')[0].ToLowerInvariant(); $actual = (Get-FileHash -Path $env:ARCHIVE_PATH -Algorithm SHA256).Hash.ToLowerInvariant(); if ($expected -ne $actual) { throw ('SHA-256 mismatch: expected ' + $expected + ', got ' + $actual) }; Write-Host 'Verified SHA-256 checksum.' }"
  if errorlevel 1 (
    rmdir /s /q "%TMP_DIR%" >nul 2>nul
    exit /b 1
  )
)

set "ARCHIVE_PATH=%TMP_DIR%\%ARCHIVE%"
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference='Stop'; Expand-Archive -LiteralPath $env:ARCHIVE_PATH -DestinationPath $env:EXTRACT_DIR -Force"
if errorlevel 1 (
  echo Error: failed to extract %ARCHIVE%. >&2
  rmdir /s /q "%TMP_DIR%" >nul 2>nul
  exit /b 1
)

set "SRC_BIN="
if exist "%EXTRACT_DIR%\rslive.exe" set "SRC_BIN=%EXTRACT_DIR%\rslive.exe"
if not defined SRC_BIN if exist "%EXTRACT_DIR%\yt-chat-tui.exe" set "SRC_BIN=%EXTRACT_DIR%\yt-chat-tui.exe"
if not defined SRC_BIN (
  echo Error: expected rslive.exe not found inside %ARCHIVE%. >&2
  rmdir /s /q "%TMP_DIR%" >nul 2>nul
  exit /b 1
)

if not exist "%TARGET_DIR%" mkdir "%TARGET_DIR%" >nul 2>nul
copy /Y "%SRC_BIN%" "%TARGET_DIR%\%BIN_NAME%" >nul
if errorlevel 1 (
  echo Error: failed to copy %BIN_NAME% to "%TARGET_DIR%". >&2
  rmdir /s /q "%TMP_DIR%" >nul 2>nul
  exit /b 1
)

rmdir /s /q "%TMP_DIR%" >nul 2>nul

set "PATH_STATUS=UNCHANGED"
for /f "delims=" %%S in ('powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference='Stop'; $target = $env:TARGET_DIR.TrimEnd('\'); $userPath = [Environment]::GetEnvironmentVariable('Path', 'User'); $parts = @(); if ($userPath) { $parts = $userPath -split ';' | Where-Object { $_ -ne '' } }; $exists = $parts | Where-Object { $_.TrimEnd('\') -ieq $target }; if (-not $exists) { $newPath = if ($userPath -and -not $userPath.EndsWith(';')) { $userPath + ';' + $target } elseif ($userPath) { $userPath + $target } else { $target }; [Environment]::SetEnvironmentVariable('Path', $newPath, 'User'); Write-Output 'UPDATED' } else { Write-Output 'ALREADY_IN_PATH' }"') do set "PATH_STATUS=%%S"

echo.
echo Installed rslive %TAG% to "%TARGET_DIR%\%BIN_NAME%"
"%TARGET_DIR%\%BIN_NAME%" --version

if /i "%PATH_STATUS%"=="UPDATED" (
  echo.
  echo Added "%TARGET_DIR%" to your User PATH.
  echo Open a new PowerShell window to run 'rslive', or refresh PATH in this session:
  echo   $env:Path = [Environment]::GetEnvironmentVariable^('Path','Machine'^) + ';' + [Environment]::GetEnvironmentVariable^('Path','User'^)
)

echo.
echo Next steps:
echo   - Read-only mode ^(no secret.json needed^):
echo       rslive --innertube --url "https://www.youtube.com/watch?v=VIDEO_ID"
echo.
echo   - Normal mode ^(OAuth / streamer tools^):
echo       Put your Google Cloud OAuth "secret.json" in one of these locations:
echo         1. %%APPDATA%%\rslive\secret.json          ^(recommended^)
echo         2. %%USERPROFILE%%\.config\rslive\secret.json
echo         3. %TARGET_DIR%\secret.json   ^(next to rslive.exe^)
echo         4. .\secret.json                           ^(current working directory^)
echo       On first launch, ".token.json" will be saved in the same folder as secret.json,
echo       and "config.json" defaults to %%APPDATA%%\rslive\config.json.

endlocal
exit /b 0
