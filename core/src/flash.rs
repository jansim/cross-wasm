//! SPI1 (MSPI) flash command interface + a generic 16 MB NOR flash chip.

use crate::bus::Sys;

const B: u32 = 0x6000_2000;
const JEDEC: u32 = 0x18_40_C8; // GigaDevice GD25Q128 (16 MB)

pub struct FlashChip {
    pub wel: bool,
    pub status2: u32,
    pub dirty: bool,
}

impl Default for FlashChip {
    fn default() -> Self {
        FlashChip { wel: false, status2: 0, dirty: false }
    }
}

pub fn spi1_read(sys: &mut Sys, off: u32) -> u32 {
    let p = &mut sys.p;
    match off {
        0x00 => 0, // all commands complete immediately
        0x58..=0x94 => p.spi_w[1][((off - 0x58) / 4) as usize],
        0x2C => p.get(B + off),
        0x54 => 0, // FSM idle
        0xA4 => p.get(B + off) & !1, // SUS_STATUS
        _ => p.get(B + off),
    }
}

fn status(sys: &Sys) -> u32 {
    (sys.p.flash_chip.wel as u32) << 1
}

fn erase(sys: &mut Sys, addr: u32, size: u32) {
    if !sys.p.flash_chip.wel {
        return;
    }
    let start = (addr & !(size - 1)) as usize;
    let end = (start + size as usize).min(sys.flash.len());
    for b in &mut sys.flash[start..end] {
        *b = 0xff;
    }
    sys.p.flash_chip.wel = false;
    sys.p.flash_chip.dirty = true;
}

fn program(sys: &mut Sys, addr: u32, data: &[u8]) {
    if !sys.p.flash_chip.wel {
        return;
    }
    let page = addr & !0xff;
    for (i, b) in data.iter().enumerate() {
        let a = (page + ((addr + i as u32) & 0xff)) as usize;
        if a < sys.flash.len() {
            sys.flash[a] &= *b;
        }
    }
    sys.p.flash_chip.wel = false;
    sys.p.flash_chip.dirty = true;
}

fn wbuf_bytes(sys: &Sys, n: usize) -> Vec<u8> {
    let mut v = Vec::with_capacity(n);
    for i in 0..n.min(64) {
        v.push((sys.p.spi_w[1][i / 4] >> ((i % 4) * 8)) as u8);
    }
    v
}

fn set_wbuf(sys: &mut Sys, data: &[u8]) {
    for (i, b) in data.iter().enumerate().take(64) {
        let w = &mut sys.p.spi_w[1][i / 4];
        let sh = (i % 4) * 8;
        *w = (*w & !(0xff << sh)) | ((*b as u32) << sh);
    }
}

/// Commands that take a 4-byte address.
fn four_byte_addr(cmd: u32) -> bool {
    matches!(cmd, 0x12 | 0x13 | 0x0C | 0x3C | 0x6C | 0xBC | 0xEC | 0x21 | 0x5C | 0xDC | 0x34 | 0x3E)
}

fn user_command(sys: &mut Sys) {
    let user = sys.p.get(B + 0x18);
    let user1 = sys.p.get(B + 0x1C);
    let user2 = sys.p.get(B + 0x20);
    let cmd = if user & (1 << 31) != 0 { user2 & 0xffff } else { 0 };
    // USER: USR_COMMAND 31, USR_ADDR 30, USR_DUMMY 29, USR_MISO 28, USR_MOSI 27
    let addr_bits = if user & (1 << 30) != 0 { (user1 >> 26) + 1 } else { 0 };
    let raw_addr = sys.p.get(B + 0x04);
    let mosi_len = if user & (1 << 27) != 0 { ((sys.p.get(B + 0x24) & 0x3ff) + 1 + 7) / 8 } else { 0 } as usize;
    let miso_len = if user & (1 << 28) != 0 { ((sys.p.get(B + 0x28) & 0x3ff) + 1 + 7) / 8 } else { 0 } as usize;
    // What the chip sees after the command byte: the address phase (its low
    // addr_bits bits, most significant byte first), then the MOSI data. Drivers
    // split a flash address between the two (the stock Xteink firmware sends a
    // sector erase as a 16-bit address and one data byte), so the chip's
    // address and data are taken from this stream rather than from the fields.
    let mut wire: Vec<u8> = (0..addr_bits / 8).rev().map(|i| (raw_addr >> (8 * i)) as u8).collect();
    wire.extend(wbuf_bytes(sys, mosi_len));
    let alen = if four_byte_addr(cmd & 0xff) { 4 } else { 3 };
    let field_addr = if addr_bits >= 32 { raw_addr } else { raw_addr & ((1u32 << addr_bits) - 1) };
    let addr = if addr_bits % 8 != 0 {
        field_addr
    } else {
        let mut b = wire.iter().copied().chain(std::iter::repeat(0)).take(alen);
        (0..alen).fold(0u32, |a, _| (a << 8) | b.next().unwrap() as u32)
    };
    let data: Vec<u8> = wire.iter().skip(alen).copied().collect();
    let mut out: Vec<u8> = Vec::new();
    if sys.p.get(B + 0x34) & 1 != 0 {
        // CS0 disabled: the command goes to the octal PSRAM on CS1
        if cmd == 0x4040 {
            // mode register read: MR1 vendor = AP Memory, MR2 density = 64 Mbit
            let mr = |a: u32| -> u8 {
                match a {
                    0 => 0x09,
                    1 => 0x0D,
                    2 => 0x93,
                    4 => 0x00,
                    8 => 0x08,
                    _ => 0,
                }
            };
            out = (0..miso_len as u32).map(|i| mr(field_addr + i)).collect();
            out.resize(miso_len, 0);
            set_wbuf(sys, &out);
        }
        return;
    }
    match cmd & 0xff {
        0x9F => out = vec![(JEDEC & 0xff) as u8, (JEDEC >> 8) as u8, (JEDEC >> 16) as u8],
        0x05 => out = vec![status(sys) as u8],
        0x35 => out = vec![sys.p.flash_chip.status2 as u8],
        0x15 => out = vec![0],
        0x01 | 0x31 => {
            let d = wire;
            if cmd & 0xff == 0x31 && !d.is_empty() {
                sys.p.flash_chip.status2 = d[0] as u32;
            } else if d.len() > 1 {
                sys.p.flash_chip.status2 = d[1] as u32;
            }
            sys.p.flash_chip.wel = false;
        }
        0x06 => sys.p.flash_chip.wel = true,
        0x04 => sys.p.flash_chip.wel = false,
        0x03 | 0x0B | 0x3B | 0xBB | 0x6B | 0xEB | 0x13 | 0x0C | 0x3C | 0x6C | 0xBC | 0xEC => {
            let a = addr as usize;
            out = (0..miso_len).map(|i| sys.flash.get(a + i).copied().unwrap_or(0xff)).collect();
        }
        0x02 | 0x12 | 0x32 | 0x38 => program(sys, addr, &data),
        0x20 | 0x21 => erase(sys, addr, 0x1000),
        0x52 => erase(sys, addr, 0x8000),
        0xD8 | 0xDC => erase(sys, addr, 0x10000),
        0x60 | 0xC7 => {
            if sys.p.flash_chip.wel {
                for b in sys.flash.iter_mut() {
                    *b = 0xff;
                }
                sys.p.flash_chip.dirty = true;
            }
        }
        0x4B => out = vec![0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0],
        0x5A => out = vec![0xff; miso_len],
        0xAB => out = vec![0x17],
        _ => {}
    }
    if miso_len > 0 {
        out.resize(miso_len, 0xff);
        set_wbuf(sys, &out);
    }
}

pub fn spi1_write(sys: &mut Sys, off: u32, v: u32) {
    match off {
        0x00 => {
            // CMD register: execute whatever is set
            if v & (1 << 18) != 0 {
                user_command(sys);
            } else if v & (1 << 30) != 0 {
                sys.p.flash_chip.wel = true;
            } else if v & (1 << 29) != 0 {
                sys.p.flash_chip.wel = false;
            } else if v & (1 << 28) != 0 {
                sys.p.spi_w[1][0] = JEDEC;
            } else if v & (1 << 27) != 0 {
                let s = status(sys) | (sys.p.flash_chip.status2 << 8);
                sys.p.set(B + 0x2C, s);
            } else if v & (1 << 26) != 0 {
                let s = sys.p.get(B + 0x2C);
                sys.p.flash_chip.status2 = (s >> 8) & 0xff;
                sys.p.flash_chip.wel = false;
            } else if v & (1 << 25) != 0 {
                let a = sys.p.get(B + 0x04);
                let len = (a >> 24) as usize;
                let len = if len == 0 { 64 } else { len };
                let d = wbuf_bytes(sys, len);
                program(sys, a & 0xff_ffff, &d);
            } else if v & (1 << 24) != 0 {
                let a = sys.p.get(B + 0x04) & 0xff_ffff;
                erase(sys, a, 0x1000);
            } else if v & (1 << 23) != 0 {
                let a = sys.p.get(B + 0x04) & 0xff_ffff;
                erase(sys, a, 0x10000);
            } else if v & (1 << 22) != 0 {
                if sys.p.flash_chip.wel {
                    for b in sys.flash.iter_mut() {
                        *b = 0xff;
                    }
                }
            } else if v & (1 << 31) != 0 {
                let a = (sys.p.get(B + 0x04) & 0xff_ffff) as usize;
                let n = (((sys.p.get(B + 0x28) & 0x3ff) + 8) / 8).max(1) as usize;
                let d: Vec<u8> = (0..n.min(64)).map(|i| sys.flash.get(a + i).copied().unwrap_or(0xff)).collect();
                set_wbuf(sys, &d);
            }
        }
        0x58..=0x94 => sys.p.spi_w[1][((off - 0x58) / 4) as usize] = v,
        _ => sys.p.set(B + off, v),
    }
}
