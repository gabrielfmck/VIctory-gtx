@echo off
setlocal EnableExtensions DisableDelayedExpansion
rem VIctory LITE - GTX 10xx (Pascal) profile: GTX 1060 6 GB + Ryzen 5 3600 + 16 GB RAM.
rem Pascal cards have no mesh shaders and no SV_Barycentrics. The emulator detects
rem that and runs each mesh program as a compute pass plus a replay vertex stage,
rem and gives pixel programs their barycentrics from that stage (docs/pascal-fallback.md).
rem Sets only what differs from Play-6GB.cmd, then runs it; anything already set
rem in the environment wins. Check what the card offers with:
rem   target\release\victory.exe caps
rem First launch after an update: precompile the shaders again (the cache key changes):
rem   target\release\victory.exe shaders D:\dump

rem --- Ray tracing off: the ambient estimate (VICTORY_AMBIENT) stands in for it ---
rem The console's ray tests are plain compute code here (no DXR / RayQuery); with the
rem structure builder off and VICTORY_BVH_MISS=1 (from Play-4GB-VRAM.cmd) every ray
rem misses and takes the sky's light (CS_RayMiss).
if not defined VICTORY_BVH_BUILDER set "VICTORY_BVH_BUILDER=0"
rem A floor of ambient light in rooms no lamp reaches (shaded in creases), so shadows
rem indoors are not pitch black. 0 = off; try 0.1 to 0.25.
if not defined VICTORY_AMBIENT_FLOOR set "VICTORY_AMBIENT_FLOOR=0.15"

rem --- Mesh fallback: the buffer one mesh dispatch stores its vertices in ---
if not defined VICTORY_MESH_BUFFER_MB set "VICTORY_MESH_BUFFER_MB=512"

rem --- 16 GB RAM: smaller staging and pools, idle memory given back sooner ---
if not defined VICTORY_TEXTURE_STAGE_MB set "VICTORY_TEXTURE_STAGE_MB=128"
if not defined VICTORY_SNAPSHOT_POOL_MB set "VICTORY_SNAPSHOT_POOL_MB=64"
if not defined VICTORY_SEND_SPARE_MB set "VICTORY_SEND_SPARE_MB=16"
if not defined VICTORY_WINDOW_IDLE_MS set "VICTORY_WINDOW_IDLE_MS=1000"
if not defined VICTORY_LIBRARY_IDLE_MS set "VICTORY_LIBRARY_IDLE_MS=15000"

rem --- Frame generation (Lossless Scaling): cap a little under the FPS F3 shows ---
rem   set VICTORY_FPS_CAP=3   (0 = no cap)

rem --- Pipelines compiled before the game starts (as larp's "Compiling pipelines") ---
rem Every run writes down the pipelines the title creates and the ones it draws with
rem (VICTORY_PIPELINE_BOOK). Before the next start those are compiled here, in
rem processes of their own, so the driver's cache has them and the game does not
rem stall on them. Done once per driver or emulator update; later starts skip it.
rem   VICTORY_WARM=used (default): the ones earlier runs drew with
rem   VICTORY_WARM=all: every pipeline the title ever created (tens of thousands, long)
rem   VICTORY_WARM=0: skip
rem --- Run as victory-gtx.exe: the NVIDIA driver ships a profile of its own for any
rem "victory.exe" (another game), which refuses the shader heap setting. Under this
rem name `victory-gtx.exe nv-profile --mb 1024` (administrator prompt) applies. ---
if not defined VICTORY_EXE if exist "%~dp0target\release\victory.exe" (
  copy /y "%~dp0target\release\victory.exe" "%~dp0target\release\victory-gtx.exe" >nul
  set "VICTORY_EXE=%~dp0target\release\victory-gtx.exe"
)

rem   VICTORY_WARM=ingame (default): nothing before the start; during the title
rem   screen every known pipeline is compiled (the ones used before first), the
rem   count shown on the picture ("PIPELINES n/total"). Wait for "PIPELINES READY"
rem   before pressing A. VICTORY_WARM_JOBS sets the processes (default 3).
if not defined VICTORY_PIPELINE_BOOK set "VICTORY_PIPELINE_BOOK=1"
if not defined VICTORY_WARM set "VICTORY_WARM=ingame"
if /i "%VICTORY_WARM%"=="ingame" (
  if not defined VICTORY_WARM_INGAME set "VICTORY_WARM_INGAME=all"
  goto :warm_done
)
if not defined VICTORY_CACHE_DIR set "VICTORY_CACHE_DIR=%LOCALAPPDATA%\VIctory\cache-pareto"
set "warm_exe=%~dp0target\release\victory.exe"
if defined VICTORY_EXE set "warm_exe=%VICTORY_EXE%"
if /i "%VICTORY_WARM%"=="0" goto :warm_done
if not exist "%warm_exe%" goto :warm_done
if not exist "%VICTORY_CACHE_DIR%\pipelines\known-pipelines.bin" goto :warm_done
echo [VIctory GTX] Compiling the pipelines earlier runs used (VICTORY_WARM=%VICTORY_WARM%)...
if /i "%VICTORY_WARM%"=="all" (
  "%warm_exe%" warm
) else (
  "%warm_exe%" warm --used
)
:warm_done

call "%~dp0Play-6GB.cmd" %*
exit /b %errorlevel%
