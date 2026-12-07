# Running on a card without mesh shaders (GTX 10xx)

Target machine: GTX 1060 6 GB, Ryzen 5 3600, 16 GB DDR4.

## What the card lacks (`victory caps`, 2026-12-06, driver 582.78)

```
adapter                NVIDIA GeForce GTX 1060 6GB (6031 MB)
shader model           6.8
mesh shaders           tier 0                                   MISSING
barycentrics           no                                       MISSING
wave lanes             32-32
resource binding       tier 3
typed UAV loads        yes
ROVs                   yes
64-bit typed atomics   yes
ray tracing            tier 10
variable rate shading  tier 0
```

Everything else the translator needs is there. Two things are missing:

- **Mesh shaders.** The title draws most of its world with mesh programs.
  `pipeline/host.rs` refuses each one ("the host GPU has no mesh shaders"),
  so a frame shows the sky, particles and lights but no ground, buildings or
  people.
- **`SV_Barycentrics`.** A pixel program that reads raw I/J
  (`Input::Barycentric`, `lower.rs` `barycentric`) sets `flags::BARYCENTRICS`,
  and the driver refuses that pipeline.

The ambient estimate that replaces the traced indirect light already exists
(`ambient.rs`, `VICTORY_AMBIENT=1.0` in the launcher). Nothing new is needed
there.

## Plan

### 1. Mesh program → compute program (translator)

Lane *n* of a translated mesh program writes only vertex *n* and primitive
*n* and reads no other lane's outputs (`mesh_prologue`, `emit_indices`). The
same lowering can therefore run as a compute program with the same group
size and the same LDS, with these changes:

| mesh op | compute variant |
|---|---|
| `setMeshOutputCounts` | dropped |
| `storeVertexOutput(id, row, col, v, n)` | `rawBufferStore` to `out[group][n].vertex[id][col]` |
| `storePrimitiveOutput(...)` | `rawBufferStore` to `out[group][n].prim[id][col]` |
| `emitIndices(n, a, b, c)` | `rawBufferStore` of the three indices (all 0 when culled) |
| primitives no lane exports | stored as culled by the prologue loop, as now |

`out` is a root UAV appended after the stage's own parameters. A root
constant gives the dword offset of this dispatch's slice. The record stride
is fixed per program (vertex dwords × max vertices + (3 + primitive dwords)
× max primitives), and the translator returns it with the program. The
program kind becomes `cs` (5) and the mesh state (tag 9) becomes the
thread-group size (tag 4).

### 2. Replay vertex program (translator)

This is a new, small generated program with no console code. It runs a
non-indexed draw of `groups × max_primitives × 3` vertices:

```
prim   = SV_VertexID / 3; corner = SV_VertexID % 3
group  = prim / max_primitives; p = prim % max_primitives
v      = indices[group][p][corner]
outputs = out[group][v].vertex[*]          (the mesh program's output signature)
prim outputs = out[group][p].prim[*]       (as nointerpolation outputs)
bary   = corner == 0 ? (1,0,0) : corner == 1 ? (0,1,0) : (0,0,1)
```

Because no vertex is shared between triangles, each corner's barycentrics
come out right, and per-primitive attributes are the same on all three
corners.

### 3. Barycentrics without `SV_Barycentrics` (translator)

When the host lacks barycentrics, `barycentric()` reads a regular input,
`VICTORY_BARY` (perspective `linear` or `noperspective`, as `interp_mode`
gives), instead of `SV_Barycentrics`. The replay program in step 2 writes it
for mesh pipelines. A vertex+pixel pipeline whose pixel program reads it
gets a geometry stage that adds it per corner. `rect.rs` already emits
geometry programs.

### 4. Pipelines and draws (`victory-gpu`)

- `pipeline/host.rs`: on a host without mesh shaders, a mesh pipeline
  becomes two pipelines: compute (step 1) and graphics (step 2 + the
  title's pixel program, same state).
- `draw.rs` `dispatch_mesh`: set the compute pipeline, root signature and
  the same root arguments (`SetComputeRoot*`); `Dispatch(x)`; UAV → SRV
  barrier; restore the graphics state; `DrawInstanced(x × maxp × 3)`.
- The output buffer: first a single buffer sized for the largest dispatch,
  with barriers around each use (correct but serialised). Then a ring with
  a barrier only when it wraps. Then culling in the compute pass into a
  compact index list drawn with `ExecuteIndirect`.

### 5. 16 GB RAM

A run's private memory reaches the whole of the RAM (14.8 GB seen, while
the README measures 40-46 GB on the reference machine), and Windows pages.
The launcher's `8gb` profile (`Play-6GB.cmd 8gb`) is the starting point.
Measure with `VICTORY_VRAM_STATS` and the F3 panel.

## What to expect

These steps are for correctness: they make the world appear on a pre-Turing
card. They do not make it fast. The reference machine (RX 7900 XTX,
i9-12900K) takes 50-75 ms a frame in the prologue. A GTX 1060 has roughly a
tenth of that card's throughput, the fallback adds a compute pass and
barriers per mesh draw, and 16 GB of RAM pages. A few frames a second is the
realistic aim.

## Status

- [x] `victory caps`: probe of the host's features.
- [x] Host facts: `set_host_mesh` / `set_host_barycentrics` (`emit/lower.rs`),
      set by `host.rs` from OPTIONS7 / OPTIONS3, forced with
      `VICTORY_MESH_FALLBACK=1` / `VICTORY_BARY_FALLBACK=1` (also for
      `victory translate`). They key the shader cache only when set.
- [x] Step 1: a mesh program is lowered as a compute program
      (`Shader::mesh_compute`); its exports and indices are stored to
      `u<SLOT_MESH_OUT>` (`mesh_store*` in `lower.rs`); `HostShader::mesh_fallback`
      carries the `MeshLayout`, kept by the shader cache.
- [x] Step 2: `emit/mesh_replay.rs` makes the replay vertex stage from the
      layout and the pixel program's input signature (plus clip/cull
      distances and layer/viewport index).
- [x] Step 3: without barycentrics, `Shader::finish` turns `SV_Barycentrics`
      inputs into `VICTORY_BARY` rows; the replay stage writes them.
- [x] Step 4: `pipeline/host.rs` makes the compute pipeline and the replay
      pipeline (`Form`, `MeshFallback`); `draw.rs` `mesh_fallback` runs
      dispatch, barrier, draw; `meshfb.rs` holds the records buffer
      (`VICTORY_MESH_BUFFER_MB`, default 768, 512 in `Play-GTX1060.cmd`).
- [x] Step 5: `Play-GTX1060.cmd`.
- [ ] Barycentrics for vertex + pixel pipelines (a geometry stage).
- [ ] Performance: culling and compaction in the compute pass, a ring
      instead of one buffer used a pair at a time, batches of mesh draws.

## Ideas taken from larp (iceboerg00/larp-amd)

larp does not support Pascal (its docs list GTX 10xx as unsupported). Two of
its pieces help here anyway:

- **Pipelines compiled before play.** larp's "Compiling pipelines N / 91224"
  screen compiles, at the menu, the pipelines that earlier runs recorded. It
  downloads nothing: compiled pipelines belong to one GPU and driver. Here the
  same is `VICTORY_PIPELINE_BOOK=1` (records them) plus `victory warm`
  (compiles them in child processes). `Play-GTX1060.cmd` turns the record on
  and, by default (`VICTORY_WARM=ingame`, i.e. `VICTORY_WARM_INGAME=all`),
  compiles every known pipeline from a thread of the running title while its
  title screen shows, the count on the picture ("PIPELINES n/total", in the
  numbers panel's header; `VICTORY_WARM_JOBS` processes, default a quarter of
  the cores). `VICTORY_WARM=used|all` does it before the start instead, `0` not.
- **NVIDIA shader heap.** The driver keeps compiled shader code in a 512 MiB
  heap by default; when it fills, the device is removed (`0x887A0005`).
  `victory nv-profile --mb 1024` (administrator prompt) sets driver setting
  `0x001ABC0F` for `victory.exe` (ported from larp / Darner, GPL-3.0-or-later).

- **Checked and not taken (yet).** larp ships a list of 1,981 early pipeline
  keys in the same key form (1,467 already in this machine's own list of 2,340:
  little to gain). Its built-in FSR 3/4 frame generation (`fsrfg.rs`, `ffx.rs`
  and the presenter in `dlssfg.rs`, ~3,000 lines plus AMD's runtime DLLs) would
  replace Lossless Scaling, but needs a base frame rate this card does not reach
  yet. Darner mouse and keyboard and the F7 first-person view are GPL-3.0 ports
  for later. Its DSP crackle switch does not apply: the convolutions are not
  computed here at all.

## Other GTX 10 forks (searched 07/12/2026)

- **Lanza17/VIctory-GTX1060-ES** ("Ultra Potato", GPL-3.0): a GTX 1060 6 GB
  from 313-500 ms to 85-109 ms of GPU a frame in the prison, mostly by
  leaving whole effect families out by name (`VICTORY_SKIP_NAMES`, the same
  container-name match as here) and by a 0.4 render scale at 720p. Taken:
  its name list (ray-traced shadow/reflection resolves that still run with
  every ray missing, mirrors, volumetric fog, SSR, bloom, decals, weathering,
  shadow maps unless `VICTORY_GTX_SHADOWS=1`), `VICTORY_CARD_AWAKE=0`,
  `VICTORY_CARD_WINDOWS_MB=768`, `VICTORY_MAX_ANISO=4`
  (`Play-GTX1060.cmd`; `VICTORY_GTX_CUTS=0` turns the list off). Also ported
  (07/12): one-page protection queries in write faults (`VICTORY_PAGE_ASK`,
  on), Windows-commit pressure with a band (`residency::commit_tight`: idle
  host lists 512 -> 32, freed copies not kept), placed textures forgotten when
  their memory is freed or unmapped, host copies of freed memory dropped
  (`VICTORY_FREED_COPIES=drop`), full barriers left out where nothing stored
  since the last (`VICTORY_SKIP_IDLE_SYNCS=2`), the engine patches for shadow
  and volumetric map sizes (`VICTORY_LOW_SHADOWS`, `VICTORY_LOW_VOLUMETRIC`)
  and its card-memory and streaming values. Depth of field and motion blur
  are not in our cut list: cutscenes broke without them.
- **Mikulovefirefly/VIctory-GTX1080Ti**: `VICTORY_CARD_AWAKE=0` required on
  Pascal; file-backed CPU mirrors and working-set trimming for 16 GB RAM.
- **notsoviktoer/VIctory-GTX10-MeshEmu**: a d3d12.dll proxy doing mesh
  emulation outside the emulator; 2-5 fps on a GTX 1070.

## CPU and RAM: what other low-end forks measured (07/12/2026)

On a Ryzen 5 3600 + 16 GB the wall in play is the CPU, not the card
(Scrappyoff/VIctory-LowEnd: ~370 ms of the title's own CPU time a frame plus
~420 ms of the layer's, over 6 cores). Ported:

- **Data patching** (Scrappyoff, `crates/victory-hle/src/modules/datapatch.rs`,
  `scripts/data-patch/`): the title's XML settings changed as DirectStorage
  inflates them; `gtx1060.txt` = fewer NPCs in full detail, draw distance
  x0.45-0.6, 2 sun shadow cascades, fewer NPC schedules (+1.7 to +3 fps there).
- **`VICTORY_TITLE_PRIORITY_MAX=0`** (caiocpl/victory-low-end): the title's
  spinning workers no longer run at "highest" (5-15 s freezes).
- `VICTORY_PIPELINE_WORKERS=4` on 16 GB (Nextena caps compilers there).
- `VICTORY_CARD_BUFFERS_MB=1024`: Impre-visible measured on a GTX 1660 6 GB that
  below 1024 the whole gain is lost (275 ms -> 100 ms a frame).

Not ported: larp itself (Bobby120120 measured larp v1.2.3 twice as fast as a
VIctory fork on a CPU-bound PC; it has no path for cards without mesh
shaders), FSR frame generation, Hydra's streaming pool size patch.

Outside the code, measured by those forks: RAM at its rated speed (XMP/DOCP
in the BIOS: +22 % on a Ryzen 5 3600, whose internal fabric runs at the RAM's
clock) and a fixed 24-32 GB page file on an SSD.
