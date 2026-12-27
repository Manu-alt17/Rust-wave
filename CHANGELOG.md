# Changelog

## v1.6.0-beta.7 — Mixed standby, battery on the sleep screen

- **Settings → Schermo → Modalità standby → Mista**: light sleep for 24 hours, then power off. Light sleep measured 4% of the battery in 18 hours on one device: instant wakes in everyday use, and a device left in a drawer does not run down. Power off stays the default.
- **The sleep screen shows the battery**, in the bottom right corner. In light sleep it is kept up to date with a partial refresh, without a flash: at every point lost on battery, every 5 points while charging, and when the cable goes in or out.
- **On the charger, standby is always a light sleep.** Plugging the cable into a device that was off used to switch it straight back off; now it goes into standby and shows the charge, on the same sleep image and without a flash. Once the cable is out, Mista starts its 24 hours over and the other modes take over after a minute. A device in use is not disturbed by the cable.
- **On a computer the serial port works in standby too**: a firmware can be loaded without waking the device first.
- **Updates are looked for only while charging, once an hour**, awake or in standby, over a saved Wi-Fi network. Nothing is installed by itself: a **NUOVO** label marks Opzioni in Home and Aggiorna in there, and stays across restarts until the update is installed. Home no longer jumps to the Update screen.
- **One SELECT installs a firmware update**; the previous firmware comes back by itself if the new one does not start. A bootloader still takes two.
- The small black square on the selected tile is gone: the thick border says it already.
- **Wi-Fi page, uploads hold on.** A pause of 5 seconds used to end an upload with "The device does not answer"; now the device waits about 25 seconds and the page tries up to three times. An upload cut halfway is refused instead of being saved as a whole book, and a file the phone cannot read (still in a cloud) says so. Failed uploads are noted in `System/UPLOAD.LOG`, without the file's name.
- **Choosing files from the phone's sign-in window goes on in the browser**: Android's window cannot choose files. On an iPhone the page says how to open Safari.
- **A Wi-Fi network from the router's WPS button**: Settings → Rete → **Tasto WPS del router**, also in the first steps. Press the button on the router within two minutes: the network is joined and saved, with no password to type and no phone. It needs a router with WPS on; one that uses WPA3 only does not offer it.
- The upload boxes no longer list formats: a book or audiobook of another format is refused with the reason, before it is sent.
- Fixed: after a light sleep, audio used before the standby stayed without its codec, whose power standby cuts, and the header kept the time and battery of the standby entry until something else redrew them.

## v1.6.0-beta.6 — Standby modes on trial

- **Settings → Schermo → Modalità standby**, to measure what each way of sleeping costs before choosing one: **Spegnimento** (the PMIC cuts the power, as before, and the default), **Sonno profondo** (the chip's deep sleep; only the centre key wakes it, because the Power key reaches the chip on GPIO38, outside the pins deep sleep can listen to) and **Sonno leggero** (the chip's light sleep, woken by the Power key through the PMIC interrupt line on GPIO38). Light sleep is not a restart: the device carries on where it was, and Back held at the wake cannot start the ROM download mode.
- Every wake after a standby writes `rustmix-wave=standby-drain` to the boot log and to `System/STANDBY.LOG`: mode, seconds asleep, battery millivolts and percentage before and after; for light sleep also the time actually asleep and how many times the chip woke, from the PMIC interrupt line (`irq-wakes`) and from a 30-second safety timer (`timer-wakes`). The timer lets a Power-key press be seen, up to 30 s late, should the interrupt line not wake the chip; a wake that is not the Power key goes back to sleep.
- Standby no longer arms the PMIC watchdog before powering off. It was meant to switch off a wake stuck in ROM download mode (Back held while Power wakes the board), and it never fired: the boot logs of 1.6.0-beta.4 and beta.5 show the configuration kept (`wdt-ctrl=0x34`, 16 s, all off) but the enable bit cleared (`wdt-enable=0x0A`), on normal wakes and on a stuck one alike. The PMIC clears it when it powers the board off. Every boot still clears it. The boot diagnostic that showed this is gone too.

## v1.6.0-beta.5 — The update installs again

- **Fixed: 1.6.0-beta.2, beta.3 and beta.4 crashed at every boot**, so after an update the device went back to 1.6.0-beta.1 by itself and the update seemed never to happen. Found with the serial log: the start of the home-server service asked for a 2.7 GB allocation. The cause is a bug in the Xtensa compiler: a function that realigns its stack (here because of a channel's 64-byte-aligned state) reads its arguments passed on the stack from the wrong place, and the device id arrived with a garbage length. The service now takes its settings as a single argument, which travels in a register. `scripts/check_stack_realign_args.py` checks a build for any other function with the same pattern: none.
- The diagnostics of beta.4 stay: a panic writes its message and place to `System/RESETS.LOG`, and an update's first boot writes its steps to `System/OTATRIAL.LOG` until it confirms itself.
- Updates download faster from this version on (Wi-Fi out of modem sleep while downloading). Installing this one is still slow: it is downloaded by the version already on the device.

## v1.6.0-beta.4 — Diagnosing the failed update

- On the device, 1.6.0-beta.2 and beta.3 crash on their first boot after the update, before confirming themselves: the bootloader then goes back to 1.6.0-beta.1, so the update seems not to happen. The crash message goes to the serial port only, and without a cable it is lost. This version is still affected, but leaves the trail on the card:
  - every panic writes its message, thread and source location to `System/RESETS.LOG` before the reset;
  - on the first boot after an update, each boot step is written to `System/OTATRIAL.LOG` the moment it happens, with a sign of life every 2 seconds, until the update confirms itself.
- Updates download faster: while one downloads, Wi-Fi is out of modem sleep and the CPU at its top clock, as for downloads from a server. The log notes the speed (`ota-install ... kbps=`). It helps from the next update on: an update is downloaded by the version already installed.

## v1.6.0-beta.3 — Standby waits for Back

- From v1.5.2: Power and Back pressed together put the device in standby and then left it stuck on the sleep screen. Back is GPIO0, a strapping pin of the ESP32-S3: held at the moment the board gets power, it starts the chip's ROM download mode instead of the firmware, and only holding Power for about 6 seconds got out of it. Standby now waits for Back to be released (at most 10 seconds) before cutting the power, and notes in `System/BOOTTIME.LOG` when it had to. Waking the device with Back held still starts download mode: that choice is made by the chip before any firmware runs, so wake it with Power alone.
- Diagnostic: the sleep path arms the PMIC watchdog before powering off, so that a wake ending in download mode switches itself off after 16 seconds; on the device it never does. Every boot now records in `System/BOOTTIME.LOG`, before disarming it, whether that watchdog is still enabled and configured (`wdt-enable=`, `wdt-ctrl=`, `armed=` on the `pmic-power-source` line), to tell whether the PMIC clears it while the board is off.

## v1.6.0-beta.2 — Download from the Wi-Fi page, covers, much faster

- **Faster downloads.** 1.6.0-beta.1 downloaded at about 50 KB/s (32 MB in ten minutes): Wi-Fi stayed in modem sleep, which answers the server only when the radio wakes, and every redraw of the progress stopped the network. Now, while a server is in use, Wi-Fi is fully awake and the CPU at its top clock; the download runs on its own worker while the screen redraws, writes the card in 32 KB blocks, and the TCP receive window is twice as wide. The speed shows on the device, on the page and in the log (`remote-download bytes= ms= kbps=`).
- **Wi-Fi page, new tab "Dal server"**: the server's libraries and folders as a grid of covers, with title, author, format, size and "on the device"; **search** in a library; a **details card** with the cover, description, author, narrator, year, genres, length and size; **Download to the device**, and a whole folder of MP3 as one audiobook. The device downloads straight from the server onto its card; the page follows the progress and speed and can cancel, and the device's Wi-Fi screen shows it too. One download at a time. Keys and sessions never reach the page: it asks the device for everything, covers included.
- **On the device**, Upload → Server lists covers in a grid like the Library, and SELECT on a book opens its details (cover, author, narrator, year, genres, format, size, length, description) before downloading. The **Server** tile appears only once a server is saved.
- **Cover in the Library at once**: an EPUB downloaded from a server that has its cover shows it in the Library without waiting for the book to be opened.
- Jellyfin lists now carry the cover, year, size and the people of each item (authors, then album artist; narrators); details come from `/Items?ids=` with `Overview` and `Genres`; covers from `/Items/{id}/Images/Primary`, resized by the server.
- The connection to a server is reused between requests (keep-alive), instead of a new TLS handshake for each list or cover.
- **Nothing half-downloaded survives a restart.** A download cut short by a reboot, a flat battery or a crash used to leave its `.part` file, and an audiobook of several tracks its folder with the tracks already in, listed as if whole. At boot the device now removes the `.part` files in `Books` and `Audiobooks`, and every folder of tracks still marked as being downloaded (`.download-incomplete`, taken away once the last track is in).
- A short press of PWR no longer puts the device in standby while a download runs, as the idle timeout already did not: standby is a reboot and would cut it short. A long press still turns the device off.

## v1.6.0-beta.1 — Books from a home server

Upload → **Server**: the device lists the books and audiobooks of a Jellyfin or Emby server and downloads them onto the card over Wi-Fi. The first of the planned sources; a NAS over WebDAV, Plex, Audiobookshelf and OPDS servers follow.

- **Upload** has a third tile, **Server**. With one server saved it opens at once; the book libraries come first, then folders, with author, format, size, "on the card" and "not supported" on each row, more rows loaded as the list scrolls. SELECT on a book asks to confirm and downloads it into `Books`, an MP3 into `Audiobooks`; a folder of MP3 tracks offers to download them all as one audiobook in a folder of `Audiobooks`. A bar shows the progress and BOOT cancels. Nothing is overwritten (`name (2).ext`), the free space is checked, and a download that fails or is cancelled leaves nothing half-written (each file is written as `.part` and renamed at the end). No standby while downloading. Only EPUB, TXT and MP3 are downloaded; other formats are listed as not supported.
- **Wi-Fi page, tab Server**: add, change and delete servers (up to 6) with an API key or a user and password, saved in `System/SERVERS.TXT`. Secrets never travel back to the page: a field left empty keeps the saved value. **Test** connects from the device and reports the libraries found, or a missing download permission, a refused login, an address that does not answer.
- **Certificates**: a server with a public certificate is checked against the usual authorities. A home server's own certificate shows its SHA-256 fingerprint on the page, and **Trust** pins it: from then on the device accepts only that certificate for that server, and refuses with a message if it changes. Plain `http://` is accepted only for addresses of the home network.
- **Jellyfin and Emby**: login with `AuthenticateByName` (the session is kept, and renewed once if the server drops it) or an API key; libraries of type Books; downloads through `/Items/{id}/Download`, which needs the user's "Allow media downloading".
- The Wi-Fi page also refuses the temporary and backup copies a save leaves for a moment (`WIFI.TMP`, `WIFI.BAK`, and the same for the other settings files), which hold the same secrets as the files.

## v1.5.1 — Audiobooks find their place again

A fix to v1.5.0, for every device that has it:

- v1.5.0 kept three files at the top of the card instead of in `System`: the audiobook positions (`AudiobooksPOS.TXT` instead of `System/AUDIOPOS.TXT`), and the sleep-screen time and wallpaper index (`WallpapersAT.TXT`, `WallpapersIDX.TXT` instead of `System/SLEEPAT.TXT`, `SLEEPIDX.TXT`). Renaming `RUSTMIX/AUDIO` to `Audiobooks` in the source had also renamed `RUSTMIX/AUDIOPOS.TXT`, and the same for the two `SLEEP` files. Since the move had put the old positions in `System/AUDIOPOS.TXT`, an updated device no longer found where each audiobook had stopped. The paths are right again, and at boot the misplaced files go back into `System` (`sd_layout::repair_misplaced_system_files`): the positions are merged, so both the titles listened to before the update and those after keep their place.

## v1.5.0 — Stable: the card in four folders, big books, a USB disk that lets go

The first stable release of the E-ink merge: everything in the v1.5.0 betas below, published as stable from `feature/ota-update`, which now holds the beta line. A card of an earlier firmware is moved to the new folders by itself on the first start. Since v1.5.0-beta.5:

microSD layout:

- The `RUSTMIX` folder is gone. The top of the card holds what people copy onto it and one folder for what the device manages itself: `Books`, `Audiobooks`, `Wallpapers` (the former `RUSTMIX/BOOKS`, `AUDIO`, `SLEEP`) and `System` (settings, reading positions, statistics, caches, the dictionary pack, with the same files and subfolders `RUSTMIX` had). On a new card the two read-me files are at the top, describing the four folders.
- A card of an older firmware moves by itself on the first start, before anything reads it (`src/sd_layout.rs`). Folders and files are renamed, not copied, so a full card takes the same short time and keeps its dates. The book paths saved by the Reader (`STATE`, `POSITS`, `RECENT`, `MARKS`, and their `.BAK`) are rewritten, and so are the book fingerprints in the statistics, which hash the path. The caches, keyed by path, are dropped and rebuilt as books open; `MENU.TXT` and the old read-me files are dropped.
- Nothing is overwritten. A file meeting one of the same name with the same contents takes its place, since it is the copy the reading positions know by its date; one with different contents is kept as `name (2)`. A folder of the E-ink firmware such as `books` or `audiobooks` becomes `Books` or `Audiobooks` (FAT takes them for the same folder, so the contents merge the same way). Whatever a power cut interrupts is finished on the next boot, and `RUSTMIX` goes once it is empty. On a real card that also had the E-ink firmware's `books`, holding the same five books: all moved, `RUSTMIX` removed, positions kept, in 1.4 s.
- The Wi-Fi page is rooted at the whole card. `System` and Windows' `System Volume Information` are hidden with the other system files, and `System` can be opened but never deleted, moved or renamed from the page; its `WIFI.TXT`, `CLOCK.TXT` and `DISPLAY.TXT` stay refused as before. The Network screen names the whole card as the page's folder.
- Scripts, examples and documents follow the new paths (`examples/sd-card/Books`, `Audiobooks`, `Wallpapers`, `System`).

Books:

- EPUBs over 16 MB open. The 16 MiB ceiling on the archive was a leftover of when books were read whole into memory; above 2 MB only the central directory and one member at a time are read, so the size of the file costs nothing. The limit is now the most a ZIP without ZIP64 can address (4 GB, as FAT32 too). What a damaged file could still make the device allocate is capped instead: the central directory at 1 MiB (4096 records with 200-byte names fit), refused with an error before anything is read. Checked on the device with a 17.8 MB EPUB: opened in 92 ms, and an image stored past the 16 MB mark read back intact.
- A book whose text does not fit in memory is refused with a message instead of aborting the firmware: the text grows by doubling, so the allocation is tried once more at the exact size before giving up.
- Library and sleep covers of EPUBs over 16 MB had been cached as placeholders; the cover caches are versioned again (`COVER_CACHE_FORMAT_VERSION` 6, the Wi-Fi page's `coverFingerprint` with it, full-screen covers 4), so every cover is made once more.

Settings and Files:

- **File** moved from Home into Settings (Opzioni), between **Lingua** and **Info**; BOOT from its top folder goes back to Settings. Home has five tiles.
- Settings keeps its tiles in one fixed order. The **Più usate** / **Altro** sections, which moved the last three opened to the top, are gone, with `RUSTMIX/MENU.TXT` that kept them.
- Files no longer deletes the files the device keeps its own state in: the `.TXT` files directly in `System` and in `System/READER` (Wi-Fi networks, clock, display, update channel, volume, reading positions, bookmarks...) and the statistics in `System/STATS`. Holding SELECT on one says why instead of asking to confirm, and the footer does not offer it. The Wi-Fi page already refused its own configuration files.

Connect to PC:

- **Cavo USB** in Upload starts disk mode with that SELECT; the second SELECT on the screen that followed is gone. **Collega al PC** in the first-run pages does the same.
- The device fell into automatic light sleep while a computer was using the disk: the guard that keeps it awake with a host attached (`CONFIG_USJ_NO_AUTO_LS_ON_CONNECTION`) watches the USB-Serial-JTAG side, which in disk mode no longer has the PHY, so it saw no host. Light sleep stops USB-OTG's clocks: the disk stopped answering between two requests, Windows Explorer crashed on a laptop, and the device no longer reacted to any key, only to the power key held down. Disk mode now holds the no-light-sleep, APB and CPU frequency locks until its restart (`components/usbdisk`), and no longer offers USB remote wakeup, which lets a laptop suspend an idle device. Checked on a desktop and on the laptop that crashed.
- Any key ends disk mode and restarts the device, BOOT included, and so does the power key. BOOT is safe here because its event arrives only once the key is up again, so GPIO0, a strapping pin, is no longer held at the restart. The screen says **Riavvio** at once.
- Building: esp-idf-sys does not rebuild the C components when only their sources change; after editing `components/usbdisk`, run `cargo clean -p esp-idf-sys --release` before the build, or the old code is linked.
- Without a readable card nothing is handed over: the screen says so and BOOT goes back. Before, the device stayed in the disk-mode loop, waiting for a key that would only restart it.
- What is still only in memory (the reading position, the open statistics session) is saved before the card goes to the computer, as before a restart.

Updates:

- The bootloader is offered from the newest release of the channel that carries one, not only from the newest release: v1.5.0-beta.3 to beta.5 came without it, so no device was offered the one published with beta.2 any more. Both channels read the 20 most recent releases (`RELEASE_LIST_LENGTH`, the beta channel's list was 5); a stable device only takes a stable release's bootloader, and asks for the list only when it is up to date and the latest release has none. Checked on the device against the live releases: the beta channel offers v1.5.0-beta.2's bootloader in 3 s, the stable channel finds none in 4 s.

## v1.5.0-beta.5 — A fixed wallpaper, statistics by period, the keys drawn

Hotspot (the device's own network, when no Wi-Fi is in reach):

- The hotspot's address is `4.3.2.1` instead of ESP-IDF's default `192.168.71.1`. The hotspot answers every DNS name with its own address so that a phone's connectivity check lands on the portal; Android, Samsung's One UI in particular, does not offer "Sign in to network" when that answer is a private address, and files the network under "no Internet". On a Samsung that showed nothing before, the notification now appears (the phone asks `connectivitycheck.gstatic.com`, then `GET /generate_204`). The DHCP server is stopped, given address, DNS and option 114, and started again whatever state it was in: ESP-IDF refuses a new address in the "never started" state too.
- DNS: a question for any record type other than `A` (`AAAA`, `HTTPS`, as iPhones ask for every name) gets "no data" (NOERROR, no answer) instead of NXDOMAIN, which said that the very name the `A` answer resolves does not exist.
- The redirect that answers a phone's check closes its connection (`Connection: close`) and answers HEAD too.
- The screen says what to do on the phone: before a phone joins, that the page opens by itself or a "Sign in to network" notification has to be tapped; once one has joined, **Telefono collegato** and, as a last resort, the address to type.
- `dns_captive_portal::DIAGNOSTIC_LOG` prints every DNS question and every probed address on the serial log, to see what a phone that does not open the portal asks for. Off, and a test fails while it is on.

Standby:

- **Schermata di standby** has a fourth choice, **Fissa**: always the same wallpaper, where there were only the rotation (in order or at random) and the book's cover. It is the image named in `RUSTMIX/SLEEPIDX.TXT`, the file that already remembered the last one shown, so with no choice made the wallpaper standby stopped on is the one that stays; one deleted from the card is replaced by the first in name order. `sleep_screen=fixed` in `DISPLAY.TXT`; older firmware does not know the value and starts with the default display settings.
- **Sfondo fisso**, a new row in Settings → Schermo, chooses it on the device. The wallpapers are shown one at a time over the whole panel, as standby will show them (their names, `SLEEP003.BMP`, say nothing): the rocker moves through them, SELECT keeps the one on screen and sets the sleep screen to **Fissa**, BOOT leaves without choosing. Each different wallpaper gets a fast global refresh, like an EPUB cover, so the previous one does not show through it. One file is read per step and nothing stays in memory once the screen is left.
- The Wi-Fi page sets the whole sleep screen, since that is where wallpapers are made and loaded: **In standby mostra** offers the same four choices as Settings → Schermo (one after the other, at random, always the same one, the book's cover), and under **Sfondi sul dispositivo** each wallpaper has **Usa come fisso**, the one kept being marked **Sfondo fisso**. `POST /api/sleep?mode=…[&name=…]` only records the request; the main loop, which owns the display settings, carries it out and saves `DISPLAY.TXT`. `/api/status` tells the page `sleep: {mode, fixed}`.
- With no wallpaper on the card, standby drew an empty frame: a border and a small rectangle, which said nothing about what belongs there. It now shows **Nessuno sfondo** and the four steps to add one from the phone (Power, Home → Carica → Wi-Fi, the QR code, **Sfondi** on the page), in the device's language and interface text size, and names the book's cover as the other choice, unless that is the one already chosen (`src/sleep_tutorial.rs`).

Statistics:

- The screen showed one fixed view, the last seven days, and its bars had no scale: the tallest filled the chart whether it stood for ten minutes or five hours. It now shows one period at a time, a week (Monday to Sunday) or a month: SELECT changes between **Settimana** and **Mese**, Up goes to the period before and Down back towards today, as far back as there is reading logged and a year at most. The footer names the rocker only while there is a period to go to.
- The chart has a time axis: a dotted line at the top of the scale and one half way up, each with its time on the left (`2h` and `1h`, `30m` and `15m`), the scale being the smallest round time the longest day fits under. A month has a bar per day, labelled every fifth day; a day still to come has no bar and today's column has a mark under the base line.
- The two cards are the period's total and its daily average (over the days gone by, for the current one); the streak moved to the line of today's time. The list of books is that of the period on show, as many rows as fit above the footer.
- The figures are read before the paint that follows the key. They used to be read on the loop's next turn, after the screen had been drawn: harmless while every view held the same data, but a change of period would have drawn the old one and stayed on it.
- `ReadingStatsSnapshot` carries `period: PeriodStats` in place of `week_seconds`, `month_seconds`, `last_7_days` and `books_this_month`; `compute_snapshot` takes the `StatsView` to compute. The logs on the card are unchanged.
- The line shown without a clock named the settings **Impostazioni**; they are **Opzioni**.

Wi-Fi page:

- Leaving the device's Wi-Fi screen closes the page, and people did not tie the page's "Non collegato" to that. The device now says it where it happens: the Wi-Fi screen has a line under its button (**Resta su questa schermata mentre usi la pagina: se esci, la pagina si scollega**), and Upload, when one comes back to it from a page that was working, reads **Pagina Wi-Fi chiusa** with how to get it back, until its selection moves. The page names the usual cause in its banner instead of asking to check, and notices within 5 seconds instead of 15.
- **Sfondi** no longer searches for pictures inside the page. The search ran on Wikimedia Commons, the only kind of source a page may query for free, and such collections hold photographs under a free licence, not what people look for as a wallpaper: for a series, a film or an anime (Evangelion, Naruto, La casa di carta) the results were merchandise, cosplay and convention photos, or an unrelated place of the same name. A picture is chosen from the phone or computer, pasted or dragged in, as before; **Cercala su Google** stays as a plain link that opens Google's picture search in another tab, hidden on the device's own hotspot.

Interface:

- No interface text is smaller than the body size (13, 15 or 17 px, by the text size chosen). The `Detail` role under it (11 to 13 px) was too small to read on the panel and is gone, with its three strikes: second lines of rows, book and file details, error details, the file preview, the statistics' day labels, the reader's footer labels and the hotspot's instructions are all in the body size now. The dictionary's definition no longer shrinks to fit (one of the length the dictionary produces fits as it is), and a footer hint too wide for its line loses whole actions from the end, the way back first, instead of shrinking: with the Large text size, on date and time and on the bookmarks list.
- Library: with the large text size the first screen showed "In lettura" with its row and then only the caption "Recenti", its row pushed to the next screen for six pixels, since the labels under the covers (**Nuovo**, **Completato**, the percentage) are in the body size too. The gap kept below a row is no longer asked of the screen under the last row shown, so both rows fit at every text size, and a section caption is never the last thing on a screen.
- The glyphs on the icon tiles (Home, Settings, Upload, the reader's options, the first-run language page) are drawn at the size they are stored. They were the 48 px strike of `embedded-iconoir` copied up to 64 px by 4/3, which made the same stroke 5 px thick in one place and 6 in another and gave curves uneven steps. `tools/icongen/gen_tile_icons.py` rasterises the same Iconoir drawings once, straight at 64 px with a 5 px stroke, into `src/app/widgets/tile_icons.rs` (19 glyphs, 9.7 KB). Tiles and titles stay where they were; the crate's 48 px strike is no longer built in.
- First steps, **I tasti**: the page was a list of five rows of text. It is now a drawing of the device held upright with its three keys where they are and named beside them (the rocker on the left edge near the top, with the two arrows of its travel; Power above BOOT on the right edge), and under it one table on one grid: a key per group between thin rules, its name in the first column, then a row per gesture with a small picture of the gesture and what it does (rocker: up or down, press, hold; Power: press, hold; BOOT: press). The rocker is drawn as what shows of it, half a wheel with a ridged rim, in the drawing and in the pictures alike; the keys' pictures mirror the rocker's, as the right edge does the left. Every line fits its row at every text size, and the drawing takes the room the table leaves (`src/app/widgets/keys_figure.rs`).

## v1.5.0-beta.4 — First start, and the Wi-Fi page rebuilt

First start:

- A microSD never used before gets its folders by itself (`RUSTMIX/BOOKS`, `AUDIO`, `SLEEP`, made on every boot when missing) and two "read me" files, `LEGGIMI.TXT` and `README.TXT`.
- On such a card the device opens on the first-run pages instead of an empty Home: the language first, in both languages with English under the cursor, then five numbered pages (the keys, Wi-Fi, date and time, how to add books, where to find the pages again). None is mandatory: the first row is what the page proposes, the last moves on without it, BOOT goes back a page. The pages show once; **Primi passi** (First steps), a new tile in Settings, opens them again.
- A card counts as new only when it was read twice without an error and holds neither settings nor books; anything that could not be read counts as used. How far the pages got is kept in `RUSTMIX/SETUP.TXT`, so a restart picks up from the same page. A card already in use gets `done=1` there on its first boot with this firmware.
- Choosing the language puts a short guide among the books as a first one to open, `Guida rapida.txt` or `Quick guide.txt`; a file already there is never replaced.
- With no card, or one that cannot be read, the device opens on a warning in both languages, with **Riavvia** and **Continua senza**, instead of an empty Home.
- Empty lists say what to do and SELECT does it: an empty Library or Audiobooks list opens Upload, and Home's Continue card reads **Aggiungi il primo libro** and opens Upload when the books folder holds nothing. A card that cannot be read is said in plain words instead of the system's error.

Wi-Fi page, rebuilt:

- One look for the whole page: a header that says whether the device still answers (**Collegato** / **Non collegato**) and how much space is free, five tabs (**Libri**, **Audiolibri**, **Sfondi**, **File**, **Wi-Fi**), messages in a line at the bottom that goes away by itself. On the device's own hotspot the page opens on Wi-Fi, since that is why one is there.
- **File** works like a file explorer. On a phone a tap opens a folder or previews a text or a picture, the three dots hold a row's actions (download, rename, move, delete), a long press starts a selection with a bar for download, move and delete. With a mouse there is a side panel, sortable columns, click to select, double click to open, right click for the menu, F2, Del, and a row can be dragged onto a folder; files dragged from the computer upload to the folder they are dropped on. Folders come first and carry the names people know (`BOOKS` shows as **Libri**), and the device's own files are hidden until asked for.
- Delete has **Annulla**: the row leaves the list at once and the file is deleted six seconds later, or on leaving the page. A folder is deleted with what it holds (`/api/delete?recursive=1`; the card's top folder is always refused).
- **Scarica** saves the file instead of opening it in the browser: the device now answers a download with the file's type and `Content-Disposition: attachment` under its own name (it sent neither, and the server's default is `text/html`).
- **Sfondi**: pictures are searched inside the page, on Wikimedia Commons (free pictures; Google's results cannot be shown inside another page, and stay one link away), or chosen from the phone, pasted, or dragged in. The picture is framed upright, as the device is held, dragged to position and zoomed with two fingers, the wheel or the slider; the page turns it into the panel's 800×480 when it saves. **Come si vedrà** shows the black and white result first. Brightness, contrast, the rotate buttons and the file name field are gone: tones are stretched by themselves and the file gets the first free `SLEEPnnn.BMP`. The images on the device are listed upright too.
- **Audiolibri**, new: one MP3 is one audiobook; several chosen together are asked for a title and go into a folder of that name. The list shows each title with its tracks and size.
- **Wi-Fi**: signal bars instead of dBm, the whole network name, a **Mostra** button for the password, and a line that says why nearby networks only show from the device's hotspot.
- The page keeps the session alive while it is open and in use (`/api/status?alive=1`), so framing a wallpaper for ten minutes no longer finds the portal closed; a page left open and forgotten still lets it close.
- The device's errors are worded for the user, and a file over 64 MB or a path over 128 bytes is refused before it is sent.
- English: the page follows the device's language (`lang` in `/api/status`).

Display:

- Moving the selection with the rocker no longer switches the panel's analog supply off and on at every step (update control `0xDC`/`0xFC` instead of `0xDF`/`0xFF`, as GxEPD2 does for this panel): a partial refresh takes about 370 ms instead of about 510 ms. The supply is switched off after 1.5 s without a key, and both image memories of the controller are then rewritten with the frame on screen, which is what keeps the next partial refresh from showing the previous screen under the new one.

Development:

- `scripts/flash-and-log.sh` flashes like `scripts/flash.sh` and keeps the serial monitor's output in `dist/monitor.log`; on Windows it first closes a monitor left open by an earlier run.
- `src/input_timing.rs` measures, key by key, the time from contact to the end of the refresh. Off by default (`ENABLED`), and a test fails while it is on.

## v1.5.0-beta.3 — One interface, and the functions it lacked

- Library and Home covers are stretched to fill their cell instead of centre-cropped, so the whole cover shows whatever its shape; thumbnails already on the card are rebuilt once. The full-screen sleep cover is still cropped.

One look for every screen:

- Lists, labels and footers come from shared widgets (`src/app/widgets/text.rs`, `list.rs`, `layout.rs`, `footer.rs`): rows are rounded like the Home tiles, with a thick border on the selected one and the value on the right; the content keeps the Home margins. Settings, Network, Update, Clock, Audio, Info, Files, Audiobooks, Statistics and the Reader's lists were all redrawn on them.
- Text is measured in pixels: what does not fit wraps or ends in "…", instead of running off the screen or over the value beside it. Long titles, network names, file names and error messages are covered.
- Every screen below Home has the same footer, `SELECT <action> · BOOT INDIETRO`, with the page (`2/3`) on the right for lists shown a page at a time.
- A layout audit (`src/app/ux_audit.rs`) renders every screen in both languages and the three text sizes with awkward data, and fails the tests on text off screen, in the footer or on other text.

Added:

- Saved networks: SELECT opens a menu on the network, to connect to it or forget it. If it cannot be joined, the Network screen says so and the device goes back to the saved networks by itself. **Riprova connessione** on the Network screen tries the saved networks again.
- The connected network is marked in the list from the live connection (it was only marked after a change made from the portal).
- Book actions (hold SELECT on a cover): **Segna come non letto** forgets the saved position, **Elimina libro** removes the file from the card after a second SELECT. The screen also shows the format, the size and how much was read.
- Bookmarks: the Reader lists the bookmarks of the open book only, with the chapter and page in words and the percentage; hold SELECT to delete one, there and in a Library book's list. A ribbon in the top right corner marks a page that has a bookmark.
- The table of contents opens on the chapter being read and marks it.
- Update: UP and DOWN move between the action and the channel; SELECT on the channel switches it and checks. Installing takes a second SELECT.
- Dictionary: choosing a line only picks where the word selection starts. Past the last word of a line it goes on to the first word of the next one, and before the first word back to the line above; it stops at the first and last word of the page.
- The Wi-Fi portal no longer asks for the six-digit code, and the Upload screen no longer shows one: the address (or the QR code) is enough. The portal is therefore open to anyone on the same network while the Upload screen is shown; it still closes on leaving the screen and after inactivity. Requests that change something are refused when they come from another site's page (`Origin` check), which the code used to cover.
- Reader options: **Vai a** jumps to a point of the book given as a percentage, in steps of 5%; an EPUB shows the chapter that point falls in.
- Audiobook player menu: **Tracce** lists the tracks and starts the chosen one from its beginning; **Timer di spegnimento** stops playback after 15, 30, 45 or 60 minutes, with the minutes left on the player. The menu and the track list take the whole screen.
- Update: the download shows a bar, the percentage and the megabytes received, redrawn every 10% (`Content-Length` of the download; without it, the megabytes alone).
- Power-key menu: **Riavvia** restarts the device after saving the reading and listening positions. Standby already cuts the power at the PMIC, so there is no separate power off.
- Info: **Ripristina impostazioni** puts the interface text size, standby, sleep screen, "most used" settings and update channel back to their first values after a second SELECT. Language, clock, Wi-Fi, books and reading preferences stay.
- Files: BOOT closes the preview or goes up one folder (the cursor lands on the folder just left) and leaves only from the top folder, so the "Back to Home" and "Parent folder" rows are gone. Hold SELECT on a file to delete it, after a confirming SELECT; folders are not deleted. `src/storage.rs` is no longer read-only.
- Date and time editor: fields in the order time zone, day, month, year, hour, minute; BOOT steps back one field and leaves only from the first.
- **Carica** (Upload) on Home opens a chooser instead of starting the Wi-Fi portal at once: two tiles, **Wi-Fi** (the portal, on the network or on the device's hotspot) and **Cavo USB** (Connect to PC), with what the selected one does written under them. Connect to PC moved there from Settings, which is left with seven tiles; both screens go back to the chooser. The portal opened from Network still goes back to Network.
- UP and DOWN act when the key goes down instead of when it is released, so lists and pages move at once; one press is still one step, and holding the key does not repeat.
- Deleting a book from its options also removes its cache files: the flattened EPUB text, the page index and anchors of the current reading layout, the thumbnail and the sleep cover.

Fixed:

- The Italian Settings screen is titled **Opzioni**, like the Home tile that opens it.
- The percent sign of the 12 px interface font was two smudges without the slash (hinting broke it): redrawn by hand, with an override in `tools/fontgen/gen_bitmap_fonts.py` so a regeneration keeps it.
- Texts in English on the Italian interface (opening a book, the dictionary's "word not found", the portal's last action, Wi-Fi states) and leftovers of removed features on Info, Clock and the Power-key menu.
- The Italian Update tile and header say **Aggiorna**; "Streak" is **Serie**.
- `scripts/validate_source_contract.sh` reads the sources as UTF-8 whatever the system's default encoding is: on Windows its last check stopped on the first accented letter, and with it `build-ota-image.sh`.
- The player's status and volume are no longer drawn under its menu; a dictionary text longer than the page is cut instead of running through the footer.

## v1.5.0-beta.2 — Bootloader updates over the air

- Bootloader update over the air: a release can carry the bootloader as `*-bootloader.img`, which `scripts/build-ota-image.sh` now writes next to the app image. When the firmware is up to date and the release's bootloader differs from the one in flash, Settings → Update offers it: it is downloaded and checked first (the SHA-256 GitHub publishes, the image's own appended hash, chip and size), then written on a second SELECT with the battery at 50% or the USB cable, staged in unused flash, read back and copied again if it differs; the device restarts into it. The ESP32-S3 has no backup bootloader, so a power cut during the write (under a second) still needs a USB reflash.
- Update shows the installed bootloader (ESP-IDF version and build date), to tell this project's from espflash's generic one.
- A small SHA-256 (`src/sha256.rs`), checked against the FIPS 180-4 vectors.

## v1.5.0-beta.1 — E-ink merge (`beta`)

Rustmix Wave v1.4.8 merged with the E-ink firmware, a C / ESP-IDF e-reader for the same board. Each item below is one commit or a few. The first version of the `beta` branch: a pre-release version, so beta devices are never offered a stable 1.4.x release, which would replace this firmware.

Removed:

- Weather, the SD Lua app runtime and native games, Magic Tokens, the Rustmix Remote BLE build, the Calendar, RTC alarms, the environment and motion sensors (tap page-turn included; both chips are put to sleep at boot), the standalone Dictionary app (the in-reader lookup stays), Voice Notes, the Unit Converter and the Tools category (Files moves to Home).
- Most fonts: the interface uses Inter, books Literata or Atkinson Hyperlegible, all with Latin-1 and Windows-1252 typography.
- The automatic OTA check; updates run only from Settings → Update.

Added:

- Audiobooks: MP3 files or folders of tracks from `RUSTMIX/AUDIO`, played by a dedicated audio engine thread through libhelix, with pause, 30 s skips, track changes, volume and saved positions.
- Connect to PC: the microSD as a USB disk (`components/usbdisk` over esp_tinyusb), with the USB PHY reset at every boot and any format of the card refused.
- Long file names on the microSD.
- The automatic standby timeout as a Display setting.
- Progressive JPEG covers, through a luma-only decoder (`src/jpeg_luma.rs`, ported from E-ink).
- The title written on placeholder covers.
- Italian and Europe/Rome by default.
- Update channel in Settings → Update, as on `feature/ota-update`: Stable follows the latest release, Beta the highest version among the five most recent releases, pre-releases included, with SemVer pre-release ordering. Kept in `RUSTMIX/UPDATE.TXT`; a beta firmware follows Beta until it is changed.

Fixed:

- Wi-Fi portal: protected files are checked by their resolved path, so `./WIFI.TXT`, `WIFI.TXT/` or `%2557IFI.TXT` no longer reach them.
- EPUB: no silent truncation of long spines, manifests or archives; nested NCX entries and the EPUB3 `toc` nav only; named entities decoded.
- Covers are centre-cropped instead of stretched, and JPEGs that would not fit in memory are refused instead of aborting.
- A PNG cover could run the decoder out of memory at every boot (the Home Continue card decodes it), so the device restarted endlessly: PNG frames are reserved fallibly, and a decode that crashed the device is not tried again.
- PNGs are read row by row and reduced while read, so a large one never sits in memory whole; transparency is drawn on white.
- Panel: waking from the idle sleep no longer flashes; the frame on the glass is reloaded silently.
- Reading statistics count days in local time.
- SD logs move to `.OLD` at 64 KB; release builds log warnings only, from the bootloader on; the app descriptor version follows `Cargo.toml`.
- The fallback-sleep log line no longer says `wake=select-only` when the PMIC watchdog will power the board off.

Faster:

- SD at 20 MHz again, and large reads into PSRAM through an internal buffer (2.3 times faster).
- SD reads that start mid-sector go up to the sector boundary first: the SD driver read them one sector per command (a 1.46 MB cover: 4.7 s, now 1.3 s).
- The library visible set, sleep-image checks, the kept `.EPX` handle, and no Wi-Fi scan with a single saved network.

## v1.4.9 — Portal Fix and Update Channels

- Wi-Fi portal: the protected configuration files (`WIFI.TXT` and the others) are refused by the path actually resolved, in the resolver every file endpoint goes through, instead of by the raw query value, so no other spelling of their names gets past the check.
- Software Update: choose the update channel with UP/DOWN. Stable keeps following the latest release; Beta takes the highest version among the five most recent releases, pre-releases included. Versions now compare with SemVer precedence (`1.5.0-beta.1` < `1.5.0-beta.2` < `1.5.0`). The channel is saved in `/RUSTMIX/UPDATE.TXT`.
- `docs/RELEASE.md` explains how to publish stable and beta OTA releases; `docs/USER_GUIDE.md` documents the Software Update screen.

## v1.4.x — PMIC Power-Off Shutdown

- Replace the Reader's two smallest Book Font Size options (`Small`, `Medium`) with two new larger tiers above the old `XLarge` ceiling; the size picker now reads `Little` / `Medium` / `Large` / `XLarge` on screen (internally still the `Large` / `XLarge` / `XXLarge` / `XXXLarge` variants and persisted markers, to keep old preference files loading correctly), with the internal `XLarge` tier (on-screen "Medium") as the new default. Adds matching generated bitmap strikes (Atkinson Hyperlegible Next Medium, DejaVu Serif, Literata Medium) and recalibrated `lines_per_page` pagination for both new sizes. Saved preference files from older firmware that still say `small` or `medium` load as the smallest tier instead of failing to parse.
- Replace MCU deep sleep with a real AXP2101 PMIC software power-off as the primary Power short-press shutdown path; real MCU deep sleep is now the automatic fallback if the PMIC power-off cannot be armed, and the pre-existing software-only sleep loop remains the last-resort fallback.
- Add `Axp2101::power_off`, `write_shutdown_marker`, and `take_shutdown_marker`, using an AXP2101 scratch register to flag a firmware-requested shutdown so the next boot can tell a PMIC Power-key wake apart from an ordinary power-on/reset.
- Add `BootCause::PmicPowerKeyOn` and `BootCause::is_sleep_resume()`; Reader auto-resume and other sleep-wake boot behavior now trigger identically for a PMIC wake and a real MCU deep-sleep GPIO wake.
- Add a post-boot guard that suppresses residual Power-key events in the first moments after boot, so the same press that turns the board back on can never immediately shut it back off.
- Finish the Power-key short-press/long-press swap (short press now shuts down, long press opens the display-maintenance menu) across code comments, logs, `scripts/validate_source_contract.sh`, and the documentation set below -- the runtime behavior had already changed; several docs and one validation assertion had not caught up.
- Update `README.md`, `docs/USER_GUIDE.md`, `docs/BOARD_CONTRACT.md`, `docs/KNOWN_ISSUES.md`, and `docs/PHYSICAL_SMOKE_TEST.md` for the new shutdown path.

## v1.0.0-r3 — Screenshot User Guide and Architecture Documentation

- Add `screenshots/` with the physically verified UI screenshot set.
- Add `docs/USER_GUIDE.md` with screen-by-screen navigation for Home, Reader, Productivity, Games, Tools, Settings, Wi-Fi transfer, and sleep-image mode.
- Expand `README.md` with sensor-driven utility coverage, motion-game behavior, and main-task worker-isolation policy.
- Expand `docs/ARCHITECTURE.md` with board-service ownership, the native QMI8658 motion-event pipeline, Lua/native game boundaries, runtime memory telemetry, and named worker stack budgets.
- Preserve firmware runtime behavior and the ELF-only release workflow.

## v1.0.0-r2 — Text Editor Layout Alignment

- Move the Voice Notes friendly-title editor onto the shared grid keyboard with BOOT-short NAV H / NAV V toggling.
- Give the Voice Notes title editor its own header, width-safe status strip, keyboard SAVE/CANCEL actions, and long-BOOT cancel/back behavior.
- Compact the Calendar personal-event editor status date and footer so NAV H / NAV V and instructions remain readable on e-paper.
- Preserve the ELF-only release flash workflow and all accepted runtime paths.

## v1.0.0-r1 — Release Flash Workflow Safety Repair

- Remove the unsafe raw-address `espflash write-bin ... 0x0` release instructions and the unverified `*-flash.bin` artifact.
- Publish the ESP-IDF ELF as the supported firmware release artifact.
- Add `scripts/flash-release.sh` to flash an existing release ELF through `espflash flash --chip esp32s3 --monitor`.
- Preserve the ordinary `./scripts/flash.sh monitor` development path.
- Defer any merged factory-image workflow until bootloader, partition-table, and application offsets are validated on physical hardware.

## v1.0.0 — First Stable Rustmix Wave Release

- Promote the physically accepted Rustmix Wave firmware baseline to the first stable release.
- Preserve Reader, Voice Notes, Dictionary, Calendar, Wi-Fi transfer, RTC alarms, weather, audio, sensors, sleep-image mode, Power-key maintenance menu, Lua apps, and motion games.
- Preserve short Power press for manual ghost-clearing maintenance and long Power press for sleep-image mode.

## v0.20.5 — Repository Cleanup, Consolidated Documentation, CI, and Release Binary Builder

- Remove extracted patch-overlay folders, generated archives, patch scripts, repair documents, milestone smoke-test documents, and cache artifacts from the source tree.
- Consolidate durable project documentation into `README.md`, `docs/ARCHITECTURE.md`, `docs/BOARD_CONTRACT.md`, `docs/SD_CARD_SETUP.md`, `docs/PHYSICAL_SMOKE_TEST.md`, `docs/KNOWN_ISSUES.md`, and `docs/RELEASE.md`.
- Replace the stale GitHub workflow with `.github/workflows/ci.yml`, which checks stable formatting, the cleaned source contract, shell syntax, and native-target host tests.
- Add `scripts/build-release-firmware.sh` to produce release artifacts. The later v1.0.0-r1 safety repair restricts supported distribution to the ELF-aware flashing path.
- Tighten `scripts/package-release.sh` so generated source archives exclude overlay directories and local artifacts.
- Preserve the physically accepted runtime: Reader, Voice Notes, Dictionary, Calendar, Power-key maintenance menu and long-press sleep, Wi-Fi transfer, alarms, weather, audio, sensors, Lua apps, and motion games.

## Accepted runtime baseline before cleanup

- v0.20.4: short Power press display-maintenance menu and long Power press sleep-image mode.
- v0.20.3: Calendar personal-event editor with U.S. holidays read-only and atomic `EVENTS.TMP -> EVENTS.TXT` persistence with `EVENTS.BAK` rollback.
- v0.20.1: Calendar U.S. events, month markers, daily agenda, and details.
- v0.20.0: native X4-pack Dictionary with exact, prefix, wildcard, and BOOT-short `NAV H` / `NAV V` keyboard navigation.
- v0.19.x: Voice Notes recording, gain, pause/resume, playback, metadata, titles, storage telemetry, delete confirmation, and LAN export.
- v0.18.x: explicit Wi-Fi transfer portal, bounded Lua app foundation, native game bridges, and IMU motion games.
- v0.17.x: bounded reflowable EPUB Reader foundation and TOC navigation.
- v0.16.x: TXT Reader persistence, bookmarks, preferences, FAT 8.3 runtime names, and Library bookmark alignment.
