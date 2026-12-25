# hearth-rcheevos

Safe bindings to [`rcheevos`](https://github.com/RetroAchievements/rcheevos), which evaluates achievements ([ADR 0090](../../docs/adr/0090-achievements.md)).

`rcheevos/` is release 12.5.0, unchanged. Left out: its tests, `rc_client`, the parts of `rapi` that edit lists, and the files of other build systems. `include/libretro.h` is the copy in its `test/`, which `rc_libretro.c` needs.
