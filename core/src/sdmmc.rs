//! SD/MMC host controller (DesignWare) + SD card model. (stub, filled in later)
use crate::bus::Sys;

pub struct SdHost {
    pub regs: [u32; 0x100],
}

impl SdHost {
    pub fn new() -> Self {
        SdHost { regs: [0; 0x100] }
    }
    pub fn irq(&self) -> bool {
        false
    }
    pub fn read(&mut self, off: u32, _now: u64) -> u32 {
        self.regs[(off as usize / 4) & 0xff]
    }
}

pub fn write(sys: &mut Sys, off: u32, v: u32) {
    sys.p.sd.regs[(off as usize / 4) & 0xff] = v;
}
