# Data patches

Rules that change the title's own XML settings as it reads them from its archives
(`VICTORY_DATA_PATCH=<file>`, `crates/victory-hle/src/modules/datapatch.rs`). The files on
disk stay as they are. From Scrappyoff/VIctory-LowEnd (GPL-3.0), measured there on a
Ryzen 5 3600 + RTX 3060 + 16 GB; the game's own CPU work is the limit on such a PC, and
these give it less of it (fewer NPCs in full detail, shorter draw distances, fewer shadow
cascades).

`gtx1060.txt` is the default of `Play-GTX1060.cmd`; `VICTORY_DATA_PATCH=` (empty) turns
it off, or name another file. `VICTORY_DATA_DUMP=<folder>` writes out every settings file
the title loads, to find more knobs.
