# Engines and game units

An engine is a program that runs a game; in v1 the only one is `hearth-emu`.
Each engine is described by `/usr/share/hearth/engines/<id>.toml`, where the
file stem is the engine id. The shell never names an engine in code.

```toml
systems = ["gba"]
exec = ["/usr/bin/hearth-emu", "--system", "{system}", "--save-dir", "{save_dir}", "{content}"]
```

| Key | Type | Meaning |
|---|---|---|
| `systems` | array of system ids | Systems the engine runs. Two manifests claiming the same system are an error: the shell refuses both. |
| `exec` | array of strings | Command line. An argument that is exactly a placeholder is replaced; any other argument is passed unchanged. |

| Placeholder | Value |
|---|---|
| `{content}` | Absolute path of the game file. |
| `{system}` | System id, from the table below. |
| `{save_dir}` | Absolute directory for the game's cartridge saves, created by the shell. |

Unknown keys and placeholders are errors: the shell refuses the manifest and
logs why. Every v1 engine implements [`org.hearth.Game1`](dbus/org.hearth.Game1.xml)
and reads controllers as described in [engine input](engine-input.md).

## System ids

| Id | System | Screens | Milestone |
|---|---|---|---|
| `gba` | Game Boy Advance | 1 | M1 |
| `nes` | NES | 1 | M3 |
| `snes` | Super NES | 1 | M3 |
| `md` | Mega Drive / Genesis | 1 | M3 |
| `ps1` | PlayStation | 1 | M4 |
| `nds` | Nintendo DS | 2 | M4 |
| `3ds` | Nintendo 3DS | 2 | M4 |

## Game ids

A game id is the SHA-256 of the content file, in lowercase hexadecimal. The
library (M3) keys games by it; in M1 the shell computes it when it lists a
folder.

## Exit statuses

| Status | Meaning |
|---|---|
| 0 | Normal exit (SIGTERM, save written). |
| 2 | Content unreadable or not recognized. |
| 4 | GPU or EGL initialization failed. |
| 6 | Wayland connection lost; save written. |

Any other status, or a signal, is a crash.

## Starting a game

1. The shell creates a Wayland security context (`wp_security_context_v1`)
   with sandbox engine `org.hearth`, app id the engine id, and instance id
   the unit name, listening on `$XDG_RUNTIME_DIR/hearth/<unit name>.wayland`.
   It keeps the context's `close_fd` open until the unit is inactive, then
   deletes the socket.
2. It calls `Manager.Subscribe`, then starts a transient user unit with
   `org.freedesktop.systemd1.Manager.StartTransientUnit`, named
   `hearth-game-<uuid>.service`, mode `fail`, and waits for `JobRemoved` of
   the returned job. Unit properties:
   - `ExecStart`: the manifest command, placeholders replaced;
   - `Type=exec`, `KillMode=mixed`, `TimeoutStopSec=5`, `Slice=hearth-games.slice`;
     the default `CollectMode=inactive`, so a failed unit stays loaded until the
     shell has read its status;
   - `RuntimeDirectory=<unit name>` for the control socket;
   - `Environment`: `WAYLAND_DISPLAY=<absolute path of the security context
     socket>`, `HEARTH_GAME=<game id>`, `HEARTH_ENGINE=<engine id>`;
   - the sandbox below.
3. The shell connects to `$XDG_RUNTIME_DIR/<unit name>/game.sock` when it
   appears.

The engine opens exactly one Wayland connection and never reconnects. On
disconnect (for example when the compositor restarts), it writes its save and
exits with status 6.

## Sandbox

A game unit reaches only what it needs. Target set, to be verified in M1 by a
VM test that a game process cannot open the compositor's main socket, the
session or system bus, the network, or another user file. Paths are absolute:
systemd does not expand specifiers such as `%t` in properties passed to
`StartTransientUnit`, so the shell substitutes `$XDG_RUNTIME_DIR` itself.

| Resource | Access |
|---|---|
| User namespace | `PrivateUsers=yes`, which user units need for the options below |
| `/usr` | read-only (`ProtectSystem=strict`) |
| Content file | read-only (`BindReadOnlyPaths=`) |
| `{save_dir}` | read-write (`BindPaths=`) |
| `$XDG_RUNTIME_DIR` | empty (`TemporaryFileSystem=`), with three entries bound in: the security context socket, `pipewire-0` and the unit's runtime directory |
| `/dev` | pseudo-devices (`PrivateDevices=yes`) plus `/dev/dri` and `/dev/input` (`BindPaths=`) |
| System bus | none (`InaccessiblePaths=/run/dbus`) |
| Network | none (`PrivateNetwork=yes`, `RestrictAddressFamilies=AF_UNIX`) |
| Home directory | none (`ProtectHome=tmpfs`) |

## After a shell restart

The unit is the only record of a running game. The shell lists units with
`ListUnitsByPatterns([], ["hearth-game-*.service"])` and keeps every one that
is not `inactive`. For each, it reads `HEARTH_GAME` and `HEARTH_ENGINE` from
the service's `Environment` property and its pause state from `FreezerState`,
and reconnects to its control socket. A failed unit gives its
`ExecMainStatus`/`ExecMainCode`, after which the shell calls `ResetFailedUnit`.
The compositor resends `game_mapped` and `foreground` on bind. A stopping
unit is waited for before a new game starts.
