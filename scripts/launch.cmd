@echo off
setlocal EnableExtensions
title Vesper v0.9.0-rdna4-gpu-perf - Windows x64 DX12 Runtime Launcher

rem Run as your normal Windows user (not Administrator) so GPU shader caches stay consistent.

rem Clear inherited VESPER_* settings except path configuration variables
for /f "delims==" %%A in ('set VESPER_ 2^>nul') do (
    if /i not "%%A"=="VESPER_CONFIG" (
    if /i not "%%A"=="VESPER_GAME_DIR" (
    if /i not "%%A"=="VESPER_CACHE_DIR" (
    if /i not "%%A"=="VESPER_DATA_DIR" (
    if /i not "%%A"=="VESPER_FIDELITYFX_DIR" (
        set "%%A="
    )))))
)

set "ROOT_DIR=%~dp0.."
for %%I in ("%ROOT_DIR%") do set "ROOT_DIR=%%~fI"
set "VESPER_EXE=%ROOT_DIR%\target\release\vesper.exe"
set "AGILITY_DLL=%ROOT_DIR%\target\release\D3D12\D3D12Core.dll"
set "TELEMETRY_SCRIPT=%ROOT_DIR%\scripts\collect_telemetry.ps1"
set "TELEMETRY_ROOT=%ROOT_DIR%\telemetry"
set "LAST_EXE_FILE=%TELEMETRY_ROOT%\.last_title_exe.txt"

if not exist "%VESPER_EXE%" (
    echo ERROR: Missing %VESPER_EXE%
    echo Build it first with: cargo +1.98.1-x86_64-pc-windows-msvc build --release --locked --bin vesper
    pause
    exit /b 1
)
if not exist "%AGILITY_DLL%" (
    echo NOTE: Agility SDK D3D12Core.dll not found at %AGILITY_DLL%; falling back to inbox D3D12.
)

set "TITLE_EXE=%~1"
if "%TITLE_EXE%"=="" (
    if exist "%LAST_EXE_FILE%" (
        for /f "usebackq delims=" %%E in ("%LAST_EXE_FILE%") do (
            if not defined TITLE_EXE set "TITLE_EXE=%%E"
        )
    )
)
if not exist "%TITLE_EXE%" set "TITLE_EXE="
if "%TITLE_EXE%"=="" (
    echo.
    echo Enter full path to your title executable ^(or drag-and-drop it onto scripts\launch.cmd^):
    set /p "TITLE_EXE=> "
)
if defined TITLE_EXE set "TITLE_EXE=%TITLE_EXE:"=%"
if not exist "%TITLE_EXE%" (
    echo ERROR: Missing title executable: %TITLE_EXE%
    echo Usage: scripts\launch.cmd "D:\path\to\your\title.exe"
    pause
    exit /b 1
)
if not exist "%TELEMETRY_ROOT%" mkdir "%TELEMETRY_ROOT%"
> "%LAST_EXE_FILE%" (echo %TITLE_EXE%)

echo.
echo ============================================================================
echo   Vesper v0.9.0-rdna4-gpu-perf (RX 9070 XT / Console-Parity Dev Build)
echo   100%% Native Res + RDNA 4 HW BVH4 RT + Agility SDK 1.614.1 + ReBAR Staging
echo ============================================================================
echo   [1] 1440p Native + HW RT + Telemetry + DRED (auto-zips logs)   [Default]
echo   [2] 1080p Native + HW RT + Telemetry + DRED (auto-zips logs)
echo   [3] 1440p Native + HW RT (Normal Play - No Telemetry Log)
echo   [4] 1440p Native Series X - Non-RT Fast Mode + Telemetry
echo   [5] Series S Native (Lowest RAM) + Telemetry
echo   [6] 1080p Series X + FSR 4.1.2 Quality + Telemetry
echo.
echo   TIP: Enable Windows Developer Mode on Win11 23H2 (auto on 24H2+) for ReBAR GPU Upload Heaps.
echo   HOTKEYS: ~ Vesper Menu  ^|  F3 Cycle HUD (Basic / Advanced / Off)  ^|  F2 Toggle Mouse Look
echo.
choice /C 123456 /N /T 5 /D 1 /M "Select launch mode [1-6] (auto-starts [1] in 5s): "
set "MODE=%ERRORLEVEL%"

rem --- Core scheduling, command-list threading, enhanced barriers & RX 9070 XT tuning ---
set "VESPER_PRESET=rx9070xt"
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

rem Vesper HUD + interactive ~ Control Center Menu + PC keyboard & mouse mapping
set "VESPER_PANEL=1"
set "VESPER_KBM_PC=1"

set "DO_TELEMETRY="
set "RUN_DIR="
set "LOG_FILE="

if "%MODE%"=="1" (
    set "CONSOLE=series-x"
    set "VESPER_OUTPUT=2560x1440"
    set "VESPER_BORDERLESS=1"
    set "VESPER_BVH_BUILDER=1"
    set "VESPER_HW_BVH=1"
    set "VESPER_BVH_NO_HIT=0"
    set "NO_COLOR=1"
    set "VESPER_PIX_MARKERS=1"
    set "VESPER_D3D12_DRED=light"
    set "DO_TELEMETRY=1"
) else if "%MODE%"=="2" (
    set "CONSOLE=series-x"
    set "VESPER_OUTPUT=1920x1080"
    set "VESPER_BORDERLESS=1"
    set "VESPER_BVH_BUILDER=1"
    set "VESPER_HW_BVH=1"
    set "VESPER_BVH_NO_HIT=0"
    set "NO_COLOR=1"
    set "VESPER_PIX_MARKERS=1"
    set "VESPER_D3D12_DRED=light"
    set "DO_TELEMETRY=1"
) else if "%MODE%"=="3" (
    set "CONSOLE=series-x"
    set "VESPER_OUTPUT=2560x1440"
    set "VESPER_BORDERLESS=1"
    set "VESPER_BVH_BUILDER=1"
    set "VESPER_HW_BVH=1"
    set "VESPER_BVH_NO_HIT=0"
) else if "%MODE%"=="4" (
    set "CONSOLE=series-x"
    set "VESPER_OUTPUT=2560x1440"
    set "VESPER_BORDERLESS=1"
    set "VESPER_BVH_BUILDER=0"
    set "VESPER_HW_BVH=0"
    set "VESPER_BVH_NO_HIT=1"
    set "VESPER_AMBIENT=0.8"
    set "VESPER_AMBIENT_AIR=0.10"
    set "VESPER_AMBIENT_REFLECT=1.0"
    set "VESPER_AMBIENT_FLOOR=0.01"
    set "NO_COLOR=1"
    set "VESPER_PIX_MARKERS=1"
    set "VESPER_D3D12_DRED=light"
    set "DO_TELEMETRY=1"
) else if "%MODE%"=="5" (
    set "CONSOLE=series-s"
    set "VESPER_OUTPUT="
    set "VESPER_FSR_4K="
    set "VESPER_BORDERLESS=1"
    set "VESPER_BVH_BUILDER=0"
    set "VESPER_HW_BVH=0"
    set "VESPER_BVH_NO_HIT=1"
    set "VESPER_AMBIENT=0.8"
    set "VESPER_AMBIENT_AIR=0.10"
    set "VESPER_AMBIENT_REFLECT=1.0"
    set "VESPER_AMBIENT_FLOOR=0.01"
    set "NO_COLOR=1"
    set "VESPER_PIX_MARKERS=1"
    set "VESPER_D3D12_DRED=light"
    set "DO_TELEMETRY=1"
) else if "%MODE%"=="6" (
    set "CONSOLE=series-x"
    set "VESPER_OUTPUT=1920x1080"
    set "VESPER_FSR_4K=quality"
    set "VESPER_BORDERLESS=1"
    set "VESPER_BVH_BUILDER=0"
    set "VESPER_HW_BVH=0"
    set "VESPER_BVH_NO_HIT=1"
    set "VESPER_AMBIENT=0.8"
    set "VESPER_AMBIENT_AIR=0.10"
    set "VESPER_AMBIENT_REFLECT=1.0"
    set "VESPER_AMBIENT_FLOOR=0.01"
    set "NO_COLOR=1"
    set "VESPER_PIX_MARKERS=1"
    set "VESPER_D3D12_DRED=light"
    set "DO_TELEMETRY=1"
)

if defined DO_TELEMETRY (
    if exist "%TELEMETRY_SCRIPT%" (
        for /f "usebackq delims=" %%R in (`powershell -NoProfile -ExecutionPolicy Bypass -File "%TELEMETRY_SCRIPT%" -Init -RootDir "%ROOT_DIR%" -Mode "%MODE%" -Console "%CONSOLE%" -Output "%VESPER_OUTPUT%" -HwBvh "%VESPER_HW_BVH%"`) do set "RUN_DIR=%%R"
    )
)
if defined RUN_DIR (
    set "LOG_FILE=%RUN_DIR%\drive_telemetry.log"
    set "VESPER_FRAME_CSV=%RUN_DIR%\drive_frames.csv"
    set VESPER_ > "%RUN_DIR%\env.txt" 2>nul
)

echo.
echo Launching mode %MODE% (--console %CONSOLE%)...
pushd "%ROOT_DIR%"
if defined LOG_FILE (
    echo Telemetry  : ENABLED ^(auto-zips report on exit^)
    echo Run folder : %RUN_DIR%
    "%VESPER_EXE%" run "%TITLE_EXE%" --execute --console %CONSOLE% 2>"%LOG_FILE%"
) else (
    "%VESPER_EXE%" run "%TITLE_EXE%" --execute --console %CONSOLE%
)
set "EXIT_CODE=%ERRORLEVEL%"
popd

if defined RUN_DIR (
    echo.
    if exist "%TELEMETRY_SCRIPT%" (
        powershell -NoProfile -ExecutionPolicy Bypass -File "%TELEMETRY_SCRIPT%" -Finalize -RootDir "%ROOT_DIR%" -RunDir "%RUN_DIR%" -ExitCode %EXIT_CODE%
    ) else (
        echo Telemetry saved under: %RUN_DIR%
    )
    echo.
    pause
) else if not "%EXIT_CODE%"=="0" (
    echo.
    echo Runtime exited with code %EXIT_CODE%.
    pause
)
