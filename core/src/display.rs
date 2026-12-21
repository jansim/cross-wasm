//! E-paper panel model: an UltraChip UC8279/UC8179-style controller on GP-SPI2,
//! wired as `board::PanelPins` says (X4C: CS=13, DC=14, RST=10, BUSY_N=18;
//! X4 Pro: CS=13, DC=18, RST=14, BUSY_N=6).
//!
//! On the X4 Pro the firmware identifies the controller before it sets up
//! SPI, by bit-banging a half-duplex read of FLG/VER on SCLK and MOSI (SDA);
//! `gpio` decodes that and `sda_out` drives the replies.

use crate::bus::Sys;
use crate::periph::{Periph, CPU_HZ};

pub const W: usize = 800;
pub const H: usize = 480;

use crate::board::PanelPins;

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
    /// Waveform tables uploaded to registers 0x20..=0x24 (VCOM, WW, KW, WK, KK).
    luts: [Vec<u8>; 5],
    /// Position within the reply to the current read command.
    read_pos: usize,
    /// Panel ID reported in byte 2 of VER (0x70).
    pub chip_rev: u8,
    pub pins: PanelPins,
    /// Decode bit-banged transfers on SCLK/MOSI (X4 Pro controller probe).
    pub bitbang: bool,
    /// Bit-banged write: byte being shifted in, and bits so far.
    bb_shift: u8,
    bb_bits: u8,
    /// Bit-banged read: reply byte and the bit on SDA (0 = MSB).
    bb_read: Option<(u8, u8)>,
    /// SDA level driven by the controller during a bit-banged read.
    pub sda_out: Option<bool>,
}

/// Drive sequence of one waveform table: +1 per frame driven towards white,
/// -1 towards black, 0 idle. UC8179 tables are 6-byte groups
/// [rail selectors, 4 frame counts, repeat]; UC8279 tables are 7-byte groups
/// [repeat, 4 x (rail << 6 | frames), ...].
fn lut_drive(t: &[u8]) -> Vec<i8> {
    let mut out = Vec::new();
    let rail = |r: u8| match r { 1 => -1, 2 => 1, _ => 0 };
    if t.len() == 42 {
        for g in t.chunks(6) {
            if g.len() < 6 || g[1..5].iter().all(|&f| f == 0) { break; }
            for _ in 0..g[5].max(1) {
                for i in 0..4 {
                    let r = rail((g[0] >> (6 - 2 * i)) & 3);
                    out.extend(std::iter::repeat(r).take(g[1 + i] as usize));
                }
            }
        }
    } else {
        for g in t.chunks(7) {
            if g.len() < 5 || g[1..5].iter().all(|&b| b & 0x3f == 0) { break; }
            for _ in 0..g[0].max(1) {
                for &b in &g[1..5] {
                    out.extend(std::iter::repeat(rail(b >> 6)).take((b & 0x3f) as usize));
                }
            }
        }
        if out.len() > 4096 { out.truncate(4096); }
    }
    out
}

/// Optical level (0..=255) after applying a drive sequence, with saturation.
fn apply_drive(start: u8, drive: &[i8]) -> u8 {
    const STEP: i32 = 255 / 6; // frames to swing across the full range: ~6
    let mut v = start as i32;
    for &d in drive {
        v = (v + d as i32 * STEP).clamp(0, 255);
    }
    // the panel shows four distinguishable tones
    [0u8, 85, 170, 255][((v + 42) / 85).clamp(0, 3) as usize]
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
            luts: Default::default(),
            read_pos: 0,
            chip_rev: 0x41,
            pins: crate::board::Board::X4Classic.panel_pins(),
            bitbang: false,
            bb_shift: 0,
            bb_bits: 0,
            bb_read: None,
            sda_out: None,
        }
    }

    fn pin(&self, p: u32) -> u64 {
        1 << p
    }

    fn reset(&mut self) {
        self.cmd = 0;
        self.args.clear();
        self.partial = false;
        self.busy_until = 0;
        self.bb_bits = 0;
        self.bb_read = None;
        self.sda_out = None;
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

    /// Pad levels changed (`en`: output enables).
    pub fn gpio(&mut self, levels: u64, en: u64, now: u64) {
        let changed = levels ^ self.last_gpio;
        self.last_gpio = levels;
        let (rst, cs, dc) = (self.pin(self.pins.rst), self.pin(self.pins.cs), self.pin(self.pins.dc));
        if changed & rst != 0 && levels & rst == 0 {
            self.reset();
        }
        if self.bitbang {
            self.bitbang_gpio(levels, changed, en, cs, dc, now);
        }
    }

    fn bitbang_gpio(&mut self, levels: u64, changed: u64, en: u64, cs: u64, dc: u64, now: u64) {
        let (sclk, sda) = (self.pin(self.pins.sclk), self.pin(self.pins.mosi));
        // SCLK not driven as a GPIO: SPI2 has the bus (stock firmware reads VER
        // that way), and its replies must not be shifted out here
        if en & sclk == 0 {
            self.bb_bits = 0;
            self.bb_read = None;
            self.sda_out = None;
            return;
        }
        if levels & cs != 0 {
            if changed & cs != 0 {
                self.bb_bits = 0;
                self.bb_read = None;
                self.sda_out = None;
            }
            return;
        }
        if changed & cs != 0 {
            self.bb_bits = 0;
        }
        let rise = changed & sclk != 0 && levels & sclk != 0;
        let fall = changed & sclk != 0 && levels & sclk == 0;
        if en & sda != 0 {
            // host drives SDA: shift a byte in on rising SCLK
            self.bb_read = None;
            self.sda_out = None;
            if rise {
                self.bb_shift = (self.bb_shift << 1) | (levels & sda != 0) as u8;
                self.bb_bits += 1;
                if self.bb_bits == 8 {
                    self.bb_bits = 0;
                    if levels & dc == 0 {
                        self.command(self.bb_shift, now);
                    } else {
                        self.data(self.bb_shift, now);
                    }
                }
            }
        } else if levels & dc != 0 {
            // SDA released: the controller shifts the reply out, MSB first,
            // with the next bit after each falling SCLK
            let (mut byte, mut bit) = match self.bb_read {
                Some(r) => r,
                None => (self.read_reply(now), 0),
            };
            if fall {
                bit += 1;
                if bit == 8 {
                    byte = self.read_reply(now);
                    bit = 0;
                }
            }
            self.bb_read = Some((byte, bit));
            self.sda_out = Some((byte >> (7 - bit)) & 1 != 0);
        }
    }

    /// The whole "new" RAM plane as 8-bit gray (res_w x res_h), for debugging.
    pub fn ram_image(&self) -> (usize, usize, Vec<u8>) {
        let rb = self.row_bytes();
        let mut out = vec![0u8; self.res_w * self.res_h];
        for y in 0..self.res_h {
            for x in 0..self.res_w {
                let b = self.new.get(y * rb + x / 8).copied().unwrap_or(0xff);
                out[y * self.res_w + x] = if (b >> (7 - x % 8)) & 1 == 1 { 255 } else { 0 };
            }
        }
        (self.res_w, self.res_h, out)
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
        // custom-LUT refresh: per pixel, (old, new) bits select a table:
        // (0,0) KK 0x24, (0,1) KW 0x22, (1,0) WK 0x23, (1,1) WW 0x21
        let mut map = [[0u8; 256]; 4];
        if gray {
            for (sel, reg) in [4usize, 2, 3, 1].iter().enumerate() {
                let d = lut_drive(&self.luts[*reg]);
                for v in 0..256 {
                    map[sel][v] = apply_drive(v as u8, &d);
                }
            }
        }
        let (x0, x1, y0, y1) = if self.partial { self.win } else { (0, self.res_w - 1, 0, self.res_h - 1) };
        // PSR scan directions. The glass is wired to the first H gates; UD=0 scans RAM
        // rows from the far end, so those gates show the bottom H rows (CrossPoint, PSR
        // 0x37), UD=1 shows the top H rows in reverse (stock firmware, PSR 0x1B).
        // SHL=0 mirrors the source lines.
        let ud = self.psr0 & 0x08 != 0;
        let shl = self.psr0 & 0x04 != 0;
        for y in 0..H {
            let ry = if ud { H - 1 - y } else { y + yoff };
            if ry < y0 || ry > y1 || ry >= self.res_h {
                continue;
            }
            for x in 0..W {
                let rx = if shl { x } else { self.res_w.saturating_sub(1 + x) };
                if rx < x0 || rx > x1 {
                    continue;
                }
                let idx = ry * rb + rx / 8;
                let bit = 7 - (rx % 8);
                let n = (self.new.get(idx).copied().unwrap_or(0xff) >> bit) & 1;
                let v = if gray {
                    let o = (self.old.get(idx).copied().unwrap_or(0xff) >> bit) & 1;
                    map[((o << 1) | n) as usize][self.visible[y * W + x] as usize]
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
        if gpio & self.pin(self.pins.cs) != 0 {
            return;
        }
        if gpio & self.pin(self.pins.dc) == 0 {
            self.command(b, now);
        } else {
            self.data(b, now);
        }
    }

    fn command(&mut self, c: u8, now: u64) {
        if (0x20..=0x24).contains(&self.cmd) {
            self.luts[(self.cmd - 0x20) as usize] = std::mem::take(&mut self.args);
        }
        self.cmd = c;
        self.args.clear();
        self.read_pos = 0;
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

    /// A byte clocked out of the controller (SPI read phase).
    pub fn read_byte(&mut self, gpio: u64, now: u64) -> u8 {
        if gpio & self.pin(self.pins.cs) != 0 {
            return 0xff;
        }
        self.read_reply(now)
    }

    fn read_reply(&mut self, now: u64) -> u8 {
        let i = self.read_pos;
        self.read_pos += 1;
        match self.cmd {
            // VER: reserved 0x00, then IDs; stock firmware picks its driver from byte 2
            // (0x40 = UC8179, 0x41/0x42 = UC8279 on the X4C's BOE 4.28" glass)
            0x70 => [0x00, 0x00, self.chip_rev].get(i).copied().unwrap_or(0),
            // FLG: bit0 BUSY_N
            0x71 => (!self.busy(now)) as u8,
            _ => 0,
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

const GDMA: u32 = 0x6003_F000;
/// SPI2's peripheral number in GDMA_{IN,OUT}_PERI_SEL.
const GDMA_PERI_SPI2: u32 = 0;

/// The GDMA channel whose IN (`out == false`) or OUT side is attached to SPI2.
fn gdma_spi2_channel(p: &Periph, out: bool) -> Option<u32> {
    let (peri, link) = if out { (0xA8, 0x80) } else { (0x48, 0x20) };
    (0..5).find(|n| {
        let b = GDMA + n * 0xC0;
        p.get(b + peri) & 0x3f == GDMA_PERI_SPI2 && p.get(b + link) & 0xfffff != 0
    })
}

/// Walk a GDMA descriptor chain. The link registers hold the low 20 bits of the first
/// descriptor's address, which lives in internal SRAM (0x3FCx_xxxx).
fn gdma_chain(sys: &mut Sys, link: u32, mut f: impl FnMut(&mut Sys, u32, u32, u32) -> bool) {
    let mut d = 0x3FC0_0000 | (link & 0xfffff);
    for _ in 0..4096 {
        let mut w = [0u8; 12];
        sys.read_mem(d, &mut w);
        let dw0 = u32::from_le_bytes(w[0..4].try_into().unwrap());
        let buf = u32::from_le_bytes(w[4..8].try_into().unwrap());
        let next = u32::from_le_bytes(w[8..12].try_into().unwrap());
        if !f(sys, d, dw0, buf) || next == 0 || dw0 & (1 << 30) != 0 {
            return;
        }
        d = next;
    }
}

/// Bytes an SPI2 transfer sends with DMA_CONF.dma_tx_ena: taken from the OUT descriptor chain.
fn gdma_tx(sys: &mut Sys, n: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(n);
    let Some(ch) = gdma_spi2_channel(&sys.p, true) else { return vec![0; n] };
    let b = GDMA + ch * 0xC0;
    let link = sys.p.get(b + 0x80);
    gdma_chain(sys, link, |sys, _d, dw0, buf| {
        let len = ((dw0 >> 12) & 0xfff) as usize;
        for i in 0..len {
            if out.len() >= n {
                return false;
            }
            out.push(sys.dma_read(buf + i as u32));
        }
        out.len() < n
    });
    out.resize(n, 0);
    // OUT_DONE | OUT_EOF | OUT_TOTAL_EOF
    let raw = sys.p.get(b + 0x68) | 0b1011;
    sys.p.set(b + 0x68, raw);
    out
}

/// Store what an SPI2 transfer received (with DMA_CONF.dma_rx_ena) in the IN descriptor chain.
fn gdma_rx(sys: &mut Sys, data: &[u8]) {
    let Some(ch) = gdma_spi2_channel(&sys.p, false) else { return };
    let b = GDMA + ch * 0xC0;
    let link = sys.p.get(b + 0x20);
    let mut pos = 0;
    gdma_chain(sys, link, |sys, d, dw0, buf| {
        let size = (dw0 & 0xfff) as usize;
        let take = size.min(data.len() - pos);
        sys.write_mem(buf, &data[pos..pos + take]);
        pos += take;
        let done = pos >= data.len();
        // length, owner back to the CPU, SUC_EOF on the last one
        let w = (dw0 & 0xfff) | ((take as u32) << 12) | if done { 1 << 30 } else { 0 };
        sys.write_mem(d, &w.to_le_bytes());
        !done
    });
    // IN_DONE | IN_SUC_EOF
    let raw = sys.p.get(b + 0x08) | 0b11;
    sys.p.set(b + 0x08, raw);
}

pub fn spi2_write(sys: &mut Sys, off: u32, v: u32) {
    const B: u32 = 0x6002_4000;
    if off == 0x00 && v & (1 << 24) != 0 {
        // USR: transmit MS_DLEN+1 bits, from W0.. or from GDMA
        let dma_conf = sys.p.get(B + 0x30);
        let bits = (sys.p.get(B + 0x1C) & 0x3ffff) + 1;
        let n = ((bits + 7) / 8) as usize;
        let bytes: Vec<u8> = if dma_conf & (1 << 28) != 0 {
            gdma_tx(sys, n)
        } else {
            (0..n.min(64)).map(|i| (sys.p.spi_w[2][i / 4] >> ((i % 4) * 8)) as u8).collect()
        };
        let user = sys.p.get(B + 0x10);
        let p = &mut sys.p;
        let gpio = p.gpio_in();
        let now = p.cycles;
        if std::env::var("XT_EPD").is_ok() {
            eprintln!("[epd] t={} user={:08x} bits={} dma={:08x} dc={} tx={:02x?}", now, user, bits, dma_conf, (gpio & (1 << p.display.pins.dc) != 0) as u8, &bytes[..bytes.len().min(16)]);
        }
        // USR_MOSI (bit 27) sends, USR_MISO (bit 28) receives
        if user & (1 << 27) != 0 || user & (1 << 28) == 0 {
            for &b in &bytes {
                p.display.spi_byte(b, gpio, now);
            }
        }
        if user & (1 << 28) != 0 {
            let rx: Vec<u8> = (0..n).map(|_| p.display.read_byte(gpio, now)).collect();
            if dma_conf & (1 << 27) != 0 {
                gdma_rx(sys, &rx);
            } else {
                for (i, b) in rx.iter().take(64).enumerate() {
                    let w = &mut sys.p.spi_w[2][i / 4];
                    *w = (*w & !(0xff << ((i % 4) * 8))) | ((*b as u32) << ((i % 4) * 8));
                }
            }
        }
        let p = &mut sys.p;
        // transfer done interrupt (TRANS_DONE bit 12)
        let raw = p.get(B + 0x3C) | (1 << 12);
        p.set(B + 0x3C, raw);
        p.irq_dirty = true;
        p.set(B, v & !((1 << 24) | (1 << 23)));
        return;
    }
    let p = &mut sys.p;
    match off {
        0x00 => p.set(B, v & !((1 << 24) | (1 << 23))),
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
