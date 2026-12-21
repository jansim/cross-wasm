//! ESP32-S3 system bus: memory map, cache MMU, and MMIO peripherals.

use crate::cpu::Bus;
use crate::periph::Periph;

pub const SRAM_SIZE: usize = 0x80000; // 0x3FC80000..0x3FD00000 == 0x40370000..0x403F0000
pub const ROM_SIZE: usize = 0x60000;
pub const MMIO_SIZE: usize = 0x10_0000;

pub struct Sys {
    pub sram: Vec<u8>,
    pub rom: Vec<u8>,
    pub rtc_fast: Vec<u8>,
    pub rtc_slow: Vec<u8>,
    pub flash: Vec<u8>,
    pub psram: Vec<u8>,
    pub mmu: [u32; 512],
    pub p: Periph,
    pub bad_access: u32,
    pub trace_log: Vec<String>,
    pub watch: Option<(u32, u32)>,
}

#[inline(always)]
fn rd32(m: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([m[o], m[o + 1], m[o + 2], m[o + 3]])
}
#[inline(always)]
fn wr32(m: &mut [u8], o: usize, v: u32) {
    m[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

enum Loc {
    Sram(usize),
    Rom(usize),
    RtcFast(usize),
    RtcSlow(usize),
    Flash(usize),
    Psram(usize),
    Mmio(u32),
    None,
}

impl Sys {
    pub fn new(flash_size: usize, psram_size: usize) -> Self {
        Sys {
            sram: vec![0; SRAM_SIZE],
            rom: vec![0; ROM_SIZE],
            rtc_fast: vec![0; 0x2000],
            rtc_slow: vec![0; 0x2000],
            flash: vec![0xff; flash_size],
            psram: vec![0; psram_size],
            mmu: [1 << 14; 512],
            p: Periph::new(),
            bad_access: 0,
            trace_log: Vec::new(),
            watch: None,
        }
    }

    #[inline(always)]
    fn ext(&self, addr: u32) -> Loc {
        let e = self.mmu[((addr & 0x1ff_ffff) >> 16) as usize];
        if e & (1 << 14) != 0 {
            return Loc::None;
        }
        let off = (((e & 0x3fff) as usize) << 16) | (addr & 0xffff) as usize;
        if e & (1 << 15) != 0 {
            if off < self.psram.len() {
                Loc::Psram(off)
            } else {
                Loc::None
            }
        } else if off < self.flash.len() {
            Loc::Flash(off)
        } else {
            Loc::None
        }
    }

    #[inline(always)]
    fn loc(&self, addr: u32) -> Loc {
        match addr >> 24 {
            0x3f => {
                if (0x3FC8_0000..0x3FD0_0000).contains(&addr) {
                    Loc::Sram((addr - 0x3FC8_0000) as usize)
                } else if (0x3FF0_0000..0x3FF2_0000).contains(&addr) {
                    Loc::Rom((addr - 0x3FF0_0000) as usize + 0x40000)
                } else {
                    Loc::None
                }
            }
            0x40 => {
                if (0x4037_0000..0x403F_0000).contains(&addr) {
                    Loc::Sram((addr - 0x4037_0000) as usize)
                } else if addr < 0x4006_0000 {
                    Loc::Rom((addr - 0x4000_0000) as usize)
                } else {
                    Loc::None
                }
            }
            0x3c | 0x3d | 0x42 | 0x43 => self.ext(addr),
            0x60 => {
                if (0x600F_E000..0x6010_0000).contains(&addr) {
                    Loc::RtcFast((addr - 0x600F_E000) as usize)
                } else if addr < 0x6010_0000 {
                    Loc::Mmio(addr)
                } else {
                    Loc::None
                }
            }
            0x50 => {
                if addr < 0x5000_2000 {
                    Loc::RtcSlow((addr - 0x5000_0000) as usize)
                } else {
                    Loc::None
                }
            }
            _ => Loc::None,
        }
    }

    fn bad(&mut self, core: usize, addr: u32, w: bool) {
        if self.bad_access < 40 {
            self.bad_access += 1;
            let pc = self.p.cur_pc[core];
            self.trace_log.push(format!(
                "core{} bad {} at {:08x} (pc {:08x})",
                core,
                if w { "write" } else { "read" },
                addr,
                pc
            ));
        }
    }

    fn mmio_read(&mut self, core: usize, addr: u32) -> u32 {
        if (0x600C_5000..0x600C_5800).contains(&addr) {
            return self.mmu[((addr - 0x600C_5000) >> 2) as usize];
        }
        crate::periph::read(self, core, addr & !3)
    }
    fn mmio_write_masked(&mut self, core: usize, addr: u32, v: u32, mask: u32) {
        let a = addr & !3;
        if (0x6000_0000..0x6010_0000).contains(&a) {
            let old = self.p.get(a);
            self.mmio_write(core, a, (old & !mask) | (v & mask));
        }
    }
    fn mmio_write(&mut self, core: usize, addr: u32, v: u32) {
        if (0x600C_5000..0x600C_5800).contains(&addr) {
            self.mmu[((addr - 0x600C_5000) >> 2) as usize] = v;
            return;
        }
        let a = addr & !3;
        crate::periph::write(self, core, a, v);
    }

    pub fn read_mem(&mut self, addr: u32, out: &mut [u8]) {
        for (i, b) in out.iter_mut().enumerate() {
            *b = self.read8(0, addr.wrapping_add(i as u32)) as u8;
        }
    }
    pub fn write_mem(&mut self, addr: u32, data: &[u8]) {
        for (i, b) in data.iter().enumerate() {
            self.write8(0, addr.wrapping_add(i as u32), *b as u32);
        }
    }

    /// Translate a data address to a byte slice location for DMA (SRAM or PSRAM only).
    pub fn dma_read(&mut self, addr: u32) -> u8 {
        self.read8(0, addr) as u8
    }
}

impl Bus for Sys {
    #[inline(always)]
    fn read8(&mut self, core: usize, addr: u32) -> u32 {
        match self.loc(addr) {
            Loc::Sram(o) => self.sram[o] as u32,
            Loc::Rom(o) => self.rom[o] as u32,
            Loc::Flash(o) => self.flash[o] as u32,
            Loc::Psram(o) => self.psram[o] as u32,
            Loc::RtcFast(o) => self.rtc_fast[o] as u32,
            Loc::RtcSlow(o) => self.rtc_slow[o] as u32,
            Loc::Mmio(a) => (self.mmio_read(core, a) >> ((a & 3) * 8)) & 0xff,
            Loc::None => {
                self.bad(core, addr, false);
                0
            }
        }
    }
    #[inline(always)]
    fn read16(&mut self, core: usize, addr: u32) -> u32 {
        match self.loc(addr) {
            Loc::Sram(o) => u16::from_le_bytes([self.sram[o], self.sram[o + 1]]) as u32,
            Loc::Rom(o) => u16::from_le_bytes([self.rom[o], self.rom[o + 1]]) as u32,
            Loc::Flash(o) => u16::from_le_bytes([self.flash[o], self.flash[o + 1]]) as u32,
            Loc::Psram(o) => u16::from_le_bytes([self.psram[o], self.psram[o + 1]]) as u32,
            Loc::RtcFast(o) => u16::from_le_bytes([self.rtc_fast[o], self.rtc_fast[o + 1]]) as u32,
            Loc::RtcSlow(o) => u16::from_le_bytes([self.rtc_slow[o], self.rtc_slow[o + 1]]) as u32,
            Loc::Mmio(a) => (self.mmio_read(core, a) >> ((a & 2) * 8)) & 0xffff,
            Loc::None => {
                self.bad(core, addr, false);
                0
            }
        }
    }
    #[inline(always)]
    fn read32(&mut self, core: usize, addr: u32) -> u32 {
        match self.loc(addr) {
            Loc::Sram(o) => rd32(&self.sram, o),
            Loc::Rom(o) => rd32(&self.rom, o),
            Loc::Flash(o) => rd32(&self.flash, o),
            Loc::Psram(o) => rd32(&self.psram, o),
            Loc::RtcFast(o) => rd32(&self.rtc_fast, o),
            Loc::RtcSlow(o) => rd32(&self.rtc_slow, o),
            Loc::Mmio(a) => self.mmio_read(core, a),
            Loc::None => {
                self.bad(core, addr, false);
                0
            }
        }
    }
    #[inline(always)]
    fn write8(&mut self, core: usize, addr: u32, v: u32) {
        match self.loc(addr) {
            Loc::Sram(o) => self.sram[o] = v as u8,
            Loc::Psram(o) => self.psram[o] = v as u8,
            Loc::RtcFast(o) => self.rtc_fast[o] = v as u8,
            Loc::RtcSlow(o) => self.rtc_slow[o] = v as u8,
            Loc::Mmio(a) => {
                let sh = (a & 3) * 8;
                self.mmio_write_masked(core, a, (v & 0xff) << sh, 0xff << sh)
            }
            _ => self.bad(core, addr, true),
        }
    }
    #[inline(always)]
    fn write16(&mut self, core: usize, addr: u32, v: u32) {
        let b = (v as u16).to_le_bytes();
        match self.loc(addr) {
            Loc::Sram(o) => self.sram[o..o + 2].copy_from_slice(&b),
            Loc::Psram(o) => self.psram[o..o + 2].copy_from_slice(&b),
            Loc::RtcFast(o) => self.rtc_fast[o..o + 2].copy_from_slice(&b),
            Loc::RtcSlow(o) => self.rtc_slow[o..o + 2].copy_from_slice(&b),
            Loc::Mmio(a) => {
                let sh = (a & 2) * 8;
                self.mmio_write_masked(core, a, (v & 0xffff) << sh, 0xffff << sh)
            }
            _ => self.bad(core, addr, true),
        }
    }
    #[inline(always)]
    fn write32(&mut self, core: usize, addr: u32, v: u32) {
        if let Some((lo, hi)) = self.watch {
            if addr >= lo && addr < hi {
                let pc = self.p.cur_pc[core];
                self.trace_log.push(format!("watch: core{} write {:08x} <- {:08x} pc {:08x}", core, addr, v, pc));
            }
        }
        match self.loc(addr) {
            Loc::Sram(o) => wr32(&mut self.sram, o, v),
            Loc::Psram(o) => wr32(&mut self.psram, o, v),
            Loc::RtcFast(o) => wr32(&mut self.rtc_fast, o, v),
            Loc::RtcSlow(o) => wr32(&mut self.rtc_slow, o, v),
            Loc::Mmio(a) => self.mmio_write(core, a, v),
            _ => self.bad(core, addr, true),
        }
    }
    #[inline(always)]
    fn fetch(&mut self, core: usize, addr: u32) -> u32 {
        self.p.cur_pc[core] = addr;
        // Fast path: SRAM and flash-mapped code
        match self.loc(addr) {
            Loc::Sram(o) if o + 4 <= SRAM_SIZE => rd32(&self.sram, o),
            Loc::Flash(o) if o + 4 <= self.flash.len() && (addr & 0xffff) <= 0xfffc => rd32(&self.flash, o),
            Loc::Rom(o) if o + 4 <= ROM_SIZE => rd32(&self.rom, o),
            Loc::None => {
                self.bad(core, addr, false);
                0
            }
            _ => {
                let mut v = 0;
                for i in 0..4 {
                    v |= self.read8(core, addr.wrapping_add(i)) << (8 * i);
                }
                v
            }
        }
    }
    #[inline(always)]
    fn irq_dirty(&self) -> bool {
        self.p.irq_dirty
    }

    fn trace(&mut self, core: usize, msg: &str) {
        self.trace_log.push(format!("core{}: {}", core, msg));
    }
}
