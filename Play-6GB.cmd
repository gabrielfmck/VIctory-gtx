@echo off
setlocal EnableExtensions DisableDelayedExpansion
rem VIctory LITE - 6 GB VRAM / 6-core (12-thread) profile, e.g. GTX 1060 6 GB + Ryzen 5 3600 + 16 GB.
rem Sets only what differs from Play-4GB-VRAM.cmd, then runs it; anything already set in
rem the environment wins, as there. Starting points, not measured yet: compare with F3.
rem Usage: Play-6GB.cmd            (Lossless Scaling: set VICTORY_FPS_CAP=12 first)

rem --- 6 GB VRAM: larger textures (the pressure cap still steps them down at 90%) ---
if not defined VICTORY_TEXTURE_MAX_DIM set "VICTORY_TEXTURE_MAX_DIM=1024"
if not defined VICTORY_TEXTURE_MAX_DIM_AUX set "VICTORY_TEXTURE_MAX_DIM_AUX=512"

rem --- 6 cores / 12 threads: leave room for the thread that prepares submissions ---
rem Fewer pipeline workers, at the lowest priority, and fewer list threads.
if not defined VICTORY_PIPELINE_WORKERS set "VICTORY_PIPELINE_WORKERS=6"
if not defined VICTORY_PIPELINE_LOWEST set "VICTORY_PIPELINE_LOWEST=1"
if not defined VICTORY_THIN_THREADS set "VICTORY_THIN_THREADS=5"
rem Ryzen 3000 (two CCX): keep the frame's own threads on one L3 cache (0 = off).
if not defined VICTORY_SAME_CACHE set "VICTORY_SAME_CACHE=1"

rem --- The F3 panel costs time each frame: start hidden, F3 still shows it ---
if not defined VICTORY_PANEL set "VICTORY_PANEL=0"

call "%~dp0Play-4GB-VRAM.cmd" %*
exit /b %errorlevel%
