//! MMIO peripherals of the ESP32-S3 (the subset the firmware needs).

use crate::bus::Sys;

pub const CPU_HZ: u64 = 240_000_000;
/// CPU cycles per systimer tick (16 MHz).
pub const ST_DIV: u64 = 15;

// Interrupt sources
pub const SRC_GPIO: usize = 16;
pub const SRC_SPI2: usize = 21;
pub const SRC_UART0: usize = 27;
pub const SRC_SDIO_HOST: usize = 30;
pub const SRC_I2C0: usize = 42;
pub const SRC_TG0_T0: usize = 50;
pub const SRC_TG0_T1: usize = 51;
pub const SRC_TG1_T0: usize = 53;
pub const SRC_SYSTIMER0: usize = 57;
pub const SRC_FROM_CPU0: usize = 79;
pub const SRC_USB_JTAG: usize = 96;
pub const NSRC: usize = 99;

pub const BASE: u32 = 0x6000_0000;

/// Button GPIOs (the web page and CLI use the same pins on both boards): Up 0,
/// Right 2, Power 3, Left 5, Down 7, Confirm 8, Back 9.
pub const BUTTON_PINS: u64 = 1 << 0 | 1 << 2 | 1 << 3 | 1 << 5 | 1 << 7 | 1 << 8 | 1 << 9;

#[derive(Default, Clone, Copy, Debug)]
pub struct StTarget {
    pub target: u64,
    pub period: u64,
    pub periodic: bool,
    pub unit: usize,
    pub armed: bool,
}

pub struct Periph {
    pub regs: Vec<u32>,
    pub cycles: u64,
    pub cur_pc: [u32; 2],
    pub last_read: [u32; 2],
    pub console: Vec<u8>,
    pub uart: Vec<u8>,
    pub src_level: [bool; NSRC],
    pub irq_dirty: bool,
    pub core1_start: Option<u32>,
    pub core1_running: bool,
    pub restart_req: Option<u32>,
    pub reset_reason: u32,
    // systimer
    pub st_offset: [i64; 2],
    pub st_latched: [u64; 2],
    pub st_t: [StTarget; 3],
    pub st_int_raw: u32,
    // timer groups: per group, per timer: (offset value, last config)
    pub tg_latched: [[u64; 2]; 2],
    pub tg_base: [[(u64, u64); 2]; 2], // (cycle at load, value at load)
    pub tg_int_raw: [u32; 2],
    // gpio
    pub gpio_out: u64,
    pub gpio_en: u64,
    pub gpio_ext: u64,
    pub gpio_status: u64,
    pub gpio_last_in: u64,
    // usb serial jtag
    pub usj_int_raw: u32,
    pub usj_rx: std::collections::VecDeque<u8>,
    pub uart_rx: std::collections::VecDeque<u8>,
    pub unknown_reads: std::collections::HashSet<u32>,
    pub log_unknown: bool,
    pub trace: Vec<String>,
    pub spi_w: [[u32; 16]; 4],
    pub display: crate::display::Panel,
    pub sd: crate::sdmmc::SdHost,
    pub i2c: crate::i2c::I2cBus,
    pub rng: u64,
    pub sleep_req: bool,
    /// In light sleep: both cores halted until a wakeup source fires.
    pub light_sleep: bool,
    pub flash_chip: crate::flash::FlashChip,
    pub board: crate::board::Board,
}

impl Periph {
    pub fn new() -> Self {
        let mut p = Periph {
            regs: vec![0; crate::bus::MMIO_SIZE / 4],
            cycles: 0,
            cur_pc: [0; 2],
            last_read: [0; 2],
            console: Vec::new(),
            uart: Vec::new(),
            src_level: [false; NSRC],
            irq_dirty: true,
            core1_start: None,
            core1_running: false,
            restart_req: None,
            reset_reason: 1,
            st_offset: [0; 2],
            st_latched: [0; 2],
            st_t: [StTarget::default(); 3],
            st_int_raw: 0,
            tg_latched: [[0; 2]; 2],
            tg_base: [[(0, 0); 2]; 2],
            tg_int_raw: [0; 2],
            gpio_out: 0,
            gpio_en: 0,
            gpio_ext: !0u64,
            gpio_status: 0,
            gpio_last_in: !0u64,
            usj_int_raw: 0,
            usj_rx: Default::default(),
            uart_rx: Default::default(),
            unknown_reads: Default::default(),
            log_unknown: false,
            trace: Vec::new(),
            spi_w: [[0; 16]; 4],
            display: crate::display::Panel::new(),
            sd: crate::sdmmc::SdHost::new(),
            i2c: crate::i2c::I2cBus::new(),
            rng: 0x1234_5678_9abc_def1,
            sleep_req: false,
            light_sleep: false,
            flash_chip: Default::default(),
            board: Default::default(),
        };
        p.init_regs();
        p
    }

    fn init_regs(&mut self) {
        // SYSTEM
        self.set(0x600C_0000, 0x1); // core1 runstall
        self.set(0x600C_0060, 40 << 12 | 1 << 10); // SYSCLK_CONF: xtal 40MHz
        self.set(0x600C_0010, 0x6); // cpu per conf: 240 MHz, PLL 480
        // RTC_CNTL
        self.set(0x6000_8034, 0);
        // efuse: MAC + chip info
        self.set(0x6000_7044, 0xa1b2_c3d4);
        self.set(0x6000_7048, 0x0000_7cdf);
        // EFUSE_RD_MAC_SPI_SYS_3: wafer version etc. leave 0
        // SPI1 / SPI0 defaults
        self.set(0x6000_2018, 0x8000_0000); // USER: command
        // USB serial jtag: EP1_CONF in-ep free
        self.set(0x6003_8004, 0x2);
        // I2C / misc date regs
    }

    #[inline]
    pub fn get(&self, addr: u32) -> u32 {
        self.regs[((addr - BASE) >> 2) as usize]
    }
    #[inline]
    pub fn set(&mut self, addr: u32, v: u32) {
        self.regs[((addr - BASE) >> 2) as usize] = v;
    }

    pub fn st_count(&self, unit: usize) -> u64 {
        ((self.cycles / ST_DIV) as i64 + self.st_offset[unit]) as u64
    }

    pub fn rand(&mut self) -> u32 {
        // xorshift64*
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        (x.wrapping_mul(0x2545F4914F6CDD1D) >> 32) as u32
    }

    /// Level of each pad that nothing drives: what its IO_MUX pull resistor gives
    /// (FUN_WPU, bit 8: high; otherwise low, as a pull-down or a floating CMOS input
    /// that firmware reads with no pull settles).
    fn gpio_pulls(&self) -> u64 {
        let mut v = 0u64;
        for pin in 0..49u32 {
            if self.get(0x6000_9004 + 4 * pin) & (1 << 8) != 0 {
                v |= 1 << pin;
            }
        }
        v
    }

    /// Select the device model: pin map and the devices on the I2C bus.
    pub fn set_board(&mut self, board: crate::board::Board) {
        self.board = board;
        self.display.pins = board.panel_pins();
        self.display.bitbang = board == crate::board::Board::X4Pro;
        self.i2c.set_board(board);
    }

    pub fn gpio_in(&self) -> u64 {
        // Pads the board drives from outside: the buttons (pulled up on the board,
        // low while pressed), plus the panel's BUSY_N, its SDA during a read and the
        // touch INT below. Every other input pad reads its pull, so a charger STAT
        // line (GPIO21, no charger attached) or an unused pad reads as it would on
        // the device.
        let mut ext = (self.gpio_ext & BUTTON_PINS) | (self.gpio_pulls() & !BUTTON_PINS);
        // display BUSY_N (UC8279: low while busy)
        let busy = 1u64 << self.display.pins.busy;
        if self.display.busy(self.cycles) {
            ext &= !busy;
        } else {
            ext |= busy;
        }
        // controller-driven SDA during a bit-banged read
        if let Some(b) = self.display.sda_out {
            let sda = 1u64 << self.display.pins.mosi;
            ext = if b { ext | sda } else { ext & !sda };
        }
        // touch INT (held low while a report is pending)
        if let Some(t) = &self.i2c.touch {
            if !t.int_high() {
                ext &= !(1u64 << crate::board::TOUCH_INT);
            }
        }
        (self.gpio_out & self.gpio_en) | (ext & !self.gpio_en)
    }

    /// Re-evaluate GPIO edge interrupts.
    pub fn gpio_update(&mut self) {
        let now = self.gpio_in();
        let prev = self.gpio_last_in;
        self.gpio_last_in = now;
        let mut st = self.gpio_status;
        for pin in 0..49u32 {
            let cfg = self.get(0x6000_4074 + 4 * pin);
            let ty = (cfg >> 7) & 7;
            if ty == 0 {
                continue;
            }
            let b = 1u64 << pin;
            let cur = now & b != 0;
            let old = prev & b != 0;
            let hit = match ty {
                1 => cur && !old,
                2 => !cur && old,
                3 => cur != old,
                4 => !cur,
                5 => cur,
                _ => false,
            };
            if hit {
                st |= b;
            }
        }
        if st != self.gpio_status {
            self.gpio_status = st;
            self.irq_dirty = true;
        }
    }

    pub fn update_sources(&mut self) {
        // GPIO: interrupt if any enabled pin has status
        let mut gpio_irq = false;
        let mut s = self.gpio_status;
        while s != 0 {
            let pin = s.trailing_zeros();
            s &= s - 1;
            let cfg = self.get(0x6000_4074 + 4 * pin);
            if (cfg >> 13) & 0x1f != 0 {
                gpio_irq = true;
            }
        }
        self.src_level[SRC_GPIO] = gpio_irq;
        // systimer
        let ena = self.get(0x6002_3064);
        for i in 0..3 {
            self.src_level[SRC_SYSTIMER0 + i] = (self.st_int_raw & ena) & (1 << i) != 0;
        }
        // timer groups
        for g in 0..2 {
            let ena = self.get(0x6001_F070 + 0x1000 * g as u32);
            let st = self.tg_int_raw[g] & ena;
            let base = if g == 0 { SRC_TG0_T0 } else { SRC_TG1_T0 };
            self.src_level[base] = st & 1 != 0;
            self.src_level[base + 1] = st & 2 != 0;
        }
        // cross-core
        for i in 0..4 {
            self.src_level[SRC_FROM_CPU0 + i] = self.get(0x600C_0030 + 4 * i as u32) & 1 != 0;
        }
        // usb serial jtag
        let ena = self.get(0x6003_8010);
        self.src_level[SRC_USB_JTAG] = self.usj_int_raw & ena != 0;
        // uart0
        let ena = self.get(0x6000_000C);
        let raw = self.uart_int_raw();
        self.src_level[SRC_UART0] = raw & ena != 0;
        // sdmmc
        self.src_level[SRC_SDIO_HOST] = self.sd.irq();
        // i2c
        let ena = self.get(0x6001_3000 + 0x28);
        self.src_level[SRC_I2C0] = self.i2c.int_raw & ena != 0;
        // spi2
        let ena = self.get(0x6002_4034);
        self.src_level[SRC_SPI2] = self.get(0x6002_403C) & ena != 0;
    }

    pub fn uart_int_raw(&self) -> u32 {
        let mut raw = self.get(0x6000_0004) | 0x2; // TXFIFO_EMPTY always
        if !self.uart_rx.is_empty() {
            raw |= 0x1; // RXFIFO_FULL (threshold)
            raw |= 1 << 8; // RXFIFO_TOUT
        }
        raw
    }

    /// Levels of CPU interrupt lines for a core, from the interrupt matrix.
    pub fn cpu_lines(&self, core: usize) -> u32 {
        let base = if core == 0 { 0x600C_2000 } else { 0x600C_2800 };
        let mut lines = 0u32;
        for (src, &lvl) in self.src_level.iter().enumerate() {
            if lvl {
                let m = self.get(base + 4 * src as u32) & 0x1f;
                // 6, 7, 11, 15, 16, 29 are internal interrupts; mapping there disables the source
                if !matches!(m, 6 | 7 | 11 | 15 | 16 | 29) {
                    lines |= 1 << m;
                }
            }
        }
        lines
    }

    /// Check timer alarms; returns true if any interrupt state changed.
    pub fn tick(&mut self) {
        // systimer alarms
        let conf = self.get(0x6002_3000);
        for i in 0..3 {
            let t = self.st_t[i];
            if !t.armed || conf & (1 << (24 - i)) == 0 {
                continue;
            }
            let cnt = self.st_count(t.unit);
            if cnt >= t.target {
                self.st_int_raw |= 1 << i;
                self.irq_dirty = true;
                if t.periodic && t.period > 0 {
                    let mut nt = t.target + t.period;
                    if nt <= cnt {
                        nt = cnt + t.period;
                    }
                    self.st_t[i].target = nt;
                } else {
                    self.st_t[i].armed = false;
                }
            }
        }
        // timer group alarms
        for g in 0..2 {
            for ti in 0..2 {
                let base = 0x6001_F000 + 0x1000 * g as u32 + 0x24 * ti as u32;
                let cfg = self.get(base);
                if cfg & (1 << 31) == 0 || cfg & (1 << 10) == 0 {
                    continue;
                }
                let v = self.tg_value(g, ti);
                let alarm = (self.get(base + 0x10) as u64) | ((self.get(base + 0x14) as u64) << 32);
                if v >= alarm {
                    self.tg_int_raw[g] |= 1 << ti;
                    self.irq_dirty = true;
                    if cfg & (1 << 29) != 0 {
                        // autoreload
                        let load = (self.get(base + 0x18) as u64) | ((self.get(base + 0x1c) as u64) << 32);
                        self.tg_base[g][ti] = (self.cycles, load);
                    } else {
                        self.set(base, cfg & !(1 << 10));
                    }
                }
            }
        }
        self.gpio_update();
        if self.display.tick(self.cycles) {
            self.gpio_update();
        }
        let now = self.cycles;
        if self.i2c.touch.as_mut().is_some_and(|t| t.tick(now)) {
            self.gpio_update();
        }
    }

    pub fn tg_value(&self, g: usize, ti: usize) -> u64 {
        let base = 0x6001_F000 + 0x1000 * g as u32 + 0x24 * ti as u32;
        let cfg = self.get(base);
        let div = ((cfg >> 13) & 0xffff) as u64;
        let div = if div == 0 { 65536 } else { div };
        let (c0, v0) = self.tg_base[g][ti];
        if cfg & (1 << 31) == 0 {
            return v0;
        }
        // APB = 80 MHz -> 3 cpu cycles per APB tick
        let ticks = (self.cycles - c0) / 3 / div;
        if cfg & (1 << 30) != 0 {
            v0.wrapping_add(ticks)
        } else {
            v0.wrapping_sub(ticks)
        }
    }

    /// CPU cycle at which the RTC main timer alarm (SLP_TIMER0/1) fires, if armed.
    pub fn rtc_alarm_cycle(&self) -> Option<u64> {
        let hi = self.get(0x6000_8008);
        if hi & (1 << 16) == 0 {
            return None;
        }
        let target = self.get(0x6000_8004) as u64 | ((hi as u64 & 0xffff) << 32);
        // the RTC time counter (TIME_LOW0/HIGH0) runs at 136 kHz
        Some(((target as u128 * CPU_HZ as u128 + 135_999) / 136_000) as u64)
    }

    /// A pin armed as a light-sleep wakeup source (GPIO_PINn.WAKEUP_ENABLE) is at its level.
    pub fn gpio_wakeup_pending(&self) -> bool {
        let lvl = self.gpio_in();
        (0..49u32).any(|pin| {
            let cfg = self.get(0x6000_4074 + 4 * pin);
            let high = lvl & (1u64 << pin) != 0;
            cfg & (1 << 10) != 0 && matches!(((cfg >> 7) & 7, high), (4, false) | (5, true))
        })
    }

    /// Cycles until the next timer event (for idle fast-forward).
    pub fn cycles_to_next_event(&self) -> u64 {
        let mut best = u64::MAX;
        let conf = self.get(0x6002_3000);
        for i in 0..3 {
            let t = self.st_t[i];
            if !t.armed || conf & (1 << (24 - i)) == 0 {
                continue;
            }
            let cnt = self.st_count(t.unit);
            let d = if t.target > cnt { (t.target - cnt) * ST_DIV } else { 1 };
            best = best.min(d);
        }
        for g in 0..2 {
            for ti in 0..2 {
                let base = 0x6001_F000 + 0x1000 * g as u32 + 0x24 * ti as u32;
                let cfg = self.get(base);
                if cfg & (1 << 31) == 0 || cfg & (1 << 10) == 0 {
                    continue;
                }
                let div = ((cfg >> 13) & 0xffff) as u64;
                let div = if div == 0 { 65536 } else { div };
                let v = self.tg_value(g, ti);
                let alarm = (self.get(base + 0x10) as u64) | ((self.get(base + 0x14) as u64) << 32);
                let d = if alarm > v { (alarm - v) * div * 3 } else { 1 };
                best = best.min(d);
            }
        }
        if let Some(d) = self.display.cycles_to_event(self.cycles) {
            best = best.min(d);
        }
        if let Some(d) = self.i2c.touch.as_ref().and_then(|t| t.cycles_to_event(self.cycles)) {
            best = best.min(d);
        }
        best
    }

    pub fn note_unknown(&mut self, addr: u32, w: bool, v: u32) {
        if self.log_unknown && self.unknown_reads.insert(addr | if w { 1 } else { 0 }) {
            self.trace.push(format!(
                "mmio {} {:08x} {} (pc {:08x})",
                if w { "W" } else { "R" },
                addr,
                if w { format!("<- {:08x}", v) } else { String::new() },
                self.cur_pc[0]
            ));
        }
    }
}

pub fn read(sys: &mut Sys, core: usize, a: u32) -> u32 {
    let p = &mut sys.p;
    p.last_read[core] = a;
    let base = a & !0xfff;
    let off = a & 0xfff;
    match base {
        // UART0
        0x6000_0000 => match off {
            0x00 => p.uart_rx.pop_front().map(|b| b as u32).unwrap_or(0),
            0x04 => p.uart_int_raw(),
            0x08 => p.uart_int_raw() & p.get(0x6000_000C),
            0x1C => (p.uart_rx.len() as u32) & 0x3ff,
            _ => p.get(a),
        },
        // SPI1 (flash)
        0x6000_2000 => crate::flash::spi1_read(sys, off),
        // GPIO
        0x6000_4000 => match off {
            0x04 => p.gpio_out as u32,
            0x10 => (p.gpio_out >> 32) as u32,
            0x20 => p.gpio_en as u32,
            0x2C => (p.gpio_en >> 32) as u32,
            0x38 => 0x8, // strapping: SPI boot
            0x3C => p.gpio_in() as u32,
            0x40 => (p.gpio_in() >> 32) as u32,
            0x44 | 0x5C | 0x68 if off != 0x68 => p.gpio_status as u32,
            0x50 | 0x68 => (p.gpio_status >> 32) as u32,
            _ => p.get(a),
        },
        // EFUSE
        0x6000_7000 => match off {
            0x1D0 => 1,         // STATUS: idle
            0x1D4 => 0,         // CMD (self clearing)
            0x1FC => 0x2007_2000, // date
            _ => p.get(a),
        },
        // RTC_CNTL
        0x6000_8000 => match off {
            0x0C => p.get(a) | (1 << 30), // TIME_UPDATE: TIME_VALID
            0x10 | 0x14 => {
                let t = p.cycles as u128 * 136_000 / CPU_HZ as u128;
                if off == 0x10 { t as u32 } else { (t >> 32) as u32 & 0xffff }
            }
            0x38 => {
                let r = p.reset_reason;
                r | (r << 6) | (p.get(a) & !0xfff)
            }
            0x3C => p.get(a) & !(1 << 16), // wakeup state
            0xD0 => (1 << 27) | (1 << 19) | p.get(a), // LOW_POWER_ST: main state idle, rdy for wakeup
            // SENS (SAR ADC): conversions complete instantly with a mid-scale value
            0x80C | 0x830 => (p.get(a) & !0x1_ffff) | (1 << 16) | 2048,
            0x89C => p.get(a) | (1 << 31),
            // SAR_TSENS_CTRL: temperature sensor reading always ready, about 25 °C
            0x850 => (p.get(a) & !0x1ff) | (1 << 8) | 104,
            _ => p.get(a),
        },
        // Radio PHY block: its calibration loop waits for bit 16 here.
        0x6000_6000 => match off {
            0x174 => p.get(a) | (1 << 16),
            _ => p.get(a),
        },
        // Wi-Fi MAC: its start-up waits for bit 0 here.
        0x6003_3000 => match off {
            0xD14 => p.get(a) | 1,
            _ => p.get(a),
        },
        // Radio power/clock block: the Wi-Fi driver waits for state 2 here.
        0x6003_A000 => match off {
            0x4C => 2,
            _ => p.get(a),
        },
        // I2C analog master (regi2c): pretend calibration done
        0x6000_E000 => match off {
            0x40 => p.get(a) | (1 << 24), // ANA_CONF0: BBPLL_CAL_DONE
            // The radio PHY's calibration waits for bit 24 here.
            0x4C => p.get(a) | (1 << 24),
            // The radio PHY's peak detectors (ROM rom_pkdet_vol_start) wait for
            // their three done flags here.
            0x50 => p.get(a) | (7 << 24),
            _ => p.get(a),
        },
        // I2C0
        0x6001_3000 => crate::i2c::read(p, off),
        // TIMG0/1
        0x6001_F000 | 0x6002_0000 => {
            let g = if base == 0x6001_F000 { 0 } else { 1 };
            match off {
                0x04 | 0x08 | 0x28 | 0x2c => {
                    let ti = if off < 0x24 { 0 } else { 1 };
                    let v = p.tg_latched[g][ti];
                    if off == 0x04 || off == 0x28 { v as u32 } else { (v >> 32) as u32 }
                }
                0x0c | 0x30 => 0,
                0x68 => p.get(a) | (1 << 15), // RTC cali ready
                0x6c => {
                    // cali value: XTAL cycles for N slow clock cycles (136kHz slow clock)
                    let n = ((p.get(base + 0x68) >> 16) & 0x7fff) as u64;
                    let v = n * 40_000_000 / 136_000;
                    (v as u32) << 7
                }
                0x74 => p.tg_int_raw[g],
                0x78 => p.tg_int_raw[g] & p.get(base + 0x70),
                _ => p.get(a),
            }
        }
        // SYSTIMER
        0x6002_3000 => match off {
            0x04 | 0x08 => p.get(a) | (1 << 29), // value valid
            0x40 => (p.st_latched[0] >> 32) as u32,
            0x44 => p.st_latched[0] as u32,
            0x48 => (p.st_latched[1] >> 32) as u32,
            0x4c => p.st_latched[1] as u32,
            0x68 => p.st_int_raw,
            0x70 => p.st_int_raw & p.get(0x6002_3064),
            0x74 | 0x7c | 0x84 => p.st_t[((off - 0x74) / 8) as usize].target as u32,
            0x78 | 0x80 | 0x88 => (p.st_t[((off - 0x78) / 8) as usize].target >> 32) as u32,
            _ => p.get(a),
        },
        // SPI2 (display)
        0x6002_4000 => match off {
            0x00 => p.get(a) & !(1 << 24),
            0x98..=0xD4 => p.spi_w[2][((off - 0x98) / 4) as usize],
            _ => p.get(a),
        },
        // SDMMC
        0x6002_8000 => {
            let v = p.sd.read(off, p.cycles);
            v
        }
        crate::sha::BASE => crate::sha::read(p, off),
        // RNG lives at 0x6003507C
        0x6003_5000 if off == 0x07C => p.rand(),
        // USB serial JTAG
        0x6003_8000 => match off {
            0x00 => p.usj_rx.pop_front().map(|b| b as u32).unwrap_or(0),
            0x04 => {
                let mut v = 0x2; // in ep data free
                if !p.usj_rx.is_empty() {
                    v |= 0x4;
                }
                v
            }
            0x08 => p.usj_int_raw,
            0x0C => p.usj_int_raw & p.get(0x6003_8010),
            // SOF frame number. No USB host is attached (the device runs on its
            // battery), so it never advances: firmware that reads an advancing
            // counter as a cable (CrossInk) would treat power-on as "plugged in"
            // and go back to sleep. Output still reaches the console.
            0x24 => 0,
            _ => p.get(a),
        },
        // SYSTEM
        0x600C_0000 => p.get(a),
        // Interrupt matrix
        0x600C_2000 => {
            let o = off & 0x7ff;
            if (0x18C..0x19C).contains(&o) {
                let core = if off >= 0x800 { 1 } else { 0 };
                let _ = core;
                let w = ((o - 0x18C) / 4) as usize;
                let mut v = 0u32;
                for b in 0..32 {
                    let s = w * 32 + b;
                    if s < NSRC && p.src_level[s] {
                        v |= 1 << b;
                    }
                }
                v
            } else {
                p.get(a)
            }
        }
        // EXTMEM (cache): make all "done" bits read as set
        0x600C_4000 => match off {
            // freeze: DONE follows ENA
            0x150 | 0x154 => (p.get(a) & !4) | ((p.get(a) & 1) << 2),
            _ => p.get(a) | extmem_done_bits(off),
        },
        _ => {
            let v = p.get(a);
            p.note_unknown(a, false, 0);
            let _ = core;
            v
        }
    }
}

fn extmem_done_bits(off: u32) -> u32 {
    match off {
        // *_DONE bits, generated from extmem_reg.h
        0x1C => 0x4,
        0x28 => 0x8,
        0x34 => 0x2,
        0x40 => 0x2,
        0x4C => 0x8,
        0x7C => 0x4,
        0x88 => 0x2,
        0x94 => 0x2,
        0xA0 => 0x8,
        0x130 => 0x1001, // CACHE_STATE: icache/dcache idle
        _ => 0,
    }
}

pub fn write(sys: &mut Sys, core: usize, a: u32, v: u32) {
    let base = a & !0xfff;
    let off = a & 0xfff;
    match base {
        0x6000_0000 => {
            let p = &mut sys.p;
            match off {
                0x00 => p.uart.push(v as u8),
                0x10 => {
                    // INT_CLR
                    let r = p.get(0x6000_0004) & !v;
                    p.set(0x6000_0004, r);
                    p.irq_dirty = true;
                }
                0x0C => {
                    p.set(a, v);
                    p.irq_dirty = true;
                }
                _ => p.set(a, v),
            }
        }
        0x6000_2000 => crate::flash::spi1_write(sys, off, v),
        0x6000_4000 => {
            let p = &mut sys.p;
            match off {
                0x04 => p.gpio_out = (p.gpio_out & !0xffff_ffff) | v as u64,
                0x08 => p.gpio_out |= v as u64,
                0x0C => p.gpio_out &= !(v as u64),
                0x10 => p.gpio_out = (p.gpio_out & 0xffff_ffff) | ((v as u64) << 32),
                0x14 => p.gpio_out |= (v as u64) << 32,
                0x18 => p.gpio_out &= !((v as u64) << 32),
                0x20 => p.gpio_en = (p.gpio_en & !0xffff_ffff) | v as u64,
                0x24 => p.gpio_en |= v as u64,
                0x28 => p.gpio_en &= !(v as u64),
                0x2C => p.gpio_en = (p.gpio_en & 0xffff_ffff) | ((v as u64) << 32),
                0x30 => p.gpio_en |= (v as u64) << 32,
                0x34 => p.gpio_en &= !((v as u64) << 32),
                0x44 => p.gpio_status = (p.gpio_status & !0xffff_ffff) | v as u64,
                0x48 => p.gpio_status |= v as u64,
                0x4C => p.gpio_status &= !(v as u64),
                0x54 => p.gpio_status |= (v as u64) << 32,
                0x58 => p.gpio_status &= !((v as u64) << 32),
                _ => p.set(a, v),
            }
            if off <= 0x34 {
                let (out, en) = (p.gpio_out, p.gpio_en);
                if let Some(t) = p.i2c.touch.as_mut() {
                    t.gpio(out, en);
                }
                let levels = p.gpio_in();
                let cyc = p.cycles;
                p.display.gpio(levels, en, cyc);
            }
            p.irq_dirty = true;
            p.gpio_update();
        }
        0x6000_7000 => {
            let p = &mut sys.p;
            if off != 0x1D4 {
                p.set(a, v);
            }
        }
        0x6000_8000 => {
            let p = &mut sys.p;
            match off {
                0x00 => {
                    // OPTIONS0: SW_SYS_RST bit31, SW_PROCPU_RST bit 4/5
                    if v & (1 << 31) != 0 {
                        p.restart_req = Some(3);
                    } else if v & (1 << 4) != 0 {
                        p.restart_req = Some(12);
                    }
                    if p.restart_req.is_some() {
                        p.trace.push(format!("software reset requested by core{} pc {:08x} t={}", core, p.cur_pc[core], p.cycles));
                    }
                    p.set(a, v & !((1 << 31) | (1 << 4) | (1 << 5)));
                }
                0x0C => {
                    p.set(a, v & !(1 << 31));
                }
                0x4C => {
                    // INT_CLR clears INT_RAW
                    let raw = p.get(0x6000_8044);
                    p.set(0x6000_8044, raw & !v);
                }
                0x18 => {
                    // STATE0: SLEEP_EN bit31 -> sleep request; DIG_PWC.DG_WRAP_PD_EN
                    // (powering the digital domain down) makes it deep sleep
                    if v & (1 << 31) != 0 {
                        if p.get(0x6000_8090) & (1 << 31) != 0 {
                            p.sleep_req = true;
                        } else {
                            p.light_sleep = true;
                        }
                    }
                    p.set(a, v & !(1 << 31));
                }
                _ => p.set(a, v),
            }
        }
        0x6001_3000 => crate::i2c::write(&mut sys.p, off, v),
        0x6001_F000 | 0x6002_0000 => {
            let p = &mut sys.p;
            let g = if base == 0x6001_F000 { 0 } else { 1 };
            match off {
                0x00 | 0x24 => {
                    let ti = (off / 0x24) as usize;
                    // capture current value before config change
                    let cur = p.tg_value(g, ti);
                    p.set(a, v);
                    p.tg_base[g][ti] = (p.cycles, cur);
                }
                0x0c | 0x30 => {
                    let ti = (off / 0x24) as usize;
                    p.tg_latched[g][ti] = p.tg_value(g, ti);
                }
                0x20 | 0x44 => {
                    let ti = (off / 0x24) as usize;
                    let b = base + 0x24 * ti as u32;
                    let load = (p.get(b + 0x18) as u64) | ((p.get(b + 0x1c) as u64) << 32);
                    p.tg_base[g][ti] = (p.cycles, load);
                }
                0x68 => p.set(a, v & !(1 << 31) | (1 << 15)),
                0x7c => {
                    p.tg_int_raw[g] &= !v;
                    p.irq_dirty = true;
                }
                0x70 => {
                    p.set(a, v);
                    p.irq_dirty = true;
                }
                _ => p.set(a, v),
            }
        }
        0x6002_3000 => {
            let p = &mut sys.p;
            match off {
                0x04 | 0x08 => {
                    let u = ((off - 4) / 4) as usize;
                    if v & (1 << 30) != 0 {
                        p.st_latched[u] = p.st_count(u);
                    }
                    p.set(a, v & !(1 << 30));
                }
                0x5c | 0x60 => {
                    // UNITn_LOAD: load value from LOAD_HI/LO
                    let u = ((off - 0x5c) / 4) as usize;
                    let hi = p.get(0x6002_300c + 8 * u as u32) as u64;
                    let lo = p.get(0x6002_3010 + 8 * u as u32) as u64;
                    let val = (hi << 32) | lo;
                    p.st_offset[u] = val as i64 - (p.cycles / ST_DIV) as i64;
                }
                0x50 | 0x54 | 0x58 => {
                    // COMPn_LOAD
                    let i = ((off - 0x50) / 4) as usize;
                    let conf = p.get(0x6002_3034 + 4 * i as u32);
                    let unit = (conf >> 31) as usize;
                    let periodic = conf & (1 << 30) != 0;
                    let period = (conf & 0x3ff_ffff) as u64;
                    let hi = p.get(0x6002_301c + 8 * i as u32) as u64 & 0xfffff;
                    let lo = p.get(0x6002_3020 + 8 * i as u32) as u64;
                    let cnt = p.st_count(unit);
                    let target = if periodic { cnt + period } else { (hi << 32) | lo };
                    p.st_t[i] = StTarget { target, period, periodic, unit, armed: true };
                }
                0x34 | 0x38 | 0x3c => {
                    // TARGETn_CONF: unit select bit31, period mode bit30, period
                    let i = ((off - 0x34) / 4) as usize;
                    p.set(a, v);
                    let periodic = v & (1 << 30) != 0;
                    let period = (v & 0x3ff_ffff) as u64;
                    let unit = (v >> 31) as usize;
                    let now = p.st_count(unit);
                    let t = &mut p.st_t[i];
                    t.unit = unit;
                    t.period = period;
                    if periodic && !t.periodic && period > 0 {
                        t.target = now + period;
                        t.armed = true;
                    }
                    p.st_t[i].periodic = periodic;
                }
                0x6c => {
                    p.st_int_raw &= !v;
                    p.irq_dirty = true;
                }
                0x64 => {
                    p.set(a, v);
                    p.irq_dirty = true;
                }
                _ => p.set(a, v),
            }
        }
        0x6002_4000 => crate::display::spi2_write(sys, off, v),
        0x6002_8000 => crate::sdmmc::write(sys, off, v),
        crate::sha::BASE => crate::sha::write(&mut sys.p, off, v),
        0x6003_8000 => {
            let p = &mut sys.p;
            match off {
                0x00 => p.console.push(v as u8),
                0x04 => {
                    // WR_DONE etc: flush; raise SERIAL_IN_EMPTY interrupt
                    if v & 1 != 0 {
                        p.usj_int_raw |= 1 << 3;
                        p.irq_dirty = true;
                    }
                }
                0x14 => {
                    p.usj_int_raw &= !v;
                    p.irq_dirty = true;
                }
                0x10 => {
                    p.set(a, v);
                    p.usj_int_raw |= 1 << 3; // in empty
                    p.irq_dirty = true;
                }
                _ => p.set(a, v),
            }
        }
        0x600C_0000 => {
            let p = &mut sys.p;
            p.set(a, v);
            match off {
                0x00 => {
                    // CORE_1_CONTROL_0: runstall bit0, clkgate_en bit1, resetting bit2
                    let run = v & 1 == 0 && v & 2 != 0 && v & 4 == 0;
                    if run && !p.core1_running {
                        p.core1_start = Some(p.get(0x600C_0004));
                    }
                }
                0x30..=0x3C => { p.irq_dirty = true; if std::env::var("XT_FC").is_ok() { eprintln!("[fromcpu] {:x}={} core{} pc={:x} t={}", a, v, core, p.cur_pc[core], p.cycles); } }
                _ => {}
            }
        }
        0x600C_2000 => {
            sys.p.set(a, v);
            sys.p.irq_dirty = true;
        }
        0x600C_4000 => {
            // EXTMEM: clear the "ena" trigger bits
            sys.p.set(a, v);
        }
        _ => {
            let p = &mut sys.p;
            p.note_unknown(a, true, v);
            p.set(a, v);
        }
    }
    let _ = core;
}
