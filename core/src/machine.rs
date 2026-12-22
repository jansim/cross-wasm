//! The whole device: two Xtensa cores + system bus, with a cycle-based scheduler.

use crate::bus::Sys;
use crate::cpu::{Cpu, PS, VECBASE, WINDOWBASE, WINDOWSTART};
use crate::loader;
use crate::periph::CPU_HZ;

pub const QUANTUM: u32 = 400;

pub struct Machine {
    pub cpus: [Cpu; 2],
    pub sys: Sys,
    pub rom_blob: Vec<u8>,
    pub booted: bool,
    pub halted: Option<String>,
    pub sleeping: bool,
    pub restarts: u32,
    pub idle_cycles: u64,
    /// Register-window return addresses of both cores at the last restart (debugging).
    pub restart_snapshot: Vec<(u32, Vec<u32>)>,
    /// Host touch input (X4 Pro): contact in panel pixels, Home key.
    touch_point: Option<(u32, u32)>,
    home_key: bool,
    /// The loaded firmware is the stock Xteink one, with its first-run setup.
    stock_setup: bool,
}

impl Machine {
    pub fn new(rom_blob: &[u8]) -> Result<Self, String> {
        let mut sys = Sys::new(loader::FLASH_SIZE, 8 << 20);
        loader::load_rom(&mut sys, rom_blob)?;
        Ok(Machine {
            cpus: [Cpu::new(0), Cpu::new(1)],
            sys,
            rom_blob: rom_blob.to_vec(),
            booted: false,
            halted: None,
            sleeping: false,
            restarts: 0,
            idle_cycles: 0,
            restart_snapshot: vec![],
            touch_point: None,
            home_key: false,
            stock_setup: false,
        })
    }

    /// Select the device model. Call before `boot`.
    pub fn set_board(&mut self, board: crate::board::Board) {
        self.sys.p.set_board(board);
    }

    pub fn board(&self) -> crate::board::Board {
        self.sys.p.board
    }

    /// Touch contact in panel pixels (800x480), or None when lifted.
    pub fn set_touch(&mut self, point: Option<(u32, u32)>) {
        self.touch_point = point;
        self.update_touch();
    }

    /// The X4 Pro's capacitive Home key, below the screen.
    pub fn set_home_key(&mut self, down: bool) {
        self.home_key = down;
        self.update_touch();
    }

    fn update_touch(&mut self) {
        let (point, home) = (self.touch_point, self.home_key);
        if let Some(t) = self.sys.p.i2c.touch.as_mut() {
            t.set_input(point, home);
            self.sys.p.irq_dirty = true;
        }
    }

    pub fn load_firmware(&mut self, file: &[u8]) -> Result<(), String> {
        loader::install(&mut self.sys, file)?;
        // the stock firmware's names for its setup screens
        self.stock_setup = file.windows(9).any(|w| w == b"oobe_skip");
        Ok(())
    }

    /// Reset everything except flash, the SD card and RTC slow memory, then boot.
    pub fn reset(&mut self, reason: u32) -> Result<(), String> {
        let flash = std::mem::take(&mut self.sys.flash);
        let rtc_slow = std::mem::take(&mut self.sys.rtc_slow);
        let rtc_fast = std::mem::take(&mut self.sys.rtc_fast);
        let old_p = std::mem::replace(&mut self.sys.p, crate::periph::Periph::new());
        let mut sys = Sys::new(0, 8 << 20);
        sys.flash = flash;
        if reason != 1 {
            sys.rtc_slow = rtc_slow;
            sys.rtc_fast = rtc_fast;
        }
        loader::load_rom(&mut sys, &self.rom_blob)?;
        // carry over persistent peripheral state
        let mut old_p = old_p;
        sys.p.trace = std::mem::take(&mut old_p.trace);
        sys.p.sd.disk = old_p.sd.disk.take();
        sys.p.i2c.rtc_base = old_p.i2c.rtc_base;
        sys.p.display.visible = old_p.display.visible;
        sys.p.display.frame = old_p.display.frame + 1;
        sys.p.gpio_ext = old_p.gpio_ext;
        sys.p.cycles = old_p.cycles;
        sys.p.reset_reason = reason;
        sys.p.log_unknown = old_p.log_unknown;
        sys.p.flash_chip.dirty = old_p.flash_chip.dirty;
        sys.p.set_board(old_p.board);
        self.sys = sys;
        self.cpus = [Cpu::new(0), Cpu::new(1)];
        self.halted = None;
        self.sleeping = false;
        self.boot()
    }

    /// The stock Xteink firmware is loaded and hasn't finished its first-run
    /// setup.
    pub fn setup_pending(&self) -> bool {
        self.stock_setup
            && crate::nvs::find_partition(&self.sys.flash)
                .is_some_and(|(off, size)| crate::nvs::get_u8(&self.sys.flash[off..off + size], "fw", "oobe") != Some(1))
    }

    /// Mark the stock Xteink firmware's first-run setup (OOBE: the factory
    /// menu, language and Bluetooth pairing screens) as done in its NVS, with
    /// English as the language unless one was chosen. The Bluetooth step can't
    /// finish here: there is no radio. Takes effect at the next boot. Returns
    /// false if the flash has no NVS partition with room for the entries.
    pub fn skip_setup(&mut self) -> bool {
        let Some((off, size)) = crate::nvs::find_partition(&self.sys.flash) else { return false };
        let part = &mut self.sys.flash[off..off + size];
        if crate::nvs::get_u8(part, "fw", "lang").is_none() && !crate::nvs::set_u8(part, "fw", "lang", 1) {
            return false;
        }
        let ok = crate::nvs::set_u8(part, "fw", "oobe", 1);
        self.sys.p.flash_chip.dirty = true;
        ok
    }

    pub fn boot(&mut self) -> Result<(), String> {
        let part = loader::boot_partition(&self.sys);
        let info = loader::boot(&mut self.sys, part)?;
        let c = &mut self.cpus[0];
        c.reset();
        c.pc = info.entry;
        c.sr[PS] = 0x0004_0000 | 0x0; // WOE
        c.sr[WINDOWBASE] = 0;
        c.sr[WINDOWSTART] = 1;
        c.sr[VECBASE] = 0x4000_0000;
        c.set_a(1, 0x3FCE_B700);
        c.stalled = false;
        // ROM's ets_printf reaches the console through a putc pointer
        self.cpus[1].stalled = true;
        self.booted = true;
        Ok(())
    }

    fn start_core1(&mut self, pc: u32) {
        let cc = self.cpus[0].ccount;
        let c = &mut self.cpus[1];
        c.reset();
        c.pc = pc;
        c.sr[PS] = 0x0004_0000;
        c.sr[VECBASE] = 0x4000_0000;
        c.set_a(1, 0x3FCE_D700);
        c.stalled = false;
        c.ccount = cc;
        self.sys.p.core1_running = true;
    }

    pub fn sync_irqs(&mut self) {
        let p = &mut self.sys.p;
        if p.irq_dirty {
            p.irq_dirty = false;
            p.update_sources();
            for i in 0..2 {
                let lines = p.cpu_lines(i);
                let c = &mut self.cpus[i];
                if c.int_level != lines {
                    // latch edge-type lines
                    let rising = lines & !c.int_level;
                    c.int_latched |= rising & ((1 << 10) | (1 << 22) | (1 << 28) | (1 << 30));
                    c.int_level = lines & !((1 << 10) | (1 << 22) | (1 << 28) | (1 << 30));
                    c.irq_check = true;
                }
            }
        }
    }

    /// Run for up to `budget` CPU cycles of emulated time. Returns cycles advanced.
    pub fn run(&mut self, budget: u64) -> u64 {
        if !self.booted || self.halted.is_some() {
            return 0;
        }
        let start = self.sys.p.cycles;
        let end = start + budget;
        while self.sys.p.cycles < end {
            if self.sleeping {
                // deep sleep: time passes until a wake button
                self.sys.p.cycles = end;
                break;
            }
            if self.sys.p.light_sleep {
                if !self.light_sleep_step(end) {
                    break;
                }
                if self.sys.p.light_sleep {
                    continue;
                }
            }
            let q = QUANTUM;
            let mut all_idle = true;
            for i in 0..2 {
                if self.cpus[i].stalled {
                    continue;
                }
                let mut done = 0;
                while done < q {
                    let n = self.cpus[i].run(&mut self.sys, q - done);
                    done += n;
                    self.sync_irqs();
                    let c = &mut self.cpus[i];
                    if c.waiting || c.stalled {
                        if c.irq_check && c.waiting && n > 0 {
                            // an interrupt may wake it right away
                            continue;
                        }
                        c.advance_idle(q - done);
                        break;
                    }
                    if n == 0 {
                        break;
                    }
                }
                let c = &self.cpus[i];
                if done >= q || !c.waiting {
                    all_idle = false;
                }
            }
            self.sys.p.cycles += q as u64;
            self.sys.p.tick();
            self.sync_irqs();
            if self.sys.p.core1_start.is_some() {
                // the ROM on core1 spins until the boot address register is set
                let pc = self.sys.p.get(0x600C_0004);
                if pc != 0 {
                    self.sys.p.core1_start = None;
                    self.start_core1(pc);
                    all_idle = false;
                }
            }
            if let Some(reason) = self.sys.p.restart_req.take() {
                self.restart_snapshot = self
                    .cpus
                    .iter()
                    .map(|c| {
                        let wb = c.sr[72] as usize;
                        let a0s = (0..16).map(|k| c.phys[((wb + 16 - k) % 16) * 4] | 0).collect();
                        let mut a0s: Vec<u32> = a0s;
                        for e in &c.exc_log {
                            a0s.push(0xEEEE_0000 | e.0);
                            a0s.push(e.1);
                            a0s.push(e.2);
                        }
                        (c.pc, a0s)
                    })
                    .collect();
                self.restarts += 1;
                if let Err(e) = self.reset(reason) {
                    self.halted = Some(e);
                    break;
                }
                continue;
            }
            if self.sys.p.sleep_req {
                self.sys.p.sleep_req = false;
                self.sleeping = true;
                let pcs = format!("sleep requested: core0 pc {:08x} core1 pc {:08x} wake_ena {:x} ext1 {:08x} ext0 {:08x}", self.cpus[0].pc, self.cpus[1].pc, self.sys.p.get(0x6000_803C) >> 15, self.sys.p.get(0x6000_80E0), self.sys.p.get(0x6000_84BC));
                self.sys.p.trace.push(pcs);
                continue;
            }
            if all_idle {
                // fast-forward to the next event
                let mut d = self.sys.p.cycles_to_next_event();
                for c in &self.cpus {
                    if !c.stalled {
                        d = d.min(c.cycles_to_ccompare() as u64);
                    }
                }
                let d = d.min(end.saturating_sub(self.sys.p.cycles)).min(CPU_HZ);
                if d > q as u64 {
                    let skip = d - q as u64;
                    self.sys.p.cycles += skip;
                    self.idle_cycles += skip;
                    for c in self.cpus.iter_mut() {
                        if !c.stalled {
                            c.advance_idle(skip as u32);
                        }
                    }
                    self.sys.p.tick();
                    self.sync_irqs();
                }
            }
        }
        self.sys.p.cycles - start
    }

    /// Light sleep: the cores are halted (RAM and peripherals keep their state) until an
    /// enabled wakeup source fires, then `rtc_sleep_start()` sees SLP_WAKEUP in INT_RAW and
    /// returns. Advances time towards `end`; returns false if the budget ran out asleep.
    fn light_sleep_step(&mut self, end: u64) -> bool {
        let p = &mut self.sys.p;
        let ena = (p.get(0x6000_803C) >> 15) & 0x1_ffff;
        const GPIO: u32 = 1 << 2;
        const TIMER: u32 = 1 << 3;
        let alarm = if ena & TIMER != 0 { p.rtc_alarm_cycle() } else { None };
        let cause = if ena & GPIO != 0 && p.gpio_wakeup_pending() {
            GPIO
        } else if alarm.is_some_and(|t| t <= p.cycles) {
            TIMER
        } else if ena & (GPIO | TIMER) == 0 || (ena & GPIO == 0 && alarm.is_none()) {
            // no source we can deliver: reject the sleep rather than hang
            p.light_sleep = false;
            let raw = p.get(0x6000_8044);
            p.set(0x6000_8044, raw | 2);
            return true;
        } else {
            0
        };
        if cause != 0 {
            p.light_sleep = false;
            let raw = p.get(0x6000_8044);
            p.set(0x6000_8044, raw | 1);
            p.set(0x6000_8130, cause);
            return true;
        }
        let target = alarm.unwrap_or(u64::MAX).min(end).min(p.cycles + CPU_HZ);
        let skip = target.saturating_sub(p.cycles);
        p.cycles += skip;
        self.idle_cycles += skip;
        for c in self.cpus.iter_mut() {
            if !c.stalled {
                c.advance_idle(skip as u32);
            }
        }
        self.sys.p.tick();
        self.sync_irqs();
        self.sys.p.cycles < end
    }

    /// Set the level of an external GPIO input (buttons are active-low).
    pub fn set_gpio_input(&mut self, pin: u32, high: bool) {
        if high {
            self.sys.p.gpio_ext |= 1 << pin;
        } else {
            self.sys.p.gpio_ext &= !(1u64 << pin);
        }
        self.sys.p.gpio_update();
        self.sys.p.irq_dirty = true;
        if self.sleeping && !high {
            self.wake(pin);
        }
    }

    /// A button went down during deep sleep. If the firmware armed EXT0/EXT1
    /// wakeup, only those pins wake it, and the wakeup cause (and the EXT1
    /// status) read after the restart say which one: firmware such as the stock
    /// Xteink one goes straight back to sleep after an unexplained wake. Without
    /// either source armed any button wakes the device, with no cause.
    fn wake(&mut self, pin: u32) {
        const RTC_CNTL: u32 = 0x6000_8000;
        const EXT0: u32 = 1 << 0;
        const EXT1: u32 = 1 << 1;
        let p = &self.sys.p;
        let ena = p.get(RTC_CNTL + 0x3C) >> 15; // WAKEUP_STATE: WAKEUP_ENA
        let ext1_sel = p.get(RTC_CNTL + 0xE0) & 0x3F_FFFF; // EXT_WAKEUP1: SEL (RTC GPIO n = GPIO n)
        let (cause, ext1_status) = if ena & EXT1 != 0 && pin < 22 && ext1_sel & (1 << pin) != 0 {
            (EXT1, 1 << pin)
        } else if ena & EXT0 != 0 {
            (EXT0, 0)
        } else if ena & EXT1 != 0 {
            return; // not one of the armed pins
        } else {
            (0, 0)
        };
        self.sleeping = false;
        if let Err(e) = self.reset(5) {
            self.halted = Some(e);
            return;
        }
        self.sys.p.set(RTC_CNTL + 0x130, cause); // SLP_WAKEUP_CAUSE
        self.sys.p.set(RTC_CNTL + 0xE4, ext1_status); // EXT_WAKEUP1_STATUS
    }

    /// Insert a freshly formatted, empty FAT32 card of `mib` MiB.
    pub fn sd_format(&mut self, mib: u32) {
        let mut d = crate::fat::Disk::new(mib * 2048);
        crate::fat::mkfs(&mut d, "CROSSPOINT");
        self.sys.p.sd.disk = Some(d);
    }

    /// Use a raw card image.
    pub fn sd_image(&mut self, img: &[u8]) {
        self.sys.p.sd.disk = Some(crate::fat::Disk::from_image(img));
    }

    pub fn sd_eject(&mut self) {
        self.sys.p.sd.disk = None;
    }

    /// Copy a file onto the card (inserting a blank card if needed).
    pub fn sd_write_file(&mut self, path: &str, data: &[u8]) -> Result<(), String> {
        if self.sys.p.sd.disk.is_none() {
            self.sd_format(2048);
        }
        let disk = self.sys.p.sd.disk.as_mut().unwrap();
        let mut fat = crate::fat::Fat::open(disk).ok_or("card is not FAT32")?;
        fat.write_file(disk, path, data)
    }

    pub fn sd_list(&self) -> Vec<(String, u32)> {
        let Some(disk) = self.sys.p.sd.disk.as_ref() else { return vec![] };
        crate::fat::Fat::open(disk).map(|f| f.list(disk)).unwrap_or_default()
    }

    pub fn sd_read_file(&self, path: &str) -> Option<Vec<u8>> {
        let disk = self.sys.p.sd.disk.as_ref()?;
        crate::fat::Fat::open(disk)?.read_file(disk, path)
    }

    /// Entries of one directory of the card: (name, size, is a directory).
    pub fn sd_list_dir(&self, path: &str) -> Option<Vec<(String, u32, bool)>> {
        let disk = self.sys.p.sd.disk.as_ref()?;
        crate::fat::Fat::open(disk)?.list_dir(disk, path)
    }

    /// Create a directory and its missing parents; true when it exists afterwards.
    pub fn sd_mkdir(&mut self, path: &str) -> bool {
        let Some(disk) = self.sys.p.sd.disk.as_mut() else { return false };
        crate::fat::Fat::open(disk).is_some_and(|mut f| f.mkdir(disk, path))
    }

    /// Delete a file or a directory tree; false when there is no such path.
    pub fn sd_remove(&mut self, path: &str) -> bool {
        let Some(disk) = self.sys.p.sd.disk.as_mut() else { return false };
        crate::fat::Fat::open(disk).is_some_and(|mut f| f.remove(disk, path))
    }

    /// Set the RTC to a Unix time (seconds).
    pub fn set_time(&mut self, unix: i64) {
        let now = (self.sys.p.cycles / crate::periph::CPU_HZ) as i64;
        self.sys.p.i2c.rtc_base = unix - now;
    }

    pub fn take_console(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.sys.p.console)
    }
}
