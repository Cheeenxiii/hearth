# Inventory of visible moments

Every moment the user can see or hear, from power on to power off, with the template or layer it uses and the document that specifies it. A moment missing from this table is missing from the product.

| Moment | Template or layer | Specified in | Milestone |
|---|---|---|---|
| **Power and lifecycle** | | | |
| Power on to the first screen (firmware's picture or dark, then flat `bgBase`, then the boot scene) | Boot scene | [lifecycle.md](lifecycle.md#boot) | Foundation |
| Boot after an update, boot of the previous version after a failed update | Boot scene, notice | [lifecycle.md](lifecycle.md#boot) | Installable and updatable |
| First boot: language, controller, date and time, interface size, games | T4 Stage | [lifecycle.md](lifecycle.md#first-boot) | Developer mode and polish |
| Sleep (power key, menu, idle timer) and wake | Black, then the place that was there | [lifecycle.md](lifecycle.md#sleep-and-wake) | One game |
| Screen dimming and screen off when idle | Dimmed screen | [lifecycle.md](lifecycle.md#idle) | One game |
| Discs of a game | T6 Dialog | [experience.md](experience.md#change-disc) | Breadth and dual screen |
| Power menu (Sleep, Restart, Power off) | T6 Dialog | [lifecycle.md](lifecycle.md#power-menu) | One game |
| Power off and restart, with a game running | Boot scene, kept until the session stops | [lifecycle.md](lifecycle.md#power-off-and-restart) | One game |
| Forced power off (long press) | none | [lifecycle.md](lifecycle.md#power-off-and-restart) | One game |
| System update from USB: found, apply, ready, stopped | T4 Stage | [lifecycle.md](lifecycle.md#update) | Installable and updatable |
| Factory reset | T4 Stage, T6 Dialog | [lifecycle.md](lifecycle.md#factory-reset) | Installable and updatable |
| Installation to an internal disk | T4 Stage | [lifecycle.md](lifecycle.md#installation) | Installable and updatable |
| Shell restarted after a crash | none visible | [experience.md](experience.md#states-and-transitions) | One game |
| Unrecoverable shell failure (restart loop) | Failure screen (`hearth-recovery`) | [lifecycle.md](lifecycle.md#unrecoverable-failure) | Installable and updatable |
| No session can run | Flat `bgBase` and one English sentence (Plymouth) | [lifecycle.md](lifecycle.md#unrecoverable-failure) | Installable and updatable |
| **System feedback** | | | |
| Volume change and mute | Level indicator, quick access row | [feedback.md](feedback.md#volume-and-brightness) | One game |
| Brightness change | Level indicator, quick access row | [feedback.md](feedback.md#volume-and-brightness) | One game |
| Battery low, critical, charging started, charged | Notice | [feedback.md](feedback.md#battery) | One game |
| Controller connected, disconnected, low battery, player numbers | Notice | [feedback.md](feedback.md#controllers) | One game |
| No controller connected | No-controller layer over the current screen ([templates.md](templates.md#layers)) | [feedback.md](feedback.md#no-controller) | One game |
| Controller lost during a game | Notice, quick access and T6 Dialog | [feedback.md](feedback.md#controllers) | One game |
| First wireless controller, with no other input: found, paired, first press, failed | No-controller layer | [feedback.md](feedback.md#pairing-without-a-controller) | Network and wireless |
| Bluetooth pairing, forgetting a paired device | T3 List, T4 Stage, T6 Dialog | [feedback.md](feedback.md#bluetooth-pairing) | Network and wireless |
| Network lost, absent or joined by itself | None but the Wi-Fi icon | [feedback.md](feedback.md#network) | Network and wireless |
| Display connected or disconnected (mode applied with no dialog and no pause), display mode | Notice, quick access row | [feedback.md](feedback.md#displays) | Foundation; Breadth and dual screen |
| USB drive inserted or removed | Notice | [feedback.md](feedback.md#usb-drives) | Library and import |
| Storage almost full, full | Notice, T4 Stage | [feedback.md](feedback.md#storage) | Library and import |
| Game errors: crash, unreadable, display, start failure | Notice | [experience.md](experience.md#notices) | One game |
| Notice priority, queueing and while a game runs | Notice | [feedback.md](feedback.md#notice-rules) | One game |
| **Content and settings** | | | |
| Home (12 slots: games then empty slots; past 12 games, the Library tile), library, launch, quick access (volume, screen, brightness, picture, game, sleep, power) | T1, T2, T5 | [experience.md](experience.md) | One game; Library and import |
| Game options, sort and filter | T5 Panel | [content.md](content.md#game-options) | One game; Library and import |
| Game details | T3 List | [content.md](content.md#game-details) | Library and import |
| Buttons of a game, choice of a button | T9 Controller, T6 Dialog | [content.md](content.md#buttons-of-a-game) | Library and import |
| Favourites | T5 Panel action | [content.md](content.md#game-options) | Library and import |
| Profile button on Home | T1 | [experience.md](experience.md#home) | Profiles, keyboard and touch |
| Profiles: choose, add, edit, picture, remove; closing a game to change profile | T2 Grid, T3 List, T6 Dialog | [content.md](content.md#profiles) | Profiles, keyboard and touch |
| Who's playing? | T6 Dialog | [experience.md](experience.md#whos-playing) | Profiles, keyboard and touch |
| Add: the origins of games; the transfers | T4 Stage | [content.md](content.md#add) | Developer mode and polish |
| Import from USB: detect, choose, copy, done, rejected files | T4 Stage, notice | [content.md](content.md#import) | Library and import |
| Picture of a game taken, or not | Notice | [content.md](content.md#taking-a-picture), [feedback.md](feedback.md#pictures) | Album |
| Album: grid, selection, options, delete | T2 Grid, T5 Panel, T6 Dialog | [content.md](content.md#album) | Album |
| A picture on the whole screen | T12 Player | [content.md](content.md#a-picture) | Album |
| Copy of pictures to a USB drive: choice of the drive, progress, end | T6 Dialog, notice | [content.md](content.md#copy-to-a-usb-drive) | Album |
| Remove a game | T6 Dialog | [content.md](content.md#remove-a-game) | Library and import |
| Settings: every section and page | T3 List | [content.md](content.md#settings) | From One game to Developer mode and polish |
| Controller page, controller test, forget a device and button layout | T3 List, T6 Dialog | [content.md](content.md#controller-pages) | One game |
| Networks: Wi-Fi and wired connection, network list, a known network, forget | T3 List, T6 Dialog | [content.md](content.md#network) | Network and wireless |
| Airplane mode | T3 List, quick access row, status area icon | [content.md](content.md#airplane-mode) | Network and wireless |
| Joining a network: password or name, connecting, wrong password, failure | Text entry, T6 Dialog | [content.md](content.md#joining-a-network) | Network and wireless |
| Clock set by the network | None; the Date and Time rows greyed | [content.md](content.md#language-and-region) | Network and wireless |
| Change player order | T4 Stage | [content.md](content.md#change-player-order) | Library and import |
| Storage usage | T3 List | [content.md](content.md#storage) | Library and import |
| Drives for games: page of a drive, erase, forget | T3 List, T6 Dialog, notice | [content.md](content.md#games-drives), [feedback.md](feedback.md#drives-for-games) | Developer mode and polish |
| About and legal notices | T3 List | [content.md](content.md#about) | One game |
| Text entry: a name, a password | T8 | [keyboard.md](keyboard.md) | Profiles, keyboard and touch |
| Two-screen layouts and secondary outputs | T7, T5 | [multi-screen.md](multi-screen.md) | Breadth and dual screen |
| Sound of each moment | — | [design-system.md](design-system.md#sound) | One game |
