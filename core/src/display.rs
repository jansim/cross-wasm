//! E-paper panel model: an UltraChip UC8279/UC8179-style controller on GP-SPI2,
//! as wired on the Xteink X4C (CS=13, DC=14, RST=10, BUSY=18 active-high).

use crate::periph::{Periph, CPU_HZ};

pub const W: usize = 800;
pub const H: usize = 480;

const PIN_RST: u64 = 1 << 10;
const PIN_CS: u64 = 1 << 13;
const PIN_DC: u64 = 1 << 14;

pub struct Panel {
    pub res_w: usize,
    pub res_h: usize,
    pub old: Vec<u8>,
    pub new: Vec<u8>,
    pub visible: Vec<u8>, // W*H, 0=black 255=white
    pub frame: u32,
    cmd: u8,
    args: Vec<u8>,
    ram_ptr: usize,
    ram_target: u8,
    partial: bool,
    win: (usize, usize, usize, usize), // x0,x1,y0,y1 inclusive
    psr0: u8,
    pub busy_until: u64,
    pub refreshes: u32,
    last_gpio: u64,
    pub log: Vec<String>,
    pub cmd_count: u32,
    lut_loaded: bool,
}

impl Panel {
    pub fn new() -> Self {
        Panel {
            res_w: W,
            res_h: H,
            old: vec![0xff; 100 * 700],
            new: vec![0xff; 100 * 700],
            visible: vec![0xe8; W * H],
            frame: 0,
            cmd: 0,
            args: Vec::new(),
            ram_ptr: 0,
            ram_target: 0,
            partial: false,
            win: (0, W - 1, 0, H - 1),
            psr0: 0,
            busy_until: 0,
            refreshes: 0,
            last_gpio: !0,
            log: Vec::new(),
            cmd_count: 0,
            lut_loaded: false,
        }
    }

    fn reset(&mut self) {
        self.cmd = 0;
        self.args.clear();
        self.partial = false;
        self.busy_until = 0;
    }

    pub fn busy(&self, now: u64) -> bool {
        now < self.busy_until
    }

    pub fn cycles_to_event(&self, now: u64) -> Option<u64> {
        if self.busy_until > now {
            Some(self.busy_until - now)
        } else {
            None
        }
    }

    /// Returns true if the BUSY line changed (so GPIO edges can be re-evaluated).
    pub fn tick(&mut self, now: u64) -> bool {
        self.busy_until != 0 && now >= self.busy_until && {
            self.busy_until = 0;
            true
        }
    }

    pub fn gpio(&mut self, levels: u64, _now: u64) {
        let changed = levels ^ self.last_gpio;
        self.last_gpio = levels;
        if changed & PIN_RST != 0 && levels & PIN_RST == 0 {
            self.reset();
        }
    }

    fn row_bytes(&self) -> usize {
        (self.res_w + 7) / 8
    }

    fn ram_len(&self) -> usize {
        self.row_bytes() * self.res_h
    }

    fn set_busy(&mut self, now: u64, ms: u64) {
        self.busy_until = now + ms * (CPU_HZ / 1000);
    }

    fn begin_ram(&mut self, target: u8) {
        self.ram_target = target;
        self.ram_ptr = 0;
    }

    fn ram_write(&mut self, b: u8) {
        let rb = self.row_bytes();
        let (x0, x1, y0, y1) = if self.partial { self.win } else { (0, self.res_w - 1, 0, self.res_h - 1) };
        let wb = (x1 / 8) - (x0 / 8) + 1;
        let row = self.ram_ptr / wb;
        let col = self.ram_ptr % wb;
        self.ram_ptr += 1;
        let y = y0 + row;
        if y > y1 || y >= self.res_h {
            return;
        }
        let idx = y * rb + x0 / 8 + col;
        let plane = if self.ram_target == 0x10 { &mut self.old } else { &mut self.new };
        if idx < plane.len() {
            plane[idx] = b;
        }
    }

    fn refresh(&mut self, now: u64) {
        self.refreshes += 1;
        let rb = self.row_bytes();
        // visible window: bottom H rows of the addressed gate range
        let yoff = self.res_h.saturating_sub(H);
        let gray = self.psr0 & 0x20 != 0 && self.lut_loaded;
        let (x0, x1, y0, y1) = if self.partial { self.win } else { (0, self.res_w - 1, 0, self.res_h - 1) };
        for y in 0..H {
            let ry = y + yoff;
            if ry < y0 || ry > y1 || ry >= self.res_h {
                continue;
            }
            for x in x0.min(W - 1)..=x1.min(W - 1) {
                let idx = ry * rb + x / 8;
                let bit = 7 - (x % 8);
                let n = (self.new.get(idx).copied().unwrap_or(0xff) >> bit) & 1;
                let v = if gray {
                    let o = (self.old.get(idx).copied().unwrap_or(0xff) >> bit) & 1;
                    // two inverted absolute planes -> 4 gray levels
                    match (n, o) {
                        (1, 1) => 255,
                        (1, 0) => 170,
                        (0, 1) => 85,
                        _ => 0,
                    }
                } else if n == 1 {
                    255
                } else {
                    0
                };
                self.visible[y * W + x] = v;
            }
        }
        self.frame += 1;
        let ms = if self.partial { 120 } else { 400 };
        self.set_busy(now, ms);
    }

    pub fn spi_byte(&mut self, b: u8, gpio: u64, now: u64) {
        if gpio & PIN_CS != 0 {
            return;
        }
        if gpio & PIN_DC == 0 {
            self.command(b, now);
        } else {
            self.data(b, now);
        }
    }

    fn command(&mut self, c: u8, now: u64) {
        self.cmd = c;
        self.args.clear();
        self.cmd_count += 1;
        match c {
            0x02 => self.set_busy(now, 20),          // POF
            0x04 => self.set_busy(now, 20),          // PON
            0x07 => {}                               // deep sleep
            0x10 | 0x13 => self.begin_ram(c),        // DTM1 / DTM2
            0x11 => {}                               // data stop
            0x12 => self.refresh(now),               // DRF
            0x91 => self.partial = true,             // PTIN
            0x92 => self.partial = false,            // PTOUT
            0x20..=0x24 => self.lut_loaded = true,
            _ => {}
        }
    }

    fn data(&mut self, b: u8, _now: u64) {
        match self.cmd {
            0x10 | 0x13 => {
                if self.ram_ptr < self.ram_len() {
                    self.ram_write(b);
                }
                return;
            }
            _ => {}
        }
        self.args.push(b);
        let a = &self.args;
        match self.cmd {
            0x00 if a.len() == 1 => self.psr0 = b,
            0x61 if a.len() == 4 => {
                let w = ((a[0] as usize) << 8) | a[1] as usize;
                let h = ((a[2] as usize) << 8) | a[3] as usize;
                if (8..=2048).contains(&w) && (8..=2048).contains(&h) {
                    self.res_w = w;
                    self.res_h = h;
                    let n = self.ram_len();
                    if self.old.len() < n {
                        self.old.resize(n, 0xff);
                        self.new.resize(n, 0xff);
                    }
                }
            }
            0x90 if a.len() == 9 => {
                let x0 = ((a[0] as usize) << 8) | a[1] as usize;
                let x1 = ((a[2] as usize) << 8) | a[3] as usize;
                let y0 = ((a[4] as usize) << 8) | a[5] as usize;
                let y1 = ((a[6] as usize) << 8) | a[7] as usize;
                self.win = (x0.min(x1), x1.max(x0), y0.min(y1), y1.max(y0));
            }
            _ => {}
        }
    }
}

pub fn spi2_write(p: &mut Periph, off: u32, v: u32) {
    const B: u32 = 0x6002_4000;
    match off {
        0x00 => {
            if v & (1 << 24) != 0 {
                // USR: transmit MS_DLEN+1 bits from W0..
                let bits = (p.get(B + 0x1C) & 0x3ffff) + 1;
                let n = ((bits + 7) / 8).min(64) as usize;
                let gpio = p.gpio_in();
                let now = p.cycles;
                for i in 0..n {
                    let b = (p.spi_w[2][i / 4] >> ((i % 4) * 8)) as u8;
                    p.display.spi_byte(b, gpio, now);
                }
                // transfer done interrupt (TRANS_DONE bit 12)
                let raw = p.get(B + 0x3C) | (1 << 12);
                p.set(B + 0x3C, raw);
                p.irq_dirty = true;
            }
            p.set(B, v & !((1 << 24) | (1 << 23)));
        }
        0x38 => {
            let raw = p.get(B + 0x3C) & !v;
            p.set(B + 0x3C, raw);
            p.irq_dirty = true;
        }
        0x44 => {
            let raw = p.get(B + 0x3C) | v;
            p.set(B + 0x3C, raw);
            p.irq_dirty = true;
        }
        0x98..=0xD4 => p.spi_w[2][((off - 0x98) / 4) as usize] = v,
        _ => p.set(B + off, v),
    }
}
