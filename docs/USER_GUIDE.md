# Rustmix Wave user guide

This guide describes version 1.6.0-beta.7, published on the `beta` branch on top of 1.5.1, the stable release from `feature/ota-update` and on the `beta` branch: Rustmix Wave v1.4.8 merged with the E-ink firmware, on the Waveshare ESP32-S3 3.97-inch e-paper board. The interface speaks Italian by default (Settings → Lingua switches to English); screen labels below are given in Italian with the English wording in parentheses.

Images named `rendered-*.png` are drawn by the firmware's own renderer and match the panel pixel for pixel; the `*.jpg` photographs predate the merge. See [`screenshots/README.md`](../screenshots/README.md).

## Physical controls

| Control | Behavior |
| --- | --- |
| Rocker up / down | Move the selection, change a value, turn a page, or change the volume in the audiobook player |
| Rocker press (SELECT) | Open the selected item or run the selected action |
| Hold SELECT | Contextual menu: book actions in the Library, the options of a Reader page, the audiobook player menu |
| BOOT | Back |
| Power, short press | Standby: the sleep screen is drawn, then the device powers off or sleeps, as set in Settings → Schermo. Press Power again to go on where you left off |
| Power, long press | Display maintenance menu: **Clear ghosting now** runs a full refresh |

The footer of each screen repeats the controls that apply there.

The panel's controller sleeps after a minute without input; the next key press wakes it without a flash. After the idle time set in Settings → Schermo (10 minutes by default) the board goes into standby by itself, except while an audiobook is playing or the microSD is connected to a PC.

## First start

The microSD has a folder each for books (`Books`), audiobooks (`Audiobooks`) and sleep images (`Wallpapers`), and `System` for the device's own files: settings, reading positions, statistics. A card used with firmware up to 1.5.0-beta.5, which kept everything in one `RUSTMIX` folder, is moved to these folders by itself on the first start, with its positions, bookmarks and statistics (see [`SD_CARD_SETUP.md`](SD_CARD_SETUP.md)).

On a microSD that was never used the device makes its folders (`Books`, `Audiobooks`, `Wallpapers` and `System`) and opens on a few pages instead of Home. First the language, written in both: **English** is under the cursor, Down moves to **Italiano**, SELECT chooses. Then five numbered pages:

| Page | What it is for | Rows |
| --- | --- | --- |
| 1. I tasti (The keys) | Where the rocker, Power and BOOT are, on a drawing of the device held upright, and what each does, with a small picture for each gesture (turn, press, hold) | Avanti (Next) · Salta la configurazione (Skip the setup) |
| 2. Wi-Fi | Opens the phone portal to add a network, or waits for the router's WPS button | Configura dal telefono (Set up from a phone) · Tasto WPS del router (Router's WPS button) · Salta (Skip) |
| 3. Data e ora (Date and time) | Shows date, time and time zone | Vanno bene (They are right) · Cambia (Change) |
| 4. Primo libro (First book) | The two ways of copying books | Dal telefono, via Wi-Fi · Dal computer, con il cavo USB · Più tardi (Later) |
| 5. Pronto (Ready) | Where to find these pages again | Vai alla Home (Go to Home) |

No page is mandatory: the last row of each moves on, and BOOT goes back one page. The portal, the date editor and Connect to PC opened from a page come back to it. Choosing the language also puts a short guide among the books (`Guida rapida` or `Quick guide`), to try reading at once.

The pages show once per card. If the device is switched off halfway, they pick up from the same page. Afterwards they are in Settings → **Primi passi** (First steps).

With no card, or one that cannot be read, the device opens on a warning instead: **Riavvia** (Restart) tries again, **Continua senza** (Go on without it) goes to Home. A new card of 64 GB or more must first be formatted as FAT32 on a computer; the device does not format cards.

## 1. Home

<img src="../screenshots/rendered-home.png" width="360" alt="Home">

The **Continua** (Continue reading) card at the top shows the book being read: its cover, title, time left at your reading speed and progress. SELECT on it reopens the book at the saved page. With no book on the card it reads **Aggiungi il primo libro** (Add your first book) and SELECT opens Carica. Below it, today's reading time and the current streak.

| Tile | Opens |
| --- | --- |
| Libreria (Library) | Your books |
| Audiolibri (Audiobooks) | Your audiobooks |
| Stats (Statistics) | Reading statistics |
| Carica (Upload) | Copy files onto the card: over Wi-Fi from a browser, with the USB cable, or from a home server |
| Opzioni (Settings) | Device settings, and the microSD browser |

## 2. Library

<img src="../screenshots/rendered-library.png" width="360" alt="Library">

Books from the `Books` folder of the microSD (TXT and EPUB), as a grid of covers: first **In lettura** (Reading now), then **Recenti** (the rest). Under each cover, a progress bar with the percentage, **Nuovo** for a book never opened, or a completed mark. A book without a usable cover shows its title on the placeholder instead.

Covers are prepared once per book, the first time it appears on screen, and kept in `System/READER/CACHE`. Books uploaded from the Wi-Fi portal get their cover from the browser straight away.

SELECT opens the selected book; in an empty Library it opens Carica instead. Hold SELECT for its actions:

<img src="../screenshots/rendered-book-actions.png" width="360" alt="Book actions">

- **Segna come completato** (Mark as Completed)
- **Segna come non letto** (Mark as Unread): forgets where the book was left; its bookmarks stay.
- **Segnalibri** (Bookmarks): the bookmarks saved in that book, to open one directly. Hold SELECT on one to delete it.
- **Elimina libro** (Delete Book): removes the file from the card, with its position and bookmarks. The row asks to confirm: a second SELECT deletes, BOOT or moving away cancels.

Under the title, the screen shows the format, the size and how much of the book was read.

## 3. Reader

<img src="../screenshots/rendered-reader-page.png" width="360" alt="Reader page">

Up and Down turn the page. An EPUB opens on its cover, when it has one; Down goes on to the text. The bar at the top shows the progress through the book.

- **Dizionario** (Dictionary): press SELECT on a page to choose a line, then a word, and look it up in the dictionary pack installed under `System/APPS/DICT` (see [`SD_CARD_SETUP.md`](SD_CARD_SETUP.md)). The line only picks where to start: past its last word the selection goes on to the next line, and before its first word back to the line above.
- **Opzioni** (Options): hold SELECT for the table of contents, the book's bookmarks, add or remove a bookmark on this page, **Vai a** (Go to) and the reading preferences.

The table of contents opens on the chapter being read, marked **qui** (here). The bookmark list shows the open book's bookmarks, with the chapter and page and how far into the book each is: SELECT opens one, hold SELECT deletes it. A page that has a bookmark carries a small ribbon in its top right corner. **Vai a** jumps to a point of the book given as a percentage: Up and Down move it by 5% (0% is the first page, 100% the last), an EPUB shows the chapter that point falls in, and SELECT goes there.

<img src="../screenshots/rendered-reader-preferences.png" width="360" alt="Reading preferences">

| Preference | Values |
| --- | --- |
| Theme | Normal, High contrast (white on black) |
| Orientation | Portrait, Landscape |
| Font size | Four sizes |
| Font | Literata, Atkinson Hyperlegible (for low vision) |
| Alignment | Left, Justified, Center, Right |
| Full screen | Hide the progress bar and footer |

Every page turn saves the position; each book reopens where you left it, and **Continua** on Home reopens the last one. Photographs of the table of contents and bookmarks (before the merge): [`reader-toc.jpg`](../screenshots/reader-toc.jpg), [`reader-bookmarks.jpg`](../screenshots/reader-bookmarks.jpg), [`reader-bookmarks-list.jpg`](../screenshots/reader-bookmarks-list.jpg).

## 4. Audiobooks

<img src="../screenshots/rendered-audiobooks.png" width="360" alt="Audiobooks">

Audiobooks from the `Audiobooks` folder: a single MP3 file is one audiobook, and a folder of MP3 files is one audiobook whose tracks play in name order, numbers counted as numbers ("2" before "10"). The list shows each title with its progress; SELECT plays the selected one from where it was left.

<img src="../screenshots/rendered-audiobook-player.png" width="360" alt="Audiobook player">

| Control | Player |
| --- | --- |
| SELECT | Play / pause |
| Up / Down | Volume |
| Hold SELECT | Menu: back 30 s, forward 30 s, previous track, next track, the track list, the sleep timer, stop |
| BOOT | Back to the list; playback goes on |

<img src="../screenshots/rendered-audiobook-player-menu.png" width="360" alt="Audiobook player menu">

**Tracce** (Tracks) lists the tracks of the title, the one playing marked: SELECT starts a track from its beginning. **Timer di spegnimento** (Sleep timer) stops playback by itself: each SELECT moves it to 15, 30, 45, 60 minutes or off, and the player shows the minutes left. BOOT goes back one level, from the track list to the menu and from the menu to the player.

The position of every audiobook is saved in `System/AUDIOPOS.TXT`, and the volume, also set from Settings → Audio, in `System/VOLUME.TXT`: both survive standby and restarts. Sound comes from the speaker header on the board. MP3 files (MPEG-1 or 2, layer III) play at their own sample rate, mono or stereo.

## 5. Statistics

<img src="../screenshots/rendered-statistics.png" width="360" alt="Statistics">

Reading time one period at a time, a week (**Settimana**, Monday to Sunday) or a month (**Mese**): SELECT changes between the two, Up goes to the period before and Down comes back towards today. The screen opens on the current period of the kind looked at last and goes back as far as there is reading logged, a year at most.

For the period on show: its total, the average per day (over the days gone by, for the current one), a chart with a bar per day, and the books read most in it. The chart has a time axis, so a bar says how long as well as which day: a dotted line at the top of the scale and one half way up, each with its time on the left (`2h` and `1h`, `30m` and `15m`); the scale is the smallest round time the longest day fits under. A day without reading has no bar, nor has a day still to come, and today's column has a mark under the base line. A week is labelled with the days' initials, a month with the day of the month every fifth day.

Below the chart, whatever the period: the time read today, the streak of consecutive days, the reading speed and the time left in the current book. Days follow the time zone set in Settings → Orologio. The time left shown on Home and in the Reader comes from the same reading speed.

## 6. Upload

<img src="../screenshots/rendered-upload.png" width="360" alt="Upload">

**Carica** offers the ways of copying files onto the card, side by side; under them the screen says what the selected one does. The third, **Server**, appears only once a server is saved on the Wi-Fi page. UP and DOWN move between them, SELECT opens it, BOOT goes back.

- **Wi-Fi**: from a browser, without a cable. Described below.
- **Cavo USB** (USB cable): the microSD as a USB disk on a computer, the quickest way for many or large files. See section 9.
- **Server**: books and audiobooks downloaded from a Jellyfin or Emby server at home. See "From a server" below.

<img src="../screenshots/rendered-wifi-transfer.png" width="360" alt="Wi-Fi transfer">

With a Wi-Fi network configured, the screen shows the address to open in a browser on the same network (or a QR code that opens it). The page asks for no code: it is reachable by anyone on that network while the Upload screen is open, and closes when you leave it or after ten minutes in which nobody uses it. It speaks the device's language. The header says whether the device still answers and how much space is free: **Non collegato** (Not connected) almost always means that the Wi-Fi screen was left on the device. The screen says so under its button, and Upload reads **Pagina Wi-Fi chiusa** when you come back to it; open Wi-Fi again and tap **Riprova** in the page. Configuration files (`WIFI.TXT`, `CLOCK.TXT`, `DISPLAY.TXT`, `SERVERS.TXT`) are protected.

| Tab | What it does |
| --- | --- |
| Libri (Books) | Upload EPUB and TXT books, with their covers; search, download, delete |
| Audiolibri (Audiobooks) | Upload MP3 files: one file is one audiobook, several chosen together are asked for a title and become its tracks |
| Sfondi (Wallpapers) | Make a sleep image from any picture |
| File (Files) | The whole card as a file explorer |
| Wi-Fi | Saved networks, and nearby ones when on the device's hotspot |
| Dal server (From a server) | Browse a home server with covers, search it, read a book's details and have the device download it |
| Server | The home servers the device downloads from: add, change, test, delete |

**Files.** A tap opens a folder, or previews a text or a picture; the three dots open a row's actions: download, rename, move to another folder, delete. A long press starts a selection, with a bar to download, move or delete several things at once. On a computer: click to select, double click to open, right click for the menu, F2 to rename, Del to delete, and drag a row onto a folder to move it or files from the computer to upload them. Deleting shows **Annulla** (Undo) for six seconds. The device's own files and folders are hidden until you ask to see them. A file over 64 MB is refused before it is sent: use the USB cable for those.

**Wallpapers.** Choose a picture from the phone or computer, or paste or drag in one copied elsewhere. Without one at hand, **Cercala su Google** opens Google's picture search in another tab: save the picture you like, then choose it. Then drag it and zoom (two fingers, the mouse wheel or the slider) inside the upright frame, which is the screen as you hold the device. **Come si vedrà** shows the black and white result; **Salva sfondo** stores it in `Wallpapers`. The page turns the image for the panel, sets the contrast and names the file by itself. The Google link is not shown on the device's own hotspot, where the phone has no Internet. **In standby mostra** sets the sleep screen from the page, the same four choices as Settings → Schermo: the wallpapers one after the other, at random, always the same one, or the cover of the book being read. Under **Sfondi sul dispositivo** every wallpaper can be downloaded, deleted, or kept in standby all the time with **Usa come fisso**, which also sets "always the same one"; the one kept is marked **Sfondo fisso**.

Without a Wi-Fi network, the device opens its own hotspot and shows a QR code: join it with a phone, and the setup page opens by itself, to add networks (up to 8) and passwords with the phone's keyboard. That window cannot choose files: on Android, tapping a box to choose them leads to the browser, after a tap on Android's own link to go on; on an iPhone the page says how to open Safari.

### From a server

<img src="../screenshots/rendered-remote-library.png" width="360" alt="From a server">

**Server** lists the books and audiobooks of a **Jellyfin** or **Emby** server on the home network and downloads the one chosen onto the card, over Wi-Fi. Plex, a NAS (WebDAV), Audiobookshelf and OPDS servers are planned.

**Adding a server.** On the Wi-Fi page, tab **Server**, **Aggiungi un server** (Add a server): a name, the address (`192.168.1.10:8096`, or `https://` and the server's name) and how the device signs in, with either:

- an **API key**: in Jellyfin, Dashboard → API Keys → +; or
- a **user and password**: the device signs in and keeps the session it receives; the password stays saved, to sign in again when the session expires. In Jellyfin the user needs **Allow media downloading** (Dashboard → Users → the user → Consenti il download dei contenuti multimediali), or every download is refused.

An address without `https://` works only on the home network (192.168…, 10…, 172.16–31…, a name ending in `.local` or `.lan`): over the Internet the password would travel in the clear. Up to 6 servers. Passwords, keys and sessions are never shown again by the page: leaving one empty while editing keeps the saved one.

**Prova** (Test) connects and says how many book libraries it found. Most home servers use HTTPS with a certificate of their own that no one has signed: the device then shows its **fingerprint**, which you can compare with the one the browser shows for the server, and **Fidati di questo certificato** (Trust this certificate) stores it. From then on the device connects to that server only with that certificate; if it changes, it refuses and says so (trust the new one after renewing it yourself).

**From the page.** The Wi-Fi page's tab **Dal server** is the comfortable way: the phone chooses, and the device downloads straight from the server onto its card, so the phone can be put away meanwhile. With more than one server, buttons at the top choose it. Libraries and folders show as a grid of covers with title, author, format and size; **Sul dispositivo** (On the device) marks a file already on the card, and formats the device cannot open are greyed out. In a library, **Cerca** (Search) looks for a title or an author through the server's own search. A tap on a book opens its card: the cover, the description, author, narrator, year, genres, length, format and size, and **Scarica sul dispositivo** (Download to the device). In a folder of MP3 tracks, **Scarica tutto l'audiolibro** downloads them all as one audiobook. A bar shows the progress, the speed and the track, with **Annulla** (Cancel); the device's screen shows the same on the Wi-Fi screen. One download at a time. The page works only while the device is on the home network: from its own hotspot the server is out of reach, and the tab says so.

**On the device.** With one server the device opens it at once, otherwise it asks which. The first list holds the server's book libraries (in Jellyfin, those of type "Books"); SELECT opens a library or folder, BOOT goes back up. Folders and books are a grid of covers, like the Library, four to a screen, loaded from the server as the page shows; under each one: the format and size, **SULLA SCHEDA** (on the card) when a file of that name is already there, or **NON SUPPORTATO** (not supported) for formats the device cannot open (it reads EPUB, TXT and MP3; PDF, MOBI, CBZ, M4B are listed but not downloaded). The list loads more as you scroll past its end.

SELECT on a book opens its details: the cover, author, narrator, year, genres, format and size, length, where it goes, and the beginning of the description. SELECT again downloads it: books into `Books`, an MP3 into `Audiobooks`. In a folder holding at least two MP3 tracks the first row, **Scarica tutto l'audiolibro**, downloads every track into one folder of `Audiobooks`, which the device then plays as one audiobook in the order of the file names. The download shows a bar, the megabytes and the speed; BOOT cancels it. While it runs the Wi-Fi stays fully awake and the processor at its top speed, so a home server on the same network sends several hundred kilobytes a second; once it ends, Wi-Fi goes back to saving energy. A book downloaded with a cover on the server shows that cover in the Library at once. Nothing on the card is overwritten: a file whose name is taken gets a number, `Dune (2).epub`. A download cut short, by BOOT, the network or a full card, leaves nothing half-written; the space is checked before it starts. The device does not go to standby while downloading, not even with a short press of PWR (a long press still turns it off), and the new books are in the Library and Audiobooks as soon as it ends. If the device restarts in the middle anyway, a flat battery for instance, it removes what was left half-written at the next start: an audiobook of several tracks goes entirely, never listed half-done.

## 7. Files

<img src="../screenshots/rendered-files.png" width="360" alt="Files">

A browser of the whole microSD, with a preview of text files, opened from Opzioni → **File**. SELECT opens a folder or previews a file; BOOT closes the preview or goes up one folder, and from the top folder back to Settings. Hold SELECT on a file to delete it: the row asks **eliminare?** and a second SELECT deletes, while BOOT or the rocker cancel. Folders cannot be deleted from here, and neither can the files the device keeps its own state in: the `.TXT` files directly in `System` and in `System/READER` (Wi-Fi networks, clock, display, update channel, reading positions, bookmarks...) and the statistics in `System/STATS`. Holding SELECT on one of them says so instead.

## 8. Settings

<img src="../screenshots/rendered-settings.png" width="360" alt="Settings">

| Tile | Contents |
| --- | --- |
| Rete (Network) | Connection state, saved networks, Wi-Fi setup |
| Aggiorna (Update) | Firmware updates over Wi-Fi, from the stable or the beta channel (never checked automatically) |
| Audio | Codec state, volume, test chime |
| Orologio (Clock) | Date, time and time zone (Europe/Rome by default, New York, UTC). The editor goes through time zone, day, month, year, hour and minute; BOOT steps back one field |
| Schermo (Display) | Interface text size, sleep screen, fixed wallpaper, automatic standby, standby mode |
| Lingua (Language) | Italiano, English |
| File (Files) | The microSD browser (section 7) |
| Info | Firmware version, board and memory state; **Ripristina impostazioni** (Restore settings) |
| Primi passi (First steps) | The first-start pages, to go through again |

The tiles are always in this order, whichever were opened last.

The sleep screen is what stays on the glass during standby: the images in the `Wallpapers` folder in turn (**In sequenza**, the default) or at random (**Casuale**), always the same one (**Fissa**), or the cover of the book being read (**Copertina**). **Sfondo fisso** (Fixed wallpaper) chooses which one stays: the wallpapers are shown one at a time over the whole screen, as standby will show them, Up and Down move through them and SELECT keeps the one on screen, which also sets the sleep screen to **Fissa**. Without a choice, **Fissa** keeps the last one shown. The same choice can be made from the Wi-Fi page. With no wallpaper on the card, standby shows the four steps to add one from the phone instead of an empty screen. Automatic standby comes after 5, 10 (default), 15, 30 or 60 minutes without input, or never.

Rete lists the connection state and five actions. **Configura da telefono** opens the portal of section 6. **Tasto WPS del router** (Router's WPS button) needs neither phone nor password: SELECT, then press the WPS button on the router within two minutes, and the network is joined and saved. SELECT again, or leaving the screen, stops waiting. It works only with a router that has WPS on, and not with one that uses WPA3 only. **Reti salvate** lists the saved networks, the connected one marked: SELECT on a network opens a menu to connect to it or forget it. If it cannot be joined, the Network screen says so and the device goes back to the saved networks by itself. **Riprova connessione** tries the saved networks again, and **Dettagli** shows the time synchronization and the last error.

Update shows the installed version and the channel. **Stabile** follows the latest stable release; **Beta** the highest version among the recent releases, pre-releases included, so a newer stable release reaches it too. UP and DOWN move between the action and the channel: SELECT on the channel switches it and checks; SELECT on the action checks again, or installs the update found, at once: the firmware in use stays in memory and comes back by itself should the new one not start. This firmware is a beta (`1.6.0-beta.7`): it follows Beta until the channel is changed, and the choice is kept in `System/UPDATE.TXT`. Back on Stable the device never installs an older firmware: it waits for a stable release newer than the one it runs.

The device looks for updates by itself only while it is charging, once an hour, awake or in standby, joining a saved Wi-Fi network. It never installs one by itself: a **NUOVO** (NEW) label appears on **Opzioni** in Home and on **Aggiorna** in there, until the update is installed.

While an update downloads, the screen shows a bar with the percentage and the megabytes received, redrawn every 10%.

**Ripristina impostazioni**, on Info, puts the interface text size, the automatic standby, the standby mode, the sleep screen and the update channel back to their first values, after a second SELECT to confirm. The language, the clock, the Wi-Fi networks, the books and the reading preferences are not touched.

Update also shows the bootloader the device has (ESP-IDF version and build date). When the firmware is up to date and the newest release with a bootloader (on the channel in use, even if later releases came without one) carries a different bootloader, the screen offers it: SELECT downloads and checks it, writing nothing; a second SELECT writes it, then the device restarts. The write needs the battery at 50% or the USB cable, and takes under a second: do not switch the device off meanwhile, because a bootloader cut halfway can only be fixed by reflashing over USB.

## 9. Connect to PC

<img src="../screenshots/rendered-usb-disk.png" width="360" alt="Connect to PC">

Home → Carica → **Cavo USB** starts it with that same SELECT. Connect the board to a computer with the USB cable: the microSD appears on the computer as a USB disk, to copy books into `Books` and audiobooks into `Audiobooks`. Meanwhile the device is not usable, and the serial port is gone. Without a readable card nothing is handed over: the screen says so and BOOT goes back.

<img src="../screenshots/rendered-usb-disk-active.png" width="360" alt="Connected to PC">

When done, eject the disk on the computer, then press any key on the device, BOOT or the power key included: it shows **Riavvio**, restarts and finds the new files. The firmware never formats the card, not even when the computer is unplugged without ejecting.

## 10. Standby and power

- **Power, short press**: standby. The sleep screen is drawn, with the battery percentage in the bottom right corner, and the device sleeps as **Modalità standby** says; Power brings it back where you left off.
- **Automatic standby**: see Settings → Schermo.
- **Power, long press**: a menu to clear ghosting with a full refresh (the display also runs one by itself every 50 partial refreshes) and to restart the device (**Riavvia**), which saves the reading and listening positions first. There is no separate "power off": standby with **Spegnimento** already cuts the power.
- Holding Power for about 6 seconds cuts the power in hardware, like on any device with a PMIC.
- **Modalità standby** (Standby mode), in Settings → Schermo, is how the device sleeps on battery:
  - **Spegnimento** (Power off, the default): the PMIC cuts the power. Uses the least; every wake is a start.
  - **Mista** (Mixed): light sleep for the first 24 hours, then power off. Wakes at once in everyday use, and does not run down when left alone for weeks.
  - **Sonno leggero** (Light sleep): the chip pauses with everything kept in memory, and Power wakes it at once, where it was. Measured on one device: 4% of the battery in 18 hours, which makes two to three weeks.
  - **Sonno profondo** (Deep sleep): the chip's own deep sleep. Only the **centre key** wakes it: the Power key reaches the chip on a pin deep sleep cannot listen to.
- **On the charger** standby is always a light sleep, whatever the mode. The percentage on the sleep screen follows the charge, every 5 points, without a flash. A device that was off and gets the cable turns on and goes straight to this standby, with the same image; one in use is not disturbed. Once the cable is out, Mista counts its 24 hours from then, and Spegnimento and Sonno profondo take over after a minute. In Sonno profondo the cable is noticed only at the next wake.
- **On a computer** the device in standby keeps its serial port running, so a firmware can be loaded and the log read without waking it first: it appears within half a minute of plugging it in. The screen stays on the sleep image. This is not the microSD as a disk, which is still started from Home → Carica.
- After a power-off the percentage on the sleep screen stays the last one drawn.
- Every wake after a standby writes a line to `System/STANDBY.LOG`: the mode, how long it slept, and the battery voltage and percentage before and after.
- Wake the device with **Power alone**. Back is also the chip's "programming" key: held while the power comes back, the chip waits for a firmware over the cable instead of starting, and the screen stays on the sleep image. If that happens, hold Power for about 6 seconds, then press it again. Standby itself waits for Back to be released before cutting the power, so pressing the two keys together to enter standby is safe.

## 11. Screenshot index

| Image | Screen |
| --- | --- |
| [rendered-home.png](../screenshots/rendered-home.png) | Home |
| [rendered-library.png](../screenshots/rendered-library.png) | Library |
| [rendered-book-actions.png](../screenshots/rendered-book-actions.png) | Book actions |
| [rendered-reader-page.png](../screenshots/rendered-reader-page.png) | Reader page |
| [rendered-reader-preferences.png](../screenshots/rendered-reader-preferences.png) | Reading preferences |
| [rendered-audiobooks.png](../screenshots/rendered-audiobooks.png) | Audiobooks |
| [rendered-audiobook-player.png](../screenshots/rendered-audiobook-player.png) | Audiobook player |
| [rendered-audiobook-player-menu.png](../screenshots/rendered-audiobook-player-menu.png) | Player menu |
| [rendered-statistics.png](../screenshots/rendered-statistics.png) | Statistics |
| [rendered-upload.png](../screenshots/rendered-upload.png) | Upload: Wi-Fi or USB cable |
| [rendered-wifi-transfer.png](../screenshots/rendered-wifi-transfer.png) | Wi-Fi transfer |
| [rendered-files.png](../screenshots/rendered-files.png) | Files |
| [rendered-settings.png](../screenshots/rendered-settings.png) | Settings |
| [rendered-usb-disk.png](../screenshots/rendered-usb-disk.png) | Connect to PC |
| [rendered-usb-disk-active.png](../screenshots/rendered-usb-disk-active.png) | Connected to PC |
| [continue-reading1.jpg](../screenshots/continue-reading1.jpg) | Continue Reading (photo) |
| [opening_book.jpg](../screenshots/opening_book.jpg) | Opening a book (photo) |
| [epub-reader.jpg](../screenshots/epub-reader.jpg) | EPUB page (photo) |
| [epub-reader-options.jpg](../screenshots/epub-reader-options.jpg) | EPUB page options (photo) |
| [txt-reader.jpg](../screenshots/txt-reader.jpg) | TXT page (photo) |
| [txt-reader-options.jpg](../screenshots/txt-reader-options.jpg) | TXT page options (photo) |
| [reader-toc.jpg](../screenshots/reader-toc.jpg) | Table of contents (photo) |
| [reader-bookmarks.jpg](../screenshots/reader-bookmarks.jpg) | Bookmark added (photo) |
| [reader-bookmarks-list.jpg](../screenshots/reader-bookmarks-list.jpg) | Bookmarks (photo) |
| [reader-reading-prefs.jpg](../screenshots/reader-reading-prefs.jpg) | Reading preferences (photo) |
| [files-listing.jpg](../screenshots/files-listing.jpg) | Files (photo) |
| [directory-listing.jpg](../screenshots/directory-listing.jpg) | Folder in Files (photo) |
| [wifi-transfer.jpg](../screenshots/wifi-transfer.jpg) | Wi-Fi transfer (photo) |
| [network.jpg](../screenshots/network.jpg) | Network (photo) |
| [network-details.jpg](../screenshots/network-details.jpg) | Network details (photo) |
| [audio.jpg](../screenshots/audio.jpg) | Audio (photo) |
| [audio-details.jpg](../screenshots/audio-details.jpg) | Audio details (photo) |
| [clock.jpg](../screenshots/clock.jpg) | Clock (photo) |
| [rtc-details.jpg](../screenshots/rtc-details.jpg) | RTC details (photo) |
| [device-info.jpg](../screenshots/device-info.jpg) | Device info (photo) |
| [device-info1.jpg](../screenshots/device-info1.jpg) | Board info (photo) |
| [device-info2.jpg](../screenshots/device-info2.jpg) | Runtime info (photo) |
| [sleep.jpg](../screenshots/sleep.jpg) | Sleep screen (photo) |
