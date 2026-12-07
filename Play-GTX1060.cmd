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
if not defined VICTORY_AMBIENT_FLOOR set "VICTORY_AMBIENT_FLOOR=0.25"

rem --- Mesh fallback: the buffer one mesh dispatch stores its vertices in ---
if not defined VICTORY_MESH_BUFFER_MB set "VICTORY_MESH_BUFFER_MB=256"

rem Where the card's time goes, by pipeline: set VICTORY_PASS_TIMES=1 (pass-times.txt).

rem --- Ultra Potato cuts (Lanza17/VIctory-GTX1060-ES, GPL-3.0, measured on a GTX 1060
rem 6 GB: 313-500 ms -> 85-109 ms of GPU a frame in the prison). Programs left out by
rem name (VICTORY_SKIP_NAMES: every variant whose container holds the name): the
rem ray-traced shadow and reflection resolves that still run with every ray missing,
rem mirrors, volumetric fog, screen-space reflections, bloom, projected decals,
rem weathering, clouds. (Not depth of field nor motion blur: cutscenes broke.) Never ShadowMasks, ScreenProbes, LocalLights.
rem   VICTORY_GTX_SHADOWS=1 keeps the shadow maps (slower, nicer)
rem   VICTORY_GTX_CUTS=0    turns all of this off (the full picture, as before)
if /i "%VICTORY_GTX_CUTS%"=="0" goto :cuts_done
if defined VICTORY_SKIP_NAMES goto :cuts_done
set "VICTORY_SKIP_NAMES=CS_RaytracingResolve,CS_RTShadowTrace,CS_RTDistantShadow,CS_GenerateShadowMasks_RaytracedCheckerboard,CS_SetRTShadowsIndirectArgs,MirrorReflection,PuddleDetect,TrailmapDeform,CS_CloudMap,CS_CloudDensityField,PS_LensDistortion,CS_ApplyAeroWakesToWindField,CS_TransmissionVolumetrics,CS_ResolveVolumetrics,CS_RayMiss_Volumetrics,CS_WorldSpaceFogVolumeClusters,CS_FogVolumeMixer,PS_FogBlur,CS_RayPrePass_Opaque_SSR,CS_RayPrePass_Alpha_SSR,CS_RayPrePass_Water_SSR,CS_ResolveScreenSpace_GBufferSSR,CS_BloomDownsampleKaris,PS_DownSampleBloomFilter,PS_UpSampleBloomFilterBlend,CS_ProjDecalClassify,CS_ProjDecalReduceClassification,CS_ProjDecalResolve,CS_ProjDecalCut,CS_ClassifyWeatheringTiles,CS_GenerateWeatheringIndirectArgs"
if not "%VICTORY_GTX_SHADOWS%"=="1" set "VICTORY_SKIP_NAMES=%VICTORY_SKIP_NAMES%,CascadeShadows,Cascade_Transform,ParaboloidShadows,PS_shadow_,VS_Cable_LocalShadow,PS_SmhLocalShadow,CS_RTShadowTrace32,CS_RaytraceShadows,CS_TraceShadowRays,CS_LaserLightShadowRaytracing,CS_DensityShadowMap"
:cuts_done

rem --- Pascal: the card is never kept busy on purpose (its compute queue stalls; the
rem GTX 10 forks all turn this off), and the title's geometry windows are moved from
rem PCIe into free card memory (Lanza17's 16 GB RAM value). ---
if not defined VICTORY_CARD_AWAKE set "VICTORY_CARD_AWAKE=0"
if not defined VICTORY_CARD_WINDOWS_MB set "VICTORY_CARD_WINDOWS_MB=768"
if not defined VICTORY_MAX_ANISO set "VICTORY_MAX_ANISO=4"
if not defined VICTORY_THIN_THREADS set "VICTORY_THIN_THREADS=6"
rem 16 GB RAM: host copies of memory the title frees go at once (ScarlettPort, via Lanza17)
if not defined VICTORY_FREED_COPIES set "VICTORY_FREED_COPIES=drop"

rem --- The rest of Lanza17's Ultra Potato (GTX 1060 6 GB + 16 GB) ---
rem Full shader-write barriers left out where nothing that stores to buffers ran since
rem the last one (fewer GPU drains between the ~5,000 small operations a frame).
if not defined VICTORY_SKIP_IDLE_SYNCS set "VICTORY_SKIP_IDLE_SYNCS=2"
rem The title's own shadow map tier (1024 px, with VICTORY_GTX_SHADOWS=1) and its
rem volumetric/reflection maps at 128 px (engine patches of build 1.0.2.1).
if not defined VICTORY_LOW_SHADOWS set "VICTORY_LOW_SHADOWS=2"
if not defined VICTORY_LOW_VOLUMETRIC set "VICTORY_LOW_VOLUMETRIC=1"
rem Card memory: smaller textures leave room for buffers and geometry windows in
rem GDDR5 instead of being read over PCIe.
if not defined VICTORY_TEXTURE_MAX_DIM set "VICTORY_TEXTURE_MAX_DIM=512"
if not defined VICTORY_TEXTURE_MAX_DIM_AUX set "VICTORY_TEXTURE_MAX_DIM_AUX=256"
if not defined VICTORY_CARD_BUFFERS_MB set "VICTORY_CARD_BUFFERS_MB=1024"
if not defined VICTORY_CARD_BUFFERS_MIN_KB set "VICTORY_CARD_BUFFERS_MIN_KB=256"
if not defined VICTORY_POOL_BLOCK_MB set "VICTORY_POOL_BLOCK_MB=16"
if not defined VICTORY_TARGET_SWEEP set "VICTORY_TARGET_SWEEP=1"
rem Texture streaming in small steps (no long stalls), no catch-up bursts.
if not defined VICTORY_TEXTURE_STAGE_MS set "VICTORY_TEXTURE_STAGE_MS=4"
if not defined VICTORY_EARLY_TEXTURES_MS set "VICTORY_EARLY_TEXTURES_MS=8"
if not defined VICTORY_TEXTURE_CATCHUP set "VICTORY_TEXTURE_CATCHUP=0"
if not defined VICTORY_LAND_SKIP set "VICTORY_LAND_SKIP=1"

rem --- CPU: the game's own code is the wall on a Ryzen 5 3600 + 16 GB (Scrappyoff measured
rem ~370 ms of the title's CPU time a frame there). Give it less work: its own settings
rem files changed as it reads them (fewer NPCs in full detail, draw distance x0.45-0.6,
rem 2 sun shadow cascades, fewer NPC schedules). scripts\data-patch\README.md;
rem set VICTORY_DATA_PATCH= (empty) to turn it off.
if not defined VICTORY_DATA_PATCH set "VICTORY_DATA_PATCH=%~dp0scripts\data-patch\gtx1060.txt"
rem The title's threads at "normal" at most (but the sound's): spinning workers at
rem "highest" left no processor for the threads they wait for (caiocpl: 5-15 s freezes).
if not defined VICTORY_TITLE_PRIORITY_MAX set "VICTORY_TITLE_PRIORITY_MAX=0"
rem Fewer pipeline compilers next to the game on 16 GB (they are warmed ahead anyway).
if not defined VICTORY_PIPELINE_WORKERS set "VICTORY_PIPELINE_WORKERS=4"

rem --- 16 GB RAM: smaller staging and pools, idle memory given back sooner ---
if not defined VICTORY_TEXTURE_STAGE_MB set "VICTORY_TEXTURE_STAGE_MB=32"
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
