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

call "%~dp0Play-6GB.cmd" %*
exit /b %errorlevel%
