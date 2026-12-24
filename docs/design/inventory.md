# Inventory of visible moments

Every moment the user can see or hear, from power on to power off, with the template or layer it uses and the document that specifies it. A moment missing from this table is missing from the product.

| Moment | Template or layer | Specified in | Milestone |
|---|---|---|---|
| **Power and lifecycle** | | | |
| Power on to the first screen (firmware's picture or dark, then flat `bgBase`, then the boot scene) | Boot scene | [lifecycle.md](lifecycle.md#boot) | M0 |
| Boot after an update, boot of the previous version after a failed update | Boot scene, notice | [lifecycle.md](lifecycle.md#boot) | M2 |
| First boot: language, controller, date and time, interface size, games | T4 Stage | [lifecycle.md](lifecycle.md#first-boot) | M8 |
| Sleep (power key, menu, idle timer) and wake | Black, then the place that was there | [lifecycle.md](lifecycle.md#sleep-and-wake) | M1 |
| Screen dimming and screen off when idle | Dimmed screen | [lifecycle.md](lifecycle.md#idle) | M1 |
| Discs of a game | T6 Dialog | [experience.md](experience.md#change-disc) | M6 |
| Power menu (Sleep, Restart, Power off) | T6 Dialog | [lifecycle.md](lifecycle.md#power-menu) | M1 |
| Power off and restart, with a game running | Boot scene, kept until the session stops | [lifecycle.md](lifecycle.md#power-off-and-restart) | M1 |
| Forced power off (long press) | none | [lifecycle.md](lifecycle.md#power-off-and-restart) | M1 |
| System update from USB: found, apply, ready, stopped | T4 Stage | [lifecycle.md](lifecycle.md#update) | M2 |
| Factory reset | T4 Stage, T6 Dialog | [lifecycle.md](lifecycle.md#factory-reset) | M2 |
| Installation to an internal disk | T4 Stage | [lifecycle.md](lifecycle.md#installation) | M2 |
| Shell restarted after a crash | none visible | [experience.md](experience.md#states-and-transitions) | M1 |
| Unrecoverable shell failure (restart loop) | Failure screen (`hearth-recovery`) | [lifecycle.md](lifecycle.md#unrecoverable-failure) | M2 |
| No session can run | Flat `bgBase` and one English sentence (Plymouth) | [lifecycle.md](lifecycle.md#unrecoverable-failure) | M2 |
| **System feedback** | | | |
| Volume change and mute | Level indicator, quick access row | [feedback.md](feedback.md#volume-and-brightness) | M1 |
| Brightness change | Level indicator, quick access row | [feedback.md](feedback.md#volume-and-brightness) | M1 |
| Battery low, critical, charging started, charged | Notice | [feedback.md](feedback.md#battery) | M1 |
| Controller connected, disconnected, low battery, player numbers | Notice | [feedback.md](feedback.md#controllers) | M1 |
| No controller connected | No-controller layer over the current screen ([templates.md](templates.md#layers)) | [feedback.md](feedback.md#no-controller) | M1 |
| Controller lost during a game | Notice, quick access and T6 Dialog | [feedback.md](feedback.md#controllers) | M1 |
| First wireless controller, with no other input: found, paired, first press, failed | No-controller layer | [feedback.md](feedback.md#pairing-without-a-controller) | M7 |
| Bluetooth pairing, forgetting a paired device | T3 List, T4 Stage, T6 Dialog | [feedback.md](feedback.md#bluetooth-pairing) | M7 |
| Network lost, absent or joined by itself | None but the Wi-Fi icon | [feedback.md](feedback.md#network) | M7 |
| Display connected or disconnected (mode applied with no dialog and no pause), display mode | Notice, quick access row | [feedback.md](feedback.md#displays) | M0, M6 |
| USB drive inserted or removed | Notice | [feedback.md](feedback.md#usb-drives) | M3 |
| Storage almost full, full | Notice, T4 Stage | [feedback.md](feedback.md#storage) | M3 |
| Game errors: crash, unreadable, display, start failure | Notice | [experience.md](experience.md#notices) | M1 |
| Notice priority, queueing and while a game runs | Notice | [feedback.md](feedback.md#notice-rules) | M1 |
| **Content and settings** | | | |
| Home (12 slots: games then empty slots; past 12 games, the Library tile), library, launch, quick access (volume, screen, brightness, game, sleep, power) | T1, T2, T5 | [experience.md](experience.md) | M1, M3 |
| Game options, sort and filter | T5 Panel | [content.md](content.md#game-options) | M1, M3 |
| Game details | T3 List | [content.md](content.md#game-details) | M3 |
| Buttons of a game, choice of a button | T9 Controller, T6 Dialog | [content.md](content.md#buttons-of-a-game) | M3 |
| Favourites | T5 Panel action | [content.md](content.md#game-options) | M3 |
| Profile button on Home | T1 | [experience.md](experience.md#home) | M5 |
| Profiles: choose, add, edit, picture, remove; closing a game to change profile | T2 Grid, T3 List, T6 Dialog | [content.md](content.md#profiles) | M5 |
| Who's playing? | T6 Dialog | [experience.md](experience.md#whos-playing) | M5 |
| Add: the origins of games; the transfers | T4 Stage | [content.md](content.md#add) | M8 |
| Import from USB: detect, choose, copy, done, rejected files | T4 Stage, notice | [content.md](content.md#import) | M3 |
| Remove a game | T6 Dialog | [content.md](content.md#remove-a-game) | M3 |
| Settings: every section and page | T3 List | [content.md](content.md#settings) | M1 to M8 |
| Controller page, controller test, forget a device and button layout | T3 List, T6 Dialog | [content.md](content.md#controller-pages) | M1 |
| Networks: Wi-Fi and wired connection, network list, a known network, forget | T3 List, T6 Dialog | [content.md](content.md#network) | M7 |
| Airplane mode | T3 List, quick access row, status area icon | [content.md](content.md#airplane-mode) | M7 |
| Joining a network: password or name, connecting, wrong password, failure | Text entry, T6 Dialog | [content.md](content.md#joining-a-network) | M7 |
| Clock set by the network | None; the Date and Time rows greyed | [content.md](content.md#language-and-region) | M7 |
| Change player order | T4 Stage | [content.md](content.md#change-player-order) | M3 |
| Storage usage | T3 List | [content.md](content.md#storage) | M3 |
| About and legal notices | T3 List | [content.md](content.md#about) | M1 |
| Text entry: a name, a password | T8 | [keyboard.md](keyboard.md) | M5 |
| Two-screen layouts and secondary outputs | T7, T5 | [multi-screen.md](multi-screen.md) | M6 |
| Sound of each moment | — | [design-system.md](design-system.md#sound) | M1 |
