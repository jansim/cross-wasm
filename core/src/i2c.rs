//! I2C master controller (stub, filled in later)
use crate::periph::Periph;

pub struct I2cBus {
    pub int_raw: u32,
}
impl I2cBus {
    pub fn new() -> Self {
        I2cBus { int_raw: 0 }
    }
}
pub fn read(p: &mut Periph, off: u32) -> u32 {
    p.get(0x6001_3000 + off)
}
pub fn write(p: &mut Periph, off: u32, v: u32) {
    p.set(0x6001_3000 + off, v);
}
