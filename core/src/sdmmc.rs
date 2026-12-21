//! SD/MMC host controller (Synopsys DesignWare, as in the ESP32-S3) with the
//! internal DMA controller, and an SDHC card model backed by a sparse disk.
//! Commands and transfers complete instantly.
use crate::bus::Sys;
use crate::cpu::Bus;
use crate::fat::{Disk, SECTOR};

// RINTSTS bits
const INT_RE: u32 = 1 << 1;
const INT_CMD_DONE: u32 = 1 << 2;
const INT_DTO: u32 = 1 << 3;
const INT_RTO: u32 = 1 << 8;
// IDSTS bits
const IDS_TI: u32 = 1 << 0;
const IDS_RI: u32 = 1 << 1;
const IDS_DU: u32 = 1 << 4;
const IDS_NIS: u32 = 1 << 8;
const IDS_AIS: u32 = 1 << 9;

pub struct SdHost {
    pub regs: [u32; 0x100],
    rintsts: u32,
    idsts: u32,
    // card state
    pub disk: Option<Disk>,
    rca: u16,
    app: bool,
    state: u32,
    pub reads: u64,
    pub writes: u64,
}

impl SdHost {
    pub fn new() -> Self {
        SdHost {
            regs: [0; 0x100],
            rintsts: 0,
            idsts: 0,
            disk: None,
            rca: 0,
            app: false,
            state: 0,
            reads: 0,
            writes: 0,
        }
    }

    fn reg(&self, off: u32) -> u32 {
        self.regs[(off as usize / 4) & 0xff]
    }

    pub fn irq(&self) -> bool {
        let ctrl = self.reg(0x00);
        let card = ctrl & (1 << 4) != 0 && self.rintsts & self.reg(0x24) != 0;
        let dma = self.idsts & self.reg(0x90) & 0x3ff != 0;
        card || dma
    }

    pub fn read(&mut self, off: u32, _now: u64) -> u32 {
        match off {
            0x00 => self.reg(0x00) & !0x7, // resets complete instantly
            0x2C => self.reg(0x2C) & !(1 << 31),
            0x40 => {
                if self.reg(0x00) & (1 << 4) != 0 {
                    self.rintsts & self.reg(0x24)
                } else {
                    0
                }
            }
            0x44 => self.rintsts,
            // STATUS: fifo empty, card present (data3), not busy
            0x48 => (1 << 2) | (1 << 8) | ((self.reg(0x2C) & 0x3f) << 11),
            0x50 => {
                // card detect (active low per slot)
                if self.disk.is_some() { 0 } else { 0x3 }
            }
            0x6C => 0x5342_270A,
            0x70 => 0x03C4_CC41 | (1 << 1), // HCON: 2 cards
            0x80 => self.reg(0x80) & !1,
            0x8C => self.idsts,
            0x800 => self.regs[0xff],
            _ => self.reg(off),
        }
    }

    fn r1(&self) -> u32 {
        (self.state << 9) | (1 << 8) | if self.app { 1 << 5 } else { 0 }
    }

    fn capacity_sectors(&self) -> u32 {
        self.disk.as_ref().map(|d| d.sectors).unwrap_or(0)
    }

    fn csd(&self) -> [u32; 4] {
        // CSD version 2.0: capacity = (C_SIZE + 1) * 512 KiB
        let c_size = (self.capacity_sectors() / 1024).saturating_sub(1);
        let mut b = [0u8; 16]; // b[0] = bits 127..120
        b[0] = 0x40;
        b[1] = 0x0E; // TAAC
        b[2] = 0x00; // NSAC
        b[3] = 0x32; // TRAN_SPEED 25 MHz
        b[4] = 0x5B; // CCC
        b[5] = 0x59; // CCC low nibble 5, READ_BL_LEN 9
        b[6] = 0x00;
        b[7] = ((c_size >> 16) & 0x3f) as u8;
        b[8] = (c_size >> 8) as u8;
        b[9] = c_size as u8;
        b[10] = 0x7F; // ERASE_BLK_EN, SECTOR_SIZE
        b[11] = 0x80;
        b[12] = 0x0A; // R2W_FACTOR, WRITE_BL_LEN 9
        b[13] = 0x40;
        b[14] = 0x00;
        b[15] = 0x01;
        be128(&b)
    }

    fn cid(&self) -> [u32; 4] {
        let mut b = [0u8; 16];
        b[0] = 0x03; // MID
        b[1] = b'X';
        b[2] = b'E';
        b[3..8].copy_from_slice(b"XTEMU");
        b[8] = 0x10; // PRV 1.0
        b[9..13].copy_from_slice(&0x1234_5678u32.to_be_bytes());
        b[13] = 0x01; // MDT
        b[14] = 0x9A;
        b[15] = 0x01;
        be128(&b)
    }
}

fn be128(b: &[u8; 16]) -> [u32; 4] {
    // resp[0] holds bits 31..0
    let w = |i: usize| u32::from_be_bytes(b[i..i + 4].try_into().unwrap());
    [w(12), w(8), w(4), w(0)]
}

enum Data {
    None,
    Read(Vec<u8>),
    Write(u32), // start block
}

pub fn write(sys: &mut Sys, off: u32, v: u32) {
    let sd = &mut sys.p.sd;
    match off {
        0x00 => {
            sd.regs[0] = v & !0x7;
            if v & 1 != 0 {
                sd.rintsts = 0;
            }
            sys.p.irq_dirty = true;
        }
        0x44 => {
            sd.rintsts &= !v;
            sys.p.irq_dirty = true;
        }
        0x8C => {
            sd.idsts &= !v;
            if sd.idsts & 0xff & !(IDS_TI | IDS_RI) == 0 {
                sd.idsts &= !IDS_AIS;
            }
            if sd.idsts & (IDS_TI | IDS_RI) == 0 {
                sd.idsts &= !IDS_NIS;
            }
            sys.p.irq_dirty = true;
        }
        0x24 | 0x90 => {
            sd.regs[off as usize / 4] = v;
            sys.p.irq_dirty = true;
        }
        0x800 => sd.regs[0xff] = v,
        0x2C => {
            sd.regs[0x2C / 4] = v;
            if v & (1 << 31) != 0 {
                command(sys, v);
                sys.p.sd.regs[0x2C / 4] &= !(1 << 31);
                sys.p.irq_dirty = true;
            }
        }
        _ if off < 0x400 => sd.regs[off as usize / 4] = v,
        _ => {}
    }
}

fn command(sys: &mut Sys, cmd: u32) {
    if cmd & (1 << 21) != 0 {
        return; // clock update only
    }
    let sd = &mut sys.p.sd;
    let idx = cmd & 0x3f;
    let arg = sd.reg(0x28);
    let data_expected = cmd & (1 << 9) != 0;
    let present = sd.disk.is_some();
    let app = sd.app;
    sd.app = false;
    let mut resp: Option<[u32; 4]> = None;
    let mut data = Data::None;
    let bytcnt = sd.reg(0x20);
    if !present {
        sd.rintsts |= INT_RTO | INT_CMD_DONE;
        return;
    }
    let r1 = |sd: &SdHost| Some([sd.r1(), 0, 0, 0]);
    match (app, idx) {
        (_, 0) => {
            sd.state = 0;
            sd.rca = 0;
            resp = Some([0; 4]);
        }
        (false, 8) => resp = Some([arg & 0xfff, 0, 0, 0]),
        (false, 55) => {
            sd.app = true;
            resp = r1(sd);
        }
        (true, 41) => {
            sd.state = 1; // ready
            resp = Some([0xC0FF_8000, 0, 0, 0]);
        }
        (false, 2) => {
            sd.state = 2; // ident
            resp = Some(sd.cid());
        }
        (false, 3) => {
            sd.rca = 0xAAAA;
            sd.state = 3; // stby
            resp = Some([(sd.rca as u32) << 16 | (3 << 9) | (1 << 8), 0, 0, 0]);
        }
        (false, 9) => resp = Some(sd.csd()),
        (false, 10) => resp = Some(sd.cid()),
        (false, 7) => {
            resp = r1(sd);
            sd.state = if arg >> 16 == sd.rca as u32 { 4 } else { 3 };
        }
        (false, 13) => resp = r1(sd),
        (true, 6) | (false, 16) | (false, 23) | (true, 23) | (true, 42) => resp = r1(sd),
        (false, 12) => {
            resp = r1(sd);
            sd.state = 4;
        }
        (true, 51) => {
            resp = r1(sd);
            // SCR: SD 3.0, 1- and 4-bit buses
            data = Data::Read(vec![0x02, 0x35, 0x80, 0x00, 0, 0, 0, 0]);
        }
        (true, 13) => {
            resp = r1(sd);
            let mut s = vec![0u8; 64];
            s[8] = 0x02; // speed class 4
            data = Data::Read(s);
        }
        (false, 6) => {
            resp = r1(sd);
            let mut s = vec![0u8; 64];
            s[0] = 0x00;
            s[1] = 0x01; // max current
            s[13] = 0x03; // group 1 supports default + high speed
            s[16] = if arg & 0xf == 1 { 0x01 } else { 0x00 };
            data = Data::Read(s);
        }
        (false, 17) | (false, 18) => {
            if std::env::var("XT_SD").is_ok() { eprintln!("[sd] read lba={} bytes={}", arg, bytcnt); }
            resp = r1(sd);
            let n = (bytcnt as usize).max(SECTOR) / SECTOR;
            let mut buf = vec![0u8; n * SECTOR];
            let disk = sd.disk.as_ref().unwrap();
            for i in 0..n {
                disk.read(arg + i as u32, &mut buf[i * SECTOR..(i + 1) * SECTOR]);
            }
            sd.reads += n as u64;
            buf.truncate(bytcnt as usize);
            data = Data::Read(buf);
        }
        (false, 24) | (false, 25) => {
            if std::env::var("XT_SD").is_ok() { eprintln!("[sd] write lba={} bytes={}", arg, bytcnt); }
            resp = r1(sd);
            data = Data::Write(arg);
        }
        (false, 32) | (false, 33) | (false, 38) => resp = r1(sd),
        _ => {}
    }
    match resp {
        None => {
            sd.rintsts |= INT_RTO | INT_CMD_DONE;
            return;
        }
        Some(r) => {
            sd.regs[0x30 / 4..0x40 / 4].copy_from_slice(&r);
            sd.rintsts |= INT_CMD_DONE;
        }
    }
    if !data_expected {
        return;
    }
    match data {
        Data::Read(buf) => {
            let ok = dma(sys, Some(&buf), bytcnt as usize).is_some();
            let sd = &mut sys.p.sd;
            if ok {
                sd.idsts |= IDS_RI | IDS_NIS;
            }
            sd.rintsts |= INT_DTO;
        }
        Data::Write(lba) => {
            let got = dma(sys, None, bytcnt as usize);
            let sd = &mut sys.p.sd;
            if let Some(buf) = got {
                let disk = sd.disk.as_mut().unwrap();
                for (i, blk) in buf.chunks(SECTOR).enumerate() {
                    let mut s = [0u8; SECTOR];
                    s[..blk.len()].copy_from_slice(blk);
                    disk.write(lba + i as u32, &s);
                }
                sd.writes += buf.len().div_ceil(SECTOR) as u64;
                sd.idsts |= IDS_TI | IDS_NIS;
            }
            sd.rintsts |= INT_DTO;
        }
        Data::None => {
            sys.p.sd.rintsts |= INT_DTO | INT_RE;
        }
    }
}

/// Walk the IDMAC descriptor chain. With `src`, copy it to memory; without,
/// gather `len` bytes from memory.
fn dma(sys: &mut Sys, src: Option<&[u8]>, len: usize) -> Option<Vec<u8>> {
    let mut desc = sys.p.sd.reg(0x88);
    let mut pos = 0usize;
    let mut out = Vec::with_capacity(if src.is_none() { len } else { 0 });
    for _ in 0..4096 {
        if pos >= len {
            break;
        }
        let d0 = sys.read32(0, desc);
        if d0 & (1 << 31) == 0 {
            sys.p.sd.idsts |= IDS_DU | IDS_AIS;
            return None;
        }
        let d1 = sys.read32(0, desc + 4);
        let buf = sys.read32(0, desc + 8);
        let next = sys.read32(0, desc + 12);
        let size = (d1 & 0x1fff) as usize;
        if std::env::var("XT_SD").is_ok() { eprintln!("[sd] desc {:08x} d0={:08x} size={} buf={:08x} next={:08x}", desc, d0, size, buf, next); }
        let n = size.min(len - pos);
        match src {
            Some(s) => {
                let mut i = 0;
                while i < n {
                    if i + 4 <= n && (buf + i as u32) & 3 == 0 {
                        let w = u32::from_le_bytes(s[pos + i..pos + i + 4].try_into().unwrap());
                        sys.write32(0, buf + i as u32, w);
                        i += 4;
                    } else {
                        sys.write8(0, buf + i as u32, s[pos + i] as u32);
                        i += 1;
                    }
                }
            }
            None => {
                for i in 0..n {
                    out.push(sys.read8(0, buf + i as u32) as u8);
                }
            }
        }
        pos += n;
        sys.write32(0, desc, d0 & !(1 << 31));
        if d0 & (1 << 2) != 0 {
            break; // last descriptor
        }
        desc = if d0 & (1 << 4) != 0 { next } else { desc + 16 };
    }
    sys.p.sd.regs[0x94 / 4] = desc;
    Some(out)
}
