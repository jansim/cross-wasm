# cross-wasm

An in-browser emulator for the [CrossPoint](https://github.com/crosspoint-reader/crosspoint-reader)
e-reader firmware on the **Xteink X4 Classic** (ESP32-S3, 16 MB flash, 8 MB octal PSRAM,
800×480 UltraChip e-paper panel).

You drop a firmware `.bin` into a browser window and it boots unmodified, as it would on the
device: ROM bootloader, 2nd-stage bootloader, ESP-IDF, FreeRTOS on both cores, then the
CrossPoint app. You can add books to the emulated SD card and use the device's buttons from the
keyboard.

![Reading an EPUB in the emulator](docs/screenshot.png)

## Using it

```bash
./build-web.sh                      # needs Rust with the wasm32-unknown-unknown target
python3 -m http.server -d web 8000  # any static file server works
```

Open <http://localhost:8000> and drop a firmware onto the page. A prebuilt `web/xtemu.wasm` is
checked in, so you can also serve `web/` without building anything.

* **Latest release:** on the start screen, **Load** with "CrossPoint · latest release" selected (the
  default), or **Latest release** under the device, to download and boot the X4 Classic build (`crosspoint-<version>-x4c.bin`) of the
  newest [CrossPoint release](https://github.com/crosspoint-reader/crosspoint-reader/releases).
  Links work too: `?firmware=latest` boots the latest release when the page opens. Browsers
  can't download release files from GitHub (they are served without CORS headers), so the page
  loads the copy the Pages deployment keeps in `firmware/<id>/` (updated on each deploy); `?firmware=<tag>`
  works only for that tag. Served locally, `web/firmware/` is empty unless you fill it with
  `tools/mirror-firmware.sh` the way the workflow does; drop the `-x4c.bin` from the releases page instead.
* **Forks:** the same dropdown loads the latest release of CrossPoint forks:
  [CrossInk](https://github.com/uxjulia/CrossInk) (its `firmware-x4-classic-v<version>.bin`),
  [Witchhunt](https://github.com/jpirnay/witchhunt-reader) (`firmware-x4c.bin`) and
  [CrossPlay](https://github.com/ma-r-s/crossplay). CrossPlay publishes no X4 Classic build, so this
  is its X4 Pro build (`crossplay-<tag>-x4pro-full.bin`), which expects a touchscreen and frontlight
  the emulator doesn't have. Links: `?firmware=crossink`, `?firmware=witchhunt`, `?firmware=crossplay`, or
  `?firmware=crossink:<tag>` (again only the latest tag). **Latest release** under the device reloads
  the latest release of whichever of these is running. To add a fork, add it to `web/firmwares.json`
  (id, name, repository and a regex for its release file). Only ESP32-S3 builds run, so forks that
  build only for the X4 and X3 (ESP32-C3), such as [Inx](https://github.com/obijuankenobiii/inx), can't be added.
* **Firmware:** the app image `firmware.bin` from `pio run -e x4c` (in `.pio/build/x4c/`), or a
  full 16 MB flash dump / `firmware.factory.bin`. Dropping a new firmware keeps the SD card.
* **Stock Xteink firmware** also runs: use the X4 Classic "full package" `.bin` from
  [xteink.com/pages/firmware](https://eu.xteink.com/pages/firmware) (not the X4 one: the X4 and
  X3 use an ESP32-C3). The start screen's firmware dropdown lists the current versions from
  Xteink's API; picking one turns **Load** into **Download**, since Xteink's CDN doesn't allow
  other sites to fetch the file. Drop it in afterwards. On first start it opens a factory menu
  over the language screen; Back closes it.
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
* **Console:** the firmware's serial log (USB-serial-JTAG and UART0).
* **Speed:** runs paced to real time; 2×, 4× and "max" are available. Idle time (the firmware
  waiting for input or the panel) is skipped, so an idle device costs almost no CPU.

### Developing SD-card plugins

Drop a plugin folder, one containing `manifest.json`, `plugin.js` or `device.json`, and it is
copied to `/plugins/<name>/`. Dropping it again replaces the files. Then turn on
**Settings → Connectivity → Plugins** (the setting survives restarts) and open
**Home → Plugins**. Listing, `README.md` display and `device.json` parsing work, and errors
appear in the console (`[PCAT]`). Anything that needs Wi-Fi does not work: catalog browsing and
sign-in, `plugin.js` in the device's web UI, the job queue and event delivery. Queued events
are still written to `<plugin>/events.jsonl`, which you can download from the file list.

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

`--press t:button:secs` holds a button (e.g. `0:power:2.5` to switch the device on, as the web page does);
`--panel-rev 40` makes the panel report a UC8179; `--ram out.pgm` dumps the whole panel RAM;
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
| Peripherals | Interrupt matrix, systimer, timer groups, RTC_CNTL (reset, deep sleep, wake on GPIO), SPI0/1 flash commands (read/write/erase, so NVS works), SHA accelerator (SHA-1/2, register mode), GPIO, UART0, USB-serial-JTAG, RNG, I2C master command engine; other blocks read as plain registers |
| Display | UltraChip UC81xx on GP-SPI2, CPU or GDMA transfers, VER (0x70) reads with panel ID 0x41 (UC8279): resolution/window commands, PSR scan directions, old/new RAM planes, partial refreshes, BUSY timing, and custom-LUT refreshes. For those, the uploaded waveform tables are run per pixel, so grayscale text anti-aliasing and four-tone image pages come out right |
| SD card | DesignWare SDMMC host with IDMAC and an SDHC card model, backed by a sparse in-memory disk with a FAT32 formatter and file writer (`core/src/fat.rs`) |
| I2C devices | PCF8563-style RTC (set from the host clock), CW2017 fuel gauge (87 %), QMI8658 IMU ID |
| Buttons | Up GPIO0, Down GPIO7, Power GPIO3, Left GPIO5, Right GPIO2, Confirm GPIO8, Back GPIO9 (active low) |

Not emulated: Wi-Fi/Bluetooth (the radio is absent, so file transfer over Wi-Fi does not work),
USB mass storage, audio, cycle-accurate timing.

Performance is about 55 MIPS in Chrome and 70–110 MIPS natively. That is well above real time
for CrossPoint, which spends most of its time idle.

## Layout

```
core/      the emulator (Rust, compiled to wasm32-unknown-unknown with a plain C ABI, no bindgen)
  cpu.rs       Xtensa LX7 interpreter          pie.rs     ESP32-S3 SIMD
  bus.rs       memory map, MMU, caches         periph.rs  SoC peripherals
  loader.rs    ROM + image loader              flash.rs   SPI flash / PSRAM commands
  display.rs   e-paper controller + panel      sdmmc.rs   SD host + card
  sha.rs       SHA accelerator
  fat.rs       FAT32 disk                      i2c.rs     I2C bus + devices
  machine.rs   two cores + scheduler           wasm.rs    browser exports
cli/       native runner
web/       the browser UI (index.html, app.js, worker.js) + esp32s3_rom.bin + xtemu.wasm
tools/     mkrom.py (packs the ROM ELF), pie_encodings.py
```

## ROM

`web/esp32s3_rom.bin` is the ESP32-S3 mask ROM, packed by `tools/mkrom.py` from
`esp32s3_rev0_rom.elf` in [espressif/esp-rom-elfs](https://github.com/espressif/esp-rom-elfs).
Espressif publishes it under the Apache License 2.0.
