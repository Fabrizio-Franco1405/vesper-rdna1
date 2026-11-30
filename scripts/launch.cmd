@echo off
setlocal EnableExtensions
title Vesper - Windows x64 DX12 Runtime Launcher

rem Run as your normal Windows user (not Administrator) so GPU shader caches stay consistent.

rem Clear inherited VESPER_* settings except user path / diagnostic configuration variables
for /f "delims==" %%A in ('set VESPER_ 2^>nul') do (
    if /i not "%%A"=="VESPER_CONFIG" (
    if /i not "%%A"=="VESPER_GAME_DIR" (
    if /i not "%%A"=="VESPER_CACHE_DIR" (
    if /i not "%%A"=="VESPER_DATA_DIR" (
    if /i not "%%A"=="VESPER_FIDELITYFX_DIR" (
    if /i not "%%A"=="VESPER_PIX_MARKERS" (
    if /i not "%%A"=="VESPER_FRAME_CSV" (
    if /i not "%%A"=="VESPER_NO_TELEMETRY" (
        set "%%A="
    ))))))))
)

set "ROOT_DIR=%~dp0.."
for %%I in ("%ROOT_DIR%") do set "ROOT_DIR=%%~fI"

rem Portable auto-discovery of vesper.exe: target\release -> target\diag -> sibling
set "VESPER_EXE="
if exist "%ROOT_DIR%\target\release\vesper.exe" (
    set "VESPER_EXE=%ROOT_DIR%\target\release\vesper.exe"
) else if exist "%ROOT_DIR%\target\diag\vesper.exe" (
    set "VESPER_EXE=%ROOT_DIR%\target\diag\vesper.exe"
) else if exist "%~dp0vesper.exe" (
    set "VESPER_EXE=%~dp0vesper.exe"
) else if exist "%ROOT_DIR%\vesper.exe" (
    set "VESPER_EXE=%ROOT_DIR%\vesper.exe"
)

if not defined VESPER_EXE (
    echo ERROR: Could not locate vesper.exe in target\release, target\diag, or sibling directory.
    echo Build it first with: cargo build --release --locked --bin vesper
    pause
    exit /b 1
)

set "VESPER_DIR="
for %%I in ("%VESPER_EXE%") do set "VESPER_DIR=%%~dpI"
set "AGILITY_DLL=%VESPER_DIR%D3D12\D3D12Core.dll"
if not exist "%AGILITY_DLL%" set "AGILITY_DLL=%ROOT_DIR%\target\release\D3D12\D3D12Core.dll"
if not exist "%AGILITY_DLL%" (
    echo NOTE: Agility SDK D3D12Core.dll not found; falling back to inbox D3D12.
)

set "TELEMETRY_SCRIPT=%ROOT_DIR%\scripts\collect_telemetry.ps1"
set "TELEMETRY_ROOT=%ROOT_DIR%\telemetry"
set "LAST_EXE_FILE=%TELEMETRY_ROOT%\.last_title_exe.txt"

rem Parse CLI arguments (--no-telemetry and optional title executable path)
set "TITLE_EXE="
set "TELEMETRY=1"
if /i "%VESPER_NO_TELEMETRY%"=="1" set "TELEMETRY=0"

:parse_args
if "%~1"=="" goto :args_done
if /i "%~1"=="--no-telemetry" (
    set "TELEMETRY=0"
    shift
    goto :parse_args
)
if not defined TITLE_EXE set "TITLE_EXE=%~1"
shift
goto :parse_args
:args_done

if not defined TITLE_EXE (
    if exist "%LAST_EXE_FILE%" (
        for /f "usebackq delims=" %%E in ("%LAST_EXE_FILE%") do (
            if not defined TITLE_EXE set "TITLE_EXE=%%E"
        )
    )
)
if defined TITLE_EXE set "TITLE_EXE=%TITLE_EXE:"=%"
if defined TITLE_EXE if not exist "%TITLE_EXE%" set "TITLE_EXE="
if not defined TITLE_EXE (
    echo.
    echo Enter full path to your title executable ^(or drag-and-drop it onto scripts\launch.cmd^):
    set /p "TITLE_EXE=> "
)
if defined TITLE_EXE set "TITLE_EXE=%TITLE_EXE:"=%"
if not defined TITLE_EXE (
    echo ERROR: No title executable specified.
    echo Usage: scripts\launch.cmd "D:\path\to\title.exe" [--no-telemetry]
    pause
    exit /b 1
)
if not exist "%TITLE_EXE%" (
    echo ERROR: Missing title executable: %TITLE_EXE%
    echo Usage: scripts\launch.cmd "D:\path\to\title.exe" [--no-telemetry]
    pause
    exit /b 1
)

if not exist "%TELEMETRY_ROOT%" mkdir "%TELEMETRY_ROOT%"
> "%LAST_EXE_FILE%" (echo %TITLE_EXE%)

:menu
set "TELEM_BANNER=[OFF - Plain Play] (Press T to toggle ON)"
if "%TELEMETRY%"=="1" set "TELEM_BANNER=[ON - Preferred]  (Press T to toggle OFF for plain play)"

echo.
echo ============================================================================
echo   Vesper - Windows x64 DX12 Runtime Launcher
echo   Primary Focus: Native Xbox Series X 1440p (30 FPS target ^| No upscaling/frame-gen until native 30 FPS)
echo   Telemetry    : %TELEM_BANNER%
echo ============================================================================
echo   [1] Xbox Series X -- 1440p Native  (2560x1440, HW RT - Primary Focus / Reference) [Default]
echo   [2] Xbox Series X -- 1080p Native  (1920x1080, HW RT)
echo   [3] Xbox Series S -- 1440p Native  (2560x1440, Non-RT - Best-effort; focus is Series X)
echo   [4] Xbox Series S -- 1080p Native  (1920x1080, Non-RT - Best-effort; focus is Series X)
echo   [5] Warm Shaders ^& Pipelines      (Runs shaders + warm with Series X [1] env)
echo   [T] Toggle Telemetry ON / OFF
echo.
echo   TIP: Enable Windows Developer Mode on Win11 23H2 (auto on 24H2+) for ReBAR GPU Upload Heaps.
echo   HOTKEYS: ~ Vesper Menu  ^|  F3 Cycle HUD (Basic / Advanced / Off)  ^|  F2 Toggle Mouse Look
echo.
choice /C 12345T /N /T 8 /D 1 /M "Select option [1-5, T] (auto-starts [1] in 8s): "
set "CHOICE_LVL=%ERRORLEVEL%"
if "%CHOICE_LVL%"=="6" (
    if "%TELEMETRY%"=="1" (
        set "TELEMETRY=0"
    ) else (
        set "TELEMETRY=1"
    )
    goto :menu
)
set "MODE=%CHOICE_LVL%"

rem --- Core stability, threading, command lists, mesh launch & auto hardware preset ---
set "VESPER_PRESET=auto"
set "VESPER_FSR_4K="
set "VESPER_MESH_LAUNCH=1"
set "VESPER_ENHANCED_CLAMP=1"
set "VESPER_COALESCE_BARRIERS=1"
set "VESPER_DISPATCH_RUNS=1"
set "VESPER_INDIRECT_MERGE=0"
set "VESPER_INDIRECT_BATCH=2"
set "VESPER_INDIRECT_WINDOW=1"
set "VESPER_PARALLEL_LISTS=1"
set "VESPER_THIN_BAKE=1"
set "VESPER_TABLE_BATCH=1"
set "VESPER_REAPER=1"
set "VESPER_RELAY=2"
set "VESPER_RELAY_COPY=1"
set "VESPER_CARD_STEPS=2"
set "VESPER_PARALLEL_READBACK=1"
set "VESPER_MAP_THREADS=1"
set "VESPER_TITLE_PRIORITIES=0"
set "VESPER_GPU_KEEP_AWAKE=1"
set "VESPER_ASYNC_PRESENT=1"
set "VESPER_UPLOAD_AHEAD=1"
set "VESPER_UPLOAD_THREADS=2"
set "VESPER_UNDER_THREADS=2"
set "VESPER_VIEW_THREADS=4"
set "VESPER_UPLOAD_SKIP_CLEAN=1"
set "VESPER_D3D12_LOW_PRIORITY=0"
set "VESPER_SUBMIT_FRAMES=2"
set "VESPER_LIST_POOL_MAX=384"
set "VESPER_MERGE_LISTS=192"
set "VESPER_COPY_QUEUE=0"
set "VESPER_PIPELINE_WAIT_ONCE=1"
set "VESPER_PIPELINE_MESH_WAIT_MS=16"
set "VESPER_LIBRARY_STORE_LATER=1"
set "VESPER_PIPELINE_WORKERS=6"
set "VESPER_PIPELINE_LOWEST=1"
set "VESPER_LIST_THREADS=8"
set "VESPER_LANE_CORE=0"
set "VESPER_WORKER_SPIN=0"
set "VESPER_ASK_SPREAD=0"
set "VESPER_JOIN_PARTS=16"
set "VESPER_DSTORAGE_IO=direct"

rem --- Memory, ReBAR Staging, In-Place Hot Regions & Anti-Stutter Pacing ---
set "VESPER_RESIDENCY=1"
set "VESPER_PRESSURE_PHYSICAL=1"
set "VESPER_PRESSURE_FREE_MB=1536"
set "VESPER_WATCH_RESERVATION=0"
set "VESPER_WAIT_RESIDENT=textures"
set "VESPER_TEXTURE_NO_WAIT=1"
set "VESPER_TEXTURE_STAGE_MS=6"
set "VESPER_TEXTURE_STAGE_MB=64"
set "VESPER_EARLY_TEXTURES_MS=6"
set "VESPER_BAKE_TEXTURES_MS=48"
set "VESPER_TEXTURE_CATCHUP=1"
set "VESPER_TEXTURE_MAX=0"
set "VESPER_TEXTURE_ROOM_PERCENT=85"
set "VESPER_KEEP_FREED=0"
set "VESPER_DEFER_FREE_FRAMES=2"
set "VESPER_WINDOW_BUDGET_MB=1024"
set "VESPER_CARD_WINDOWS_MB=1536"
set "VESPER_WINDOW_PLAIN=1"
set "VESPER_MEMORY_CARD_MB=1792"
set "VESPER_BVH_MAX_MB=1536"
set "VESPER_REBAR_WINDOW_MB=0"
set "VESPER_REBAR_STAGING=1"
set "VESPER_REBAR_UPLOAD=0"
set "VESPER_WINDOW_KB=1024"
set "VESPER_WINDOW_TAILS=1"
set "VESPER_CARD_BUFFERS_MIN_KB=128"
set "VESPER_INPLACE=0"
set "VESPER_PORT_EXPAND=1"
set "VESPER_INPLACE_HOT=1"
set "VESPER_INPLACE_HOT_MB=512"

rem --- Renderer ports, GDKX WC GPU-only copyback & GPU detiling ---
set "VESPER_PORT_CONSTANTS=1"
set "VESPER_PORT_DESCRIPTORS=1"
set "VESPER_PORT_CBV=1"
set "VESPER_PORT_JOURNAL=1"
set "VESPER_PORT_RT=1"
set "VESPER_PORT_GUARD=1"
set "VESPER_GPU_ONLY_COPYBACK=2"
set "VESPER_CARD_COMPARE_EVERY=30"
set "VESPER_CARD_TOUCHED=1"
set "VESPER_CARD_REHASH_RUNS=1"
set "VESPER_JOIN_COPIES=1"
set "VESPER_FILL_FORWARD=1"
set "VESPER_COPY_AHEAD=1"
set "VESPER_FIND_BY_RANGE=1"
set "VESPER_STREAM_COPY=1"
set "VESPER_STREAM_REFRESH=1"
set "VESPER_GPU_DETILE=1"
set "VESPER_PARTIAL_DETILE=1"
set "VESPER_TEXBACK_FREE=1"

rem --- RDNA 4 shader optimization & console-faithful SDR visuals (zero destructive clamps) ---
set "VESPER_RDNA_WAVE32=2"
set "VESPER_LEGACY_MUL_PLAIN=0"
set "VESPER_NARROW_BARRIER=1"
set "VESPER_LDS_INIT_HOIST=1"
set "VESPER_FAST_RCP=1"
set "VESPER_SHADER_OPT=3007"
set "VESPER_RENDER_SCALE=1.0"
set "VESPER_BVH_INPUT_SKIP=0"
set "VESPER_BVH_NO_HIT=0"
set "VESPER_EXPOSURE_CLAMP=0"
set "VESPER_HDR_SCRUB=1"
set "VESPER_HDR_SCRUB_MAX=0"
set "VESPER_AMBIENT=0"
set "VESPER_AMBIENT_AIR=0"
set "VESPER_AMBIENT_SHADE=0,0"
set "VESPER_AMBIENT_REFLECT=0"
set "VESPER_AMBIENT_SETTLE=250,3,2.0"
set "VESPER_AMBIENT_FLOOR=0.0"

rem --- Vesper HUD + interactive ~ Control Center Menu + PC keyboard & mouse mapping ---
set "VESPER_PANEL=1"
set "VESPER_KBM_PC=1"
set "VESPER_METER_OCCLUDED=1"

if "%MODE%"=="1" (
    set "PROFILE=series-x-1440p-native"
    set "CONSOLE=series-x"
    set "VESPER_OUTPUT=2560x1440"
    set "VESPER_RENDER_SCALE=1.0"
    set "VESPER_BORDERLESS=1"
    set "VESPER_BVH_BUILDER=1"
    set "VESPER_HW_BVH=1"
    set "VESPER_BVH_NO_HIT=0"
    set "VESPER_MEMORY_CARD_MB=1792"
    set "VESPER_CARD_WINDOWS_MB=1536"
    set "VESPER_WINDOW_BUDGET_MB=1024"
) else if "%MODE%"=="2" (
    set "PROFILE=series-x-1080p-native"
    set "CONSOLE=series-x"
    set "VESPER_OUTPUT=1920x1080"
    set "VESPER_RENDER_SCALE=1.0"
    set "VESPER_BORDERLESS=1"
    set "VESPER_BVH_BUILDER=1"
    set "VESPER_HW_BVH=1"
    set "VESPER_BVH_NO_HIT=0"
    set "VESPER_MEMORY_CARD_MB=1792"
    set "VESPER_CARD_WINDOWS_MB=1536"
    set "VESPER_WINDOW_BUDGET_MB=1024"
) else if "%MODE%"=="3" (
    set "PROFILE=series-s-1440p-native"
    set "CONSOLE=series-s"
    set "VESPER_OUTPUT=2560x1440"
    set "VESPER_RENDER_SCALE=1.0"
    set "VESPER_BORDERLESS=1"
    set "VESPER_BVH_BUILDER=0"
    set "VESPER_HW_BVH=0"
    set "VESPER_BVH_NO_HIT=1"
    set "VESPER_AMBIENT=0.8"
    set "VESPER_AMBIENT_AIR=0.10"
    set "VESPER_AMBIENT_REFLECT=1.0"
    set "VESPER_AMBIENT_FLOOR=0.01"
    set "VESPER_MEMORY_CARD_MB=1280"
    set "VESPER_CARD_WINDOWS_MB=1024"
    set "VESPER_WINDOW_BUDGET_MB=768"
) else if "%MODE%"=="4" (
    set "PROFILE=series-s-1080p-native"
    set "CONSOLE=series-s"
    set "VESPER_OUTPUT=1920x1080"
    set "VESPER_RENDER_SCALE=1.0"
    set "VESPER_BORDERLESS=1"
    set "VESPER_BVH_BUILDER=0"
    set "VESPER_HW_BVH=0"
    set "VESPER_BVH_NO_HIT=1"
    set "VESPER_AMBIENT=0.8"
    set "VESPER_AMBIENT_AIR=0.10"
    set "VESPER_AMBIENT_REFLECT=1.0"
    set "VESPER_AMBIENT_FLOOR=0.01"
    set "VESPER_MEMORY_CARD_MB=1280"
    set "VESPER_CARD_WINDOWS_MB=1024"
    set "VESPER_WINDOW_BUDGET_MB=768"
) else if "%MODE%"=="5" (
    set "PROFILE=warm-series-x-1440p-native"
    set "CONSOLE=series-x"
    set "VESPER_OUTPUT=2560x1440"
    set "VESPER_RENDER_SCALE=1.0"
    set "VESPER_BORDERLESS=1"
    set "VESPER_BVH_BUILDER=1"
    set "VESPER_HW_BVH=1"
    set "VESPER_BVH_NO_HIT=0"
    set "VESPER_MEMORY_CARD_MB=1792"
    set "VESPER_CARD_WINDOWS_MB=1536"
    set "VESPER_WINDOW_BUDGET_MB=1024"
    goto :do_warmup
)

if /i "%CONSOLE%"=="series-s" (
    echo.
    echo NOTE: Series S profile is best-effort. Active development focus is Xbox Series X 1440p native.
)

set "RUN_DIR="
set "RUN_ID="
set "LOG_FILE="
if "%TELEMETRY%"=="1" (
    set "NO_COLOR=1"
    set "VESPER_D3D12_DRED=light"
    if exist "%TELEMETRY_SCRIPT%" (
        for /f "usebackq delims=" %%R in (`powershell -NoProfile -ExecutionPolicy Bypass -File "%TELEMETRY_SCRIPT%" -Init -RootDir "%ROOT_DIR%" -Profile "%PROFILE%" -Mode "%MODE%" -Console "%CONSOLE%" -Output "%VESPER_OUTPUT%" -HwBvh "%VESPER_HW_BVH%" -VesperExe "%VESPER_EXE%"`) do set "RUN_DIR=%%R"
    )
)
if defined RUN_DIR (
    for %%I in ("%RUN_DIR%") do set "RUN_ID=%%~nxI"
    set "LOG_FILE=%RUN_DIR%\drive_telemetry.log"
    set "VESPER_FRAME_CSV=%RUN_DIR%\drive_frames.csv"
    set VESPER_ > "%RUN_DIR%\env.txt" 2>nul
)

echo.
echo Launching %PROFILE% (--console %CONSOLE%, output %VESPER_OUTPUT%)...
pushd "%ROOT_DIR%"
if defined LOG_FILE (
    echo Telemetry  : ENABLED ^(auto-zips report on exit^)
    echo Run folder : %RUN_DIR%
    "%VESPER_EXE%" run "%TITLE_EXE%" --execute --console %CONSOLE% >"%LOG_FILE%" 2>&1
) else (
    echo Telemetry  : OFF ^(Plain Play^)
    "%VESPER_EXE%" run "%TITLE_EXE%" --execute --console %CONSOLE%
)
set "EXIT_CODE=%ERRORLEVEL%"
popd

if defined RUN_DIR (
    echo.
    if exist "%TELEMETRY_SCRIPT%" (
        powershell -NoProfile -ExecutionPolicy Bypass -File "%TELEMETRY_SCRIPT%" -Finalize -RootDir "%ROOT_DIR%" -RunDir "%RUN_DIR%" -ExitCode %EXIT_CODE%
    )
    echo Summary    : %RUN_DIR%\summary.txt
    echo Report ZIP : %TELEMETRY_ROOT%\vesper_report_%RUN_ID%.zip
    echo Share report in the pinned Telemetry issue: https://github.com/monte-alt/vesper/issues
    echo.
    pause
) else if not "%EXIT_CODE%"=="0" (
    echo.
    echo Runtime exited with code %EXIT_CODE%.
    pause
)
exit /b %EXIT_CODE%

:do_warmup
set "TITLE_DIR="
for %%I in ("%TITLE_EXE%") do set "TITLE_DIR=%%~dpI"
if not "%TITLE_DIR:~3%"=="" if "%TITLE_DIR:~-1%"=="\" set "TITLE_DIR=%TITLE_DIR:~0,-1%"

echo.
echo ============================================================================
echo   Warming Shaders ^& Pipelines (Series X [1] 1440p Native Env)
echo ============================================================================
echo   NOTE: Warmup only needs to be run once per Vesper build or env change.
echo.
pushd "%ROOT_DIR%"
echo [1/2] Translating shaders in title directory...
"%VESPER_EXE%" shaders "%TITLE_DIR%"
set "EXIT_CODE=%ERRORLEVEL%"
if "%EXIT_CODE%"=="0" (
    echo.
    echo [2/2] Pre-warming compiled pipelines...
    "%VESPER_EXE%" warm
    set "EXIT_CODE=%ERRORLEVEL%"
)
popd
echo.
if "%EXIT_CODE%"=="0" (
    echo Warmup complete. You only need to re-run this after a new build or env change.
) else (
    echo Warmup exited with code %EXIT_CODE%.
)
pause
exit /b %EXIT_CODE%
