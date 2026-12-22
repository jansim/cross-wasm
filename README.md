# cross-wasm

An in-browser emulator for the [CrossPoint](https://github.com/crosspoint-reader/crosspoint-reader)
e-reader firmware on the **Xteink X4 Classic** and **X4 Pro** (ESP32-S3, 16 MB flash, 8 MB
octal PSRAM, 800×480 UltraChip e-paper panel; the X4 Pro adds a touchscreen).

You drop a firmware `.bin` into a browser window and it boots unmodified, as it would on the
device: ROM bootloader, 2nd-stage bootloader, ESP-IDF, FreeRTOS on both cores, then the
CrossPoint app. You can add books to the emulated SD card, use the device's buttons from the
keyboard and, on the X4 Pro, tap and drag on the screen.

![Reading an EPUB in the emulator](docs/screenshot.png)

## Using it

```bash
./build-web.sh                      # needs Rust with the wasm32-unknown-unknown target
python3 -m http.server -d web 8000  # any static file server works
```

Open <http://localhost:8000> and drop a firmware onto the page. A prebuilt `web/xtemu.wasm` is
checked in, so you can also serve `web/` without building anything.

* **Device:** chosen above the device: **X4 Classic** (the default) or **X4 Pro**. A device only
  runs firmware built for it: the firmware list shows only that device's builds, and a dropped
  image that names the other board (CrossPoint builds and stock Xteink images do) is refused; one
  that names neither runs as the chosen device. Changing it while a firmware runs loads the chosen
  device's build of that firmware (or of CrossPoint, if it has none), and stays on the running one
  if that build isn't available. `?device=x4c` / `?device=x4pro` preselects it.
* **Latest release:** on the start screen, **Load** with "CrossPoint <version> · latest release"
  selected (the default) downloads and boots the newest [CrossPoint release](https://github.com/crosspoint-reader/crosspoint-reader/releases)
  for the chosen device. Each entry shows the version of the release the deployment holds.
  Links work too: `?firmware=latest` boots it when the page opens. Browsers
  can't download release files from GitHub (they are served without CORS headers), so the page
  loads the copy the Pages deployment keeps in `firmware/<id>/` (updated on each deploy); `?firmware=<tag>`
  works only for that tag. Served locally, `web/firmware/` is empty unless you fill it with
  `tools/mirror-firmware.sh` the way the workflow does; drop the device's `.bin` from the releases page instead.
* **Forks:** the same dropdown loads the latest release of CrossPoint forks for the chosen device:
  [CrossInk](https://github.com/uxjulia/CrossInk), [Witchhunt](https://github.com/jpirnay/witchhunt-reader)
  and, on the X4 Pro only, [CrossPlay](https://github.com/ma-r-s/crossplay). Links: `?firmware=crossink`,
  `?firmware=witchhunt`, `?firmware=crossplay`, or `?firmware=crossink:<tag>` (again only the latest
  tag); a link without `?device=` switches to a device the firmware is built for. To add a fork,
  add it to `web/firmwares.json` (id, name, repository, a regex for its release file and its
  `board`, X4 Classic when unset); its X4 Pro build gets the id with `-x4pro` appended. Only ESP32-S3
  builds run, so forks that build only for the X4 and X3 (ESP32-C3), such as
  [Inx](https://github.com/obijuankenobiii/inx), can't be added.
* **Firmware:** the app image `firmware.bin` from `pio run -e x4pro` or `pio run -e x4c` (in
  `.pio/build/<env>/`), or a full 16 MB flash dump / `firmware.factory.bin`. Dropping a new
  firmware keeps the SD card.
* **X4 Pro:** click or drag on the screen to touch it (single touch, a GT911 controller), and use
  **Home** under the screen for the capacitive Home key. The two side keys are the page keys.
  CrossPoint, CrossInk, Witchhunt, CrossPlay and stock Xteink X4 Pro builds have been tried.
* **Stock Xteink firmware** also runs: use the X4 Classic or X4 Pro "full package" `.bin` from
  [xteink.com/pages/firmware](https://eu.xteink.com/pages/firmware) (not the X4 one: the X4 and
  X3 use an ESP32-C3). The start screen's firmware dropdown lists the chosen device's current versions from
  Xteink's API; picking one turns **Load** into **Download**, since Xteink's CDN doesn't allow
  other sites to fetch the file. Drop it in afterwards. On the X4 Pro, tap outside the factory
  menu to close it and pick a language to finish the first-run setup. The X4 Classic's (a factory menu
  over the language screen, then Bluetooth pairing) ends on a QR code that never finishes: there
  is no Bluetooth radio. While the setup is pending the page shows a **Skip setup** button above
  the device: it marks the setup as done in the firmware's settings (NVS), in English unless a
  language was picked, and restarts into the home screen.
* **Switching on:** like the device, firmwares are switched on by holding Power, and some (the
  stock firmware, CrossInk) go back to sleep after a short press. The emulator holds Power for
  2.5 s for you after loading a firmware, after **Restart** and after the card changes, and a
  short press of P while the device is off (asleep) is held as long. The emulated device runs on
  its battery with no charger or USB host attached.
* **SD card:** a 2 GB FAT32 card is inserted at boot, with Shakespeare's *Romeo and Juliet*
  ([Standard Ebooks](https://standardebooks.org/ebooks/william-shakespeare/romeo-and-juliet), public
  domain) in `/Books/`. The files are listed in `web/sd/index.json`; **Blank card** gives an empty one. Drop EPUBs or other files to copy
  them to the card root, or drop folders (or use **Add folder**) to copy them with their
  structure. The device then restarts, as if the card had been swapped, because
  the firmware caches the mounted card's FAT. Drop a `.img` to insert a whole card image.
  Click a file in the list to download it, for example to inspect the firmware's cache files.
* **Keys:** arrows = Left/Right and the Up/Down side buttons, Enter = Confirm,
  Esc/Backspace = Back, P = Power (hold to sleep, press to wake). The on-screen buttons work too.
  On the X4 Pro: arrows = the side keys, H/Esc/Backspace = Home, P = Power.
* **Console:** the firmware's serial log (USB-serial-JTAG and UART0).
* **Speed:** runs paced to real time; 2×, 4× and "max" are available. Idle time (the firmware
  waiting for input or the panel) is skipped, so an idle device costs almost no CPU.

### Web UI

**Web UI** under the device opens the pages it serves to a browser during **File Transfer**: File
Manager, Settings, Fonts and, once plugins are on, Plugins. They are the running firmware's own, read from its
image, so they match its version; CrossPoint, CrossInk and CrossPlay have them (Witchhunt and the stock
firmware don't, in a form the page can use). The emulated device has no Wi-Fi, so its web server doesn't
run: `web/device-api.js` answers the pages' requests from the emulated card instead. As with plugins' pages
below, the device is paused until you close the page, and restarts if the card changed.
What differs from a device:

* Settings come from the settings file on the card, with the names and options of the CrossPoint version
  noted in `web/device-settings.js`. For forks, whose options can differ, the page lists the stored values
  under their names in the file. KOReader sync and the dictionary aren't listed.
* Wi-Fi networks and OPDS servers can't be saved, and features only a fork has, such as CrossInk's
  status bar editor, don't load.
* No WebDAV, and nothing outside the page can reach the API.

### Plugins

Open the **Plugins** panel under the SD card to browse CrossPoint's
[community plugins](https://github.com/crosspoint-reader/crosspoint-plugin-hub), and to install,
update or remove them. The page downloads a plugin from GitHub straight to the emulated card
(`/plugins/<name>/`, or the folder where it is already installed; an existing `config.json` is
kept), turns on **Settings → Connectivity → Plugins** and restarts the device; it is then listed
in **Home → Plugins**. Plugins the running firmware can't use are marked, going by the plugin
capabilities found in its image. Community plugins are third-party code that nobody has vetted.

**Open page** runs an installed plugin's web page (`plugin.js`), as the device's web UI would. The page
runs in a sandboxed iframe that can reach the emulated card but not the emulator page or its site;
the device is paused until you close it, and restarts if the plugin changed the card. The firmware's
own plugin host (`web/device/`) runs there on an emulated version of the device's web API
(`web/device-api.js`): files, settings, `relay`, `fetchToSd`, `writeFile` and basic `crypto`.
What differs from a device:

* `relay` and `fetchToSd` are requests from your browser, so services that don't allow other sites
  (CORS) can't be reached, and headers such as `Cookie` are not sent. The page names the services
  that didn't answer. Redirects are followed.
* Missing: the RSA and PKCS#12 `crypto` operations, protected books' keys, the upload
  WebSocket (plugins fall back to `/upload`), and the settings `dictionaryName`, `language` and KOReader sync's.
* `localStorage` lasts, like the card, until the emulator is closed or reloaded. As on a device, all pages share it.

The device itself has no Wi-Fi, so on-screen catalogs and sign-in stop at its Wi-Fi screen.

### Developing SD-card plugins

Drop a plugin folder, one containing `manifest.json`, `plugin.js` or `device.json`, and it is
copied to `/plugins/<name>/` (or use **Load from folder** in the Plugins panel). Dropping it
again replaces the files. This also turns on **Settings → Connectivity → Plugins**; open
**Home → Plugins** to see it. Listing, `README.md` display and `device.json` parsing work, and errors
appear in the console (`[PCAT]`); **Open page** in the Plugins panel runs `plugin.js`. Anything the
device does over Wi-Fi does not work: catalog browsing and sign-in on its screen, the job queue
and event delivery. Queued events
are still written to `<plugin>/events.jsonl`, which you can download from the file list.

### Poetry plugin

`plugins/poetry/` is a CrossPoint plugin for reading poems set as verse. Add it with **Load from
folder** in the Plugins panel (or drop the folder). **Open page** there shows its web page, which keeps
30 random poems and your favorites on the card and makes books from
[PoetryDB](https://poetrydb.org), an existing EPUB or pasted text. The books are in
**Browse Files → Poetry** on the device. Taking poems out of an EPUB needs a real reader: the emulator's
sandbox keeps the page from measuring the book's layout. See its [README](plugins/poetry/README.md) for how to use it.

* `cover.js` draws the cover and `epub.js` sets the poems; it explains how the markup suits CrossPoint's layout.
* `import.js` takes poems out of an EPUB by laying it out in the browser and measuring where the lines are.
* `library.js` keeps the random poems and the favorites, which it reads from the bookmarks made on the reader.
* `starter.epub` holds fifteen poems. After changing the typesetting or `tools/poetry/starter.json`, run
  `node tools/poetry/build-starter.js` (needs Playwright).

### GitHub Pages

`.github/workflows/pages.yml` runs the tests, builds the wasm and deploys `web/` on every push
to `main` (or a manual run). Each deploy puts the latest release build of CrossPoint and of each fork
in `web/firmwares.json` in `web/firmware/<id>/` (`tools/mirror-firmware.sh`); the files are kept in
the Actions cache by release tag, so a build is only downloaded again when a new release is out. A new release reaches the page with the next deploy.
Set the repository's Pages source to "GitHub Actions" once
(Settings → Pages → Build and deployment).

### Command-line runner

`cli/` is a native runner that is handy for debugging the emulator:

```bash
cargo build --release
./target/release/xtemu-cli firmware.bin --elf firmware.elf --secs 15 \
    --sd book.epub=/book.epub --press 2.5:confirm,4:confirm,9:right \
    --shots shots/ --pgm final.pgm
```

`--press t:button:secs` holds a button (e.g. `0:power:2.5` to switch the device on, as the web
page does; `home` is the X4 Pro Home key); `--tap t:x:y[:secs]` touches the X4 Pro screen at panel
pixel (x, y) of the 800×480 panel; `--board x4c|x4pro` overrides the device detected from the firmware;
`--panel-rev 40` makes the panel report a UC8179; `--ram out.pgm` dumps the whole panel RAM; `--sd-out dir` copies the SD card's files to a folder at
the end; `--flash-out flash.bin` writes the 16 MB flash at the end (it can be run again as a firmware);
`--skip-setup` marks the stock firmware's first-run setup as done before booting;
`--elf` (repeatable) adds symbols for traces; `--sample N` prints each core's PC every N
seconds; `--unknown` logs unhandled MMIO; `--itrace N`/`--ctrace core:cycle:count` trace
instructions.

## What is emulated

| Part | Notes |
|---|---|
| Xtensa LX7 × 2 | Windowed ABI with lazy window overflow/underflow, zero-overhead loops, MAC16, single-precision FPU, S32C1I, exceptions and interrupt levels, CCOUNT/CCOMPARE timers |
| ESP32-S3 PIE (SIMD) | The `ee.*` subset used by CrossPoint's JPEG/image code and by FreeRTOS coprocessor context switches (Q registers, QACC/ACCX/SAR_BYTE/UA_STATE). Encodings come from `tools/pie_encodings.py` |
| Memory | Internal SRAM, RTC memory, flash and PSRAM through the cache MMU, 8 MB octal PSRAM (mode-register detection) |
| Boot | Mask ROM from Espressif's ROM ELF, then the real 2nd-stage bootloader and app |
| Peripherals | Interrupt matrix, systimer, timer groups, RTC_CNTL (reset, deep sleep, wake on GPIO), SPI0/1 flash commands (read/write/erase, so NVS works; user commands as sent on the wire, address phase then data), SHA accelerator (SHA-1/2, register mode), GPIO, UART0, USB-serial-JTAG, RNG, I2C master command engine; other blocks read as plain registers |
| Display | UltraChip UC81xx on GP-SPI2, CPU or GDMA transfers, VER (0x70) reads with panel ID 0x41 (UC8279), also through the bit-banged FLG/VER probe the X4 Pro firmware runs at boot: resolution/window commands, PSR scan directions, old/new RAM planes, partial refreshes, BUSY timing, and custom-LUT refreshes. For those, the uploaded waveform tables are run per pixel, so grayscale text anti-aliasing and four-tone image pages come out right |
| SD card | DesignWare SDMMC host with IDMAC and an SDHC card model, backed by a sparse in-memory disk with a FAT32 formatter and file writer (`core/src/fat.rs`) |
| I2C devices | PCF8563-style RTC (set from the host clock), CW2017 fuel gauge (87 %); X4 Classic: QMI8658 IMU ID; X4 Pro: GT911 touch controller (single touch and the Home key, INT on GPIO10, reset/address strap on GPIO4, power rail on GPIO2) |
| Buttons | X4 Classic: Up GPIO0, Down GPIO7, Power GPIO3, Left GPIO5, Right GPIO2, Confirm GPIO8, Back GPIO9 (active low). X4 Pro: Up GPIO0, Down GPIO7, Power GPIO3 |
| Board differences | X4 Classic panel: DC GPIO14, RST GPIO10, BUSY GPIO18; X4 Pro panel: DC GPIO18, RST GPIO14, BUSY GPIO6 (`core/src/board.rs`) |

Not emulated: Wi-Fi/Bluetooth (the radio is absent, so file transfer over Wi-Fi does not work;
the PHY calibration and MAC start-up registers the stock firmware waits on read as done, so its
radio start-up gets as far as waiting for the Bluetooth controller),
USB mass storage, audio, the X4 Pro frontlight (its PWM is ignored), multi-touch,
cycle-accurate timing.

Performance is about 55 MIPS in Chrome and 70–110 MIPS natively. That is well above real time
for CrossPoint, which spends most of its time idle.

## Layout

```
core/      the emulator (Rust, compiled to wasm32-unknown-unknown with a plain C ABI, no bindgen)
  cpu.rs       Xtensa LX7 interpreter          pie.rs     ESP32-S3 SIMD
  bus.rs       memory map, MMU, caches         periph.rs  SoC peripherals
  loader.rs    ROM + image loader              flash.rs   SPI flash / PSRAM commands
  display.rs   e-paper controller + panel      sdmmc.rs   SD host + card
  sha.rs       SHA accelerator                 board.rs   X4 Classic / X4 Pro differences
  fat.rs       FAT32 disk                      i2c.rs     I2C bus + devices
  nvs.rs       ESP-IDF NVS entries (setup skip)
  touch.rs     GT911 touch controller (X4 Pro)
  machine.rs   two cores + scheduler           wasm.rs    browser exports
cli/       native runner
web/       the browser UI (index.html, app.js, plugins.js, worker.js) + esp32s3_rom.bin + xtemu.wasm;
           web UI and plugins' web pages (web-frame.html, plugin-frame.*, device-*.js, device/)
plugins/   poetry/ (a CrossPoint plugin)
tools/     mkrom.py (packs the ROM ELF), pie_encodings.py, poetry/ (builds the plugin's starter book)
```

## ROM

`web/esp32s3_rom.bin` is the ESP32-S3 mask ROM, packed by `tools/mkrom.py` from
`esp32s3_rev0_rom.elf` in [espressif/esp-rom-elfs](https://github.com/espressif/esp-rom-elfs).
Espressif publishes it under the Apache License 2.0.
