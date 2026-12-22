# Rustmix Wave architecture

Rustmix Wave is a host-testable Rust library plus a narrow ESP-IDF firmware integration layer. New functionality stays module-based: domain rules out of `main.rs`, hardware handles in native owners, and small explicit state transitions exposed to the UI.

## Design rules

1. `src/main.rs` owns ESP-IDF integration, peripheral handles, the event loop, logging and cross-domain coordination.
2. `src/lib.rs` exports host-testable modules.
3. `src/app/state.rs` owns UI state transitions and routes requests to the firmware loop.
4. `src/app/screens/` renders screens without owning hardware, on the shared widgets of `src/app/widgets/`: text is measured, wrapped or cut in `text.rs`, rows and fields come from `list.rs`, margins from `layout.rs` and the key hints from `footer.rs`. The layout audit (`src/app/ux_audit.rs`, part of the host tests) renders every screen in both languages and the three text sizes and fails on text off screen or overlapping.
5. SD-backed features use bounded reads, FAT-safe names and `.TMP` / `.BAK` recovery where writes are allowed.
6. E-paper refreshes flow through the shared refresh coordinator rather than feature-specific panel writes.
7. Allocation failure aborts in Rust, so anything sized by a file (images, archives, text) checks its budget before allocating, or allocates through `try_reserve`.

## Runtime layers

```text
ESP-IDF event loop and native hardware ownership
  src/main.rs
        |
        +-- AppState requests and snapshots
        |     src/app/state.rs, src/app/router.rs
        |
        +-- Screen rendering
        |     src/app/screens/*, src/app/widgets/*, src/app/typography/*
        |
        +-- Domain modules
              reader.rs / epub.rs / dictionary.rs / reading_stats.rs
              cover_cache.rs / jpeg_luma.rs
              audiobook.rs / audio/*
              usb_disk.rs (components/usbdisk)
              wifi_transfer.rs / network*.rs / dns_captive_portal.rs / ota.rs
              power_key.rs / power_key_menu.rs / sleep_mode.rs / sleep_images.rs / sleep_cover.rs / sleep_tutorial.rs
              panel_refresh.rs / epaper.rs / storage.rs / sd_io.rs / sd_log.rs
```

## Board services

`src/board_services.rs` owns the protocol drivers on one Rust-owned I2C bus (`src/shared_i2c.rs`, an `Arc<Mutex>` so the audio engine thread can reach the codec). Each service initializes independently, so a missing chip cannot stop the e-paper shell from booting.

| Chip | Use |
| --- | --- |
| PCF85063 RTC | Local date and time, reading statistics when no network time is available |
| AXP2101 PMIC | Battery and charge state, Power-key interrupts, panel rail, power-off with a shutdown marker |
| ES8311 codec | Audiobook playback, audio diagnostics (owned by the audio engine, see below) |
| SHTC3, QMI8658 | Put to sleep at boot and not used: the environment and motion features were removed |

The UI consumes compact snapshots rather than I2C handles.

## Display and refresh ownership

The SSD1677 panel is native `800 × 480`. Screens render to a logical portrait `480 × 800` framebuffer through `src/orientation.rs`; only the Reader can turn to landscape.

`src/panel_refresh.rs` is the single refresh policy. Every frame is a full-screen partial refresh, except a global one (fast waveform) for:

- periodic ghost cleanup, every 50 partial refreshes;
- switching to or from a full-page image (a cover), or leaving a high-contrast page;
- the manual **Clear ghosting now** action, the sleep image, initial boot and safety fallbacks.

After a minute without input the panel controller goes into deep sleep with its rail off (`Epaper397::sleep`), which loses its RAM but not the image on the glass. The next key press re-initializes it and loads the frame still in the framebuffer back into both RAM planes without refreshing (`Epaper397::load_base_silent`), so the next frame is an ordinary partial refresh: no flash on the first page turn after a pause. The first partial after a controller reset reads the temperature sensor (`0x22 0xFF`); the partial counter carries on across the pause.

## Power key and standby

`src/power_key.rs` decodes the AXP2101 power-key interrupts:

```text
Power short press -> standby: sleep screen, then PMIC power-off or light sleep
Power long press  -> display maintenance menu (src/power_key_menu.rs)
Power press while off -> boot, restoring the route in use
```

Standby draws the sleep screen (`src/sleep_images.rs` for the BMPs in `Wallpapers`, `src/sleep_cover.rs` for the current book's cover, `src/sleep_tutorial.rs` for the steps to add a wallpaper when the card has none), with the battery figure over it (`src/sleep_badge.rs`), and saves state. On battery it then follows the Display setting (`StandbyMode`); a power-off writes a shutdown marker to the PMIC first. Should the power-off not happen, the MCU goes into deep sleep and SELECT wakes it; either way the next boot finds the marker and resumes. Automatic standby follows the idle time in the Display settings; it is held off while an audiobook plays or the microSD is connected to a PC.

A light sleep (`LightStandby` in `src/main.rs`) is not a reboot: the main loop goes on, asleep between its turns, woken by the PMIC interrupt line or every 30 seconds. At each wake it reads the battery and applies the rules of `src/standby.rs`, tested on the host: draw a new figure with a partial refresh, look for an update (external power only, hourly, with Wi-Fi up just for that), or switch off for good (`power_down`), 24 hours into the mixed mode or a minute after the cable is out in the modes that do not use light sleep on battery. On external power every standby is a light sleep. Light sleep switches the USB serial port off, so on external power the chip stays awake two seconds after each look, and for as long as a USB host answers (`stays_awake_for_usb`); a charger never does. The cable powers a switched-off board on by itself (`PWRON_STATUS` bit 2 after a shutdown marker): such a boot goes straight into standby. The power-off kept the sleep screen in `System/SLEEPSCR.BIN`; it is loaded back into the panel without a refresh, and only the battery figure is drawn.

Every other wake is a full boot, kept short: no PSRAM self-test, no check of the app image by the bootloader at power-on (see `sdkconfig.defaults`), warnings-only logs. Volume, positions and preferences are on the card and read back at boot.

GPIO0 BOOT is Back. It never wakes or restarts the board, being a strapping pin.

## Reader

`src/reader.rs` owns the library, per-book state, bookmarks, preferences and pagination. `src/epub.rs` is an isolated EPUB parser: it reads the ZIP central directory (up to 4096 entries), extracts stored or DEFLATE members, resolves `META-INF/container.xml`, parses the OPF manifest and spine (up to 2048 spine items, with an explicit error beyond), flattens XHTML to text with its entities, and builds the table of contents from the EPUB3 `toc` nav or the NCX, nested points included.

A parsed book's flattened text is written once to an `.EPX` cache file and read back in windows; the file read last stays open for the next page (`epub::release_kept_text_file` closes it before a rewrite or a library scan).

The in-reader dictionary lookup (`src/dictionary.rs`) reads the bounded Rustmix X4 prefix-shard pack from `System/APPS/DICT`.

`src/sd_layout.rs` names the card's folders (`Books`, `Audiobooks`, `Wallpapers`, `System`) and, right after the card is mounted and before anything reads it, moves a card of firmware up to 1.5.0-beta.5 out of its single `RUSTMIX` folder: renames rather than copies, never overwrites, rewrites the book paths the Reader saved and the book fingerprints of the statistics, and finishes on a later boot whatever a power cut interrupted.

```text
/sdcard/System/READER/
  STATE.TXT  POSITS.TXT  RECENT.TXT  MARKS.TXT  PREFS.TXT
/sdcard/System/READER/CACHE/
  <8HEX>.EPX .EPP .CCH   text, page index, TXT cache
  <8HEX>.THB .SLC .EPI   thumbnails, sleep covers, inline images
```

`src/reading_stats.rs` appends one line per reading session to a monthly log in `System/STATS` and aggregates days, weeks, months and streaks in the device's time zone. The Statistics screen asks it for one week or one month at a time (`StatsView`, kept in `AppState`); a period older than the logs the streak already reads costs one to three more log reads, done before the paint that follows the key.

## Images

`src/cover_cache.rs` turns covers and inline images into dithered 1-bpp bitmaps, cached on SD by a fingerprint of the book and the target size:

- baseline JPEG: `esp_new_jpeg`, with its downscale;
- progressive JPEG, or anything `esp_new_jpeg` rejects: `src/jpeg_luma.rs`, a luma-only decoder that keeps only the coefficients the output scale needs (about 2.2 MB for a 1165×1800 cover at half size, where a general decoder needs 6.3 MB), within a 4 MB budget;
- CMYK and RGB JPEGs: `jpeg-decoder`, refused beyond an estimated 2 MB;
- PNG: the `png` crate, read row by row and reduced while read, so a large image never exists at full size in memory; an interlaced PNG needs its whole frame, within an 8 MB budget.

Library and Home covers are stretched to the cell's shape, so the whole cover shows; only the full-screen sleep cover is centre-cropped. The Wi-Fi portal renders the thumbnails of uploaded books in the browser with the same fingerprint, so the device finds them ready.

## Audio engine

`src/audio/engine.rs` runs a dedicated thread (priority 6, core 1, 12 KiB stack) that owns the ES8311 codec, the NS4150B amplifier and the I2S channel. The main loop sends it commands and polls a compact state; the thread decodes MP3 with libhelix (`src/audio/mp3.rs`), recreating the I2S channel at each file's sample rate (MCLK = 256 × fs, so the codec's divider setup never changes). `src/audiobook.rs` scans `Audiobooks`, sorts tracks naturally and keeps positions in `System/AUDIOPOS.TXT`. Around standby the engine is suspended and positions saved.

## Connect to PC

`components/usbdisk` is a small C component over `esp_tinyusb` (mass-storage class), wrapped by `src/usb_disk.rs`. The ESP32-S3 has one USB PHY, shared between the serial / JTAG port and the USB disk, so:

- the mode starts only from the menu, never at boot;
- the firmware stops audio, closes the portal and unmounts the card before handing it over;
- it ends only with a restart, which also rereads the library;
- the PHY selection bits live in RTC registers that survive a restart: they are reset at every boot and before the restart, or the serial port would stay gone;
- esp_tinyusb formats the card when it cannot remount it after an eject: the link wraps `f_mkfs` (`-Wl,--wrap=f_mkfs`) so that any format is refused.

## Wi-Fi transfer and network

`src/wifi_transfer.rs` serves a portal rooted at the card's top folder, `/sdcard` (its `System` folder hidden, and never deleted or moved), started from Home → Upload and stopped after inactivity. No code is asked: the portal is open to the network it is on while the Upload screen is shown. Requests that change something are refused when their `Origin` names another site (`is_same_origin_request`), so a web page cannot make a browser on the network post to the device. Paths are decoded once and checked after resolution (`resolve_portal_path`), names must be FAT-safe, and replacements are written atomically. `WIFI.TXT`, `CLOCK.TXT` and `DISPLAY.TXT` are protected against download, upload, rename and delete.

Without a saved network the same screen opens a hotspot (`Configuration::Mixed`, AP + STA) with a QR code to join it; `src/dns_captive_portal.rs` answers every DNS query with the device's address so the phone opens the setup page by itself. Up to 8 networks are saved. With several saved networks the boot scans first and tries the ones in range; with one it connects straight away.

## Library from a server

`src/remote_library/` is Upload → Server. Everything but the transport is host-tested:

- `config.rs`: `System/SERVERS.TXT` (`ServersConfig`, `ServerConfig`, whose `Debug` hides secrets) and `url.rs`, the address rules (`http://` only on the home network);
- `jellyfin.rs`: the Jellyfin/Emby API behind a `Transport` trait (login, libraries, folders, tracks, download requests), with one retry after a 401 on an expired session;
- `mod.rs`: `download_files`, which writes every file to `<name>.part` first, checks the free space, and on any failure or cancel removes what it wrote; `destination.rs`, the names on the card (`name (2).ext`, never overwriting);
- `runner.rs`: the operations on a server (servers, libraries, folders, search, details, cover, download) and the saved sessions; `portal.rs`, the JSON of the Wi-Fi page's Servers and From a server tabs (never a secret);
- `service.rs`: `RemoteService`, started from one `ServiceSetup` reference (see below), two PSRAM-stack workers shared by the device and the Wi-Fi page. `remote-browse` answers lists, search, details and covers in order, keeping one keep-alive connection per server; `remote-download` runs one download at a time, publishes `DownloadStatus` (phase, file, bytes, KB/s) and stops at `cancel_download`. After an EPUB it stores the server's cover as the Library thumbnail (`CoverCache::store_thumbnail_from_image`);
- `espidf.rs`: `EspTransport` over `EspHttpConnection`, reusing its connection for the same server. The certificate pin is per thread, since the two workers may talk to different servers at once. Public certificates go through the CA bundle; a trusted one is pinned by our own `crt_bundle_attach` callback, which accepts only the certificate whose SHA-256 is saved. A failed handshake is probed once more to read the fingerprint the page offers to trust.

The screen state is `app::remote::RemoteUiState`. The main loop sends its requests to the service and polls the answer each turn, so the screen never blocks; covers are asked one at a time for the cells on screen and kept in a small LRU. While the server is in use `RemotePowerGuard` (main.rs) turns Wi-Fi modem sleep off and, during a download, holds the CPU at its top clock: with modem sleep the radio answered only on its wake-ups and downloads stayed near 50 KB/s. The Wi-Fi page's `/api/remote/*` handlers call the same service (`service::installed()`) and only wait for its answer. The page's Test still runs on the main task, through `WifiTransferServer::take_pending_server_test`.

## Main task and workers

The main task has a 96 KiB stack (`CONFIG_ESP_MAIN_TASK_STACK_SIZE`), including room for an OTA install. `AppState` is heap-boxed. Heavy work runs on short-lived workers with PSRAM stacks (`src/runtime_worker.rs`), which log memory before and after and return compact results:

| Operation | Worker stack |
| --- | --- |
| EPUB parse | 64 KiB |
| EPUB title lookup | 32 KiB |
| Cover and image decode | 64 KiB |
| Wi-Fi portal | ESP-IDF HTTP server task, 24 KiB, 4 KiB chunks, 64 MiB upload cap |

Panel SPI never leaves the main task.

## Storage

`src/storage.rs` mounts the card (SDMMC 4-bit, 20 MHz, 5 open files) and provides the bounded browser: directory scans, a text preview and the deletion of a single file after a confirmation. Long file names are on (UTF-8, heap buffer).

- `src/sd_io.rs`: the SDMMC driver can DMA only into internal RAM, and reads into PSRAM one 512-byte sector per command. Large reads into PSRAM (EPUB archives, text windows, sleep covers and images) go through an 8 KB internal buffer instead: 4 MB in 1.5 s rather than 3.6 s.
- `src/sd_log.rs`: diagnostic logs (`BOOTTIME.LOG`, `RESETS.LOG`, `PMPROF.TXT`) move to `.OLD` at 64 KB.
- Data written to SD always comes from RAM: the SD DMA cannot read from flash, and a `const` array written directly lands as zeros.

Writes are limited to preferences, Reader state, audiobook positions, statistics, caches, logs and explicit portal operations.

## Validation

```text
scripts/validate.sh
  cargo +stable fmt --all -- --check
  scripts/validate_source_contract.sh
  scripts/test-host.sh
```

`test-host.sh` resolves the stable native target so `.cargo/config.toml` cannot leak the Xtensa default into host compilation. GitHub Actions runs the same flow on Ubuntu; firmware builds remain a local ESP toolchain operation.

Hardware checks that the host tests cannot make go through bench builds (`RUSTMIX_DEV_BENCH=1`: no standby, full-speed CPU, INFO logs) and the checklist in [`PHYSICAL_SMOKE_TEST.md`](PHYSICAL_SMOKE_TEST.md). Screen previews for visual review: `cargo test --lib export_screen_previews -- --ignored`.

## Xtensa compiler pitfall: stack arguments after stack realignment

LLVM's Xtensa backend miscompiles a function that both realigns the stack
pointer in its prologue (because a local needs 64-byte alignment, such as
the cache-padded state of a `std::sync::mpsc` channel built on the stack)
and receives arguments on the stack (more than the six argument registers,
the hidden pointer for a large return value included): it reads those
arguments from the realigned pointer, up to 64 bytes off. 1.6.0-beta.2 to
beta.4 aborted at every boot because `RemoteService::start` had four
`&str`/`&Path` arguments; it now takes one `&ServiceSetup`. Keep such
functions to a few arguments, or pass a struct by reference.
`scripts/check_stack_realign_args.py` finds the pattern in a build, from
the output of Espressif's `llvm-objdump -d --mcpu=esp32s3 --no-show-raw-insn`.
