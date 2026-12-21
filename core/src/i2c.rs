//! I2C0 master controller (command-list engine) and the devices on the
//! bus: PCF8563-compatible RTC (0x51) and CW2017 fuel gauge (0x63) on both
//! boards, plus a QMI8658 IMU (0x6B) on the X4C or the GT911 touch controller
//! (0x5D/0x14) on the X4 Pro. Transactions complete instantly.
use crate::periph::{Periph, CPU_HZ};
use std::collections::VecDeque;

const BASE: u32 = 0x6001_3000;

// interrupt bits
const INT_END_DETECT: u32 = 1 << 3;
const INT_BYTE_DONE: u32 = 1 << 4;
const INT_TRANS_COMPLETE: u32 = 1 << 7;
const INT_NACK: u32 = 1 << 10;

/// A register-file style I2C slave.
pub struct Device {
    pub addr: u8,
    pub regs: [u8; 256],
    ptr: u8,
}

#[derive(Clone, Copy)]
enum Target {
    Dev(usize),
    Touch,
}

pub struct I2cBus {
    pub int_raw: u32,
    tx: VecDeque<u8>,
    rx: VecDeque<u8>,
    /// Device addressed in the current transaction (None: not addressed / NACKed).
    cur: Option<Target>,
    read_mode: bool,
    /// Next written byte is an address byte (after START/RESTART).
    want_addr: bool,
    /// First data byte of a write sets the register pointer.
    want_ptr: bool,
    pub devices: Vec<Device>,
    pub touch: Option<crate::touch::Gt911>,
    /// Unix time (seconds) of the RTC at emulated time zero.
    pub rtc_base: i64,
}

impl I2cBus {
    pub fn new() -> Self {
        let mut gauge = Device { addr: 0x63, regs: [0; 256], ptr: 0 };
        gauge.regs[0x00] = 0x0D; // version: running
        let mv = 3950.0f64; // cell voltage
        let raw = (mv / 0.3125) as u16; // 312.5 uV/LSB
        gauge.regs[0x02] = (raw >> 8) as u8;
        gauge.regs[0x03] = raw as u8;
        gauge.regs[0x04] = 87; // SOC %
        let mut imu = Device { addr: 0x6B, regs: [0; 256], ptr: 0 };
        imu.regs[0x00] = 0x05; // WHO_AM_I
        imu.regs[0x01] = 0x7C; // revision
        // accelerometer at rest, +1g on Z (default 2g range: 16384 LSB/g)
        imu.regs[0x39] = 0x00;
        imu.regs[0x3A] = 0x40;
        let rtc = Device { addr: 0x51, regs: [0; 256], ptr: 0 };
        I2cBus {
            int_raw: 0,
            tx: VecDeque::new(),
            rx: VecDeque::new(),
            cur: None,
            read_mode: false,
            want_addr: true,
            want_ptr: false,
            devices: vec![rtc, gauge, imu],
            touch: None,
            rtc_base: 1_767_225_600, // 2026-01-01; the front-end sets the host time
        }
    }

    /// The X4 Pro bus: no IMU, a GT911 instead.
    pub fn set_board(&mut self, board: crate::board::Board) {
        if board.has_touch() {
            self.devices.retain(|d| d.addr != 0x6B);
            self.touch = Some(crate::touch::Gt911::new());
        }
    }

    fn now(&self, cycles: u64) -> i64 {
        self.rtc_base + (cycles / CPU_HZ) as i64
    }

    fn dev_read(&mut self, idx: usize, cycles: u64) -> u8 {
        let now = self.now(cycles);
        let d = &mut self.devices[idx];
        let r = d.ptr;
        d.ptr = d.ptr.wrapping_add(1);
        if d.addr == 0x51 && (2..=8).contains(&r) {
            let t = civil(now);
            let bcd = |v: u32| (((v / 10) << 4) | (v % 10)) as u8;
            return match r {
                2 => bcd(t.5),
                3 => bcd(t.4),
                4 => bcd(t.3),
                5 => bcd(t.2),
                6 => t.6 as u8,
                7 => bcd(t.1) | if t.0 >= 2100 { 0x80 } else { 0 },
                _ => bcd(t.0 % 100),
            };
        }
        d.regs[r as usize]
    }

    fn dev_write(&mut self, idx: usize, v: u8, cycles: u64) {
        let d = &mut self.devices[idx];
        let r = d.ptr;
        d.ptr = d.ptr.wrapping_add(1);
        d.regs[r as usize] = v;
        if d.addr == 0x51 && r == 8 {
            // year written last: set the clock from regs 2..8
            let b = |x: u8| ((x >> 4) * 10 + (x & 0xf)) as i64;
            let g = &d.regs;
            let year = 2000 + b(g[8]) + if g[7] & 0x80 != 0 { 100 } else { 0 };
            let days = days_from_civil(year, b(g[7] & 0x1f), b(g[5] & 0x3f));
            let t = days * 86400 + b(g[4] & 0x3f) * 3600 + b(g[3] & 0x7f) * 60 + b(g[2] & 0x7f);
            self.rtc_base = t - (cycles / CPU_HZ) as i64;
        }
    }

    fn write_byte(&mut self, v: u8, cycles: u64) -> bool {
        if self.want_addr {
            self.want_addr = false;
            let a = v >> 1;
            self.read_mode = v & 1 != 0;
            self.cur = self.devices.iter().position(|d| d.addr == a).map(Target::Dev);
            if self.cur.is_none() {
                if let Some(t) = self.touch.as_mut().filter(|t| t.present() && t.addr == a) {
                    if !self.read_mode {
                        t.start_write();
                    }
                    self.cur = Some(Target::Touch);
                }
            }
            self.want_ptr = !self.read_mode;
            return self.cur.is_some();
        }
        let Some(cur) = self.cur else { return false };
        let i = match cur {
            Target::Dev(i) => i,
            Target::Touch => {
                self.touch.as_mut().unwrap().write(v);
                return true;
            }
        };
        if self.want_ptr {
            self.want_ptr = false;
            self.devices[i].ptr = v;
        } else {
            self.dev_write(i, v, cycles);
        }
        true
    }

    /// Execute the command list (COMD0..7).
    fn run(p: &mut Periph) {
        let cycles = p.cycles;
        for n in 0..8 {
            let ra = BASE + 0x58 + 4 * n;
            let c = p.get(ra);
            let op = (c >> 11) & 7;
            let num = c & 0xff;
            let ack_check = c & (1 << 8) != 0;
            p.set(ra, c | 1 << 31);
            let bus = &mut p.i2c;
            match op {
                6 => {
                    // RSTART
                    bus.want_addr = true;
                }
                1 => {
                    // WRITE
                    for _ in 0..num {
                        let b = bus.tx.pop_front().unwrap_or(0xff);
                        let ack = bus.write_byte(b, cycles);
                        if !ack && ack_check {
                            bus.int_raw |= INT_NACK | INT_TRANS_COMPLETE;
                            bus.want_addr = true;
                            bus.cur = None;
                            return;
                        }
                    }
                    bus.int_raw |= INT_BYTE_DONE;
                }
                3 => {
                    // READ
                    for _ in 0..num {
                        let v = match bus.cur {
                            Some(Target::Dev(i)) if bus.read_mode => bus.dev_read(i, cycles),
                            Some(Target::Touch) if bus.read_mode => bus.touch.as_mut().unwrap().read(),
                            _ => 0xff,
                        };
                        if bus.rx.len() < 32 {
                            bus.rx.push_back(v);
                        }
                    }
                    bus.int_raw |= INT_BYTE_DONE;
                }
                2 => {
                    // STOP
                    bus.want_addr = true;
                    bus.cur = None;
                    bus.int_raw |= INT_TRANS_COMPLETE;
                    return;
                }
                4 => {
                    // END: pause until the next trans_start
                    bus.int_raw |= INT_END_DETECT;
                    return;
                }
                _ => {}
            }
        }
    }
}

pub fn read(p: &mut Periph, off: u32) -> u32 {
    let b = &mut p.i2c;
    match off {
        0x08 => {
            // SR: rxfifo_cnt [13:8], txfifo_cnt [23:18]
            ((b.rx.len() as u32) << 8) | ((b.tx.len() as u32) << 18)
        }
        0x1C => b.rx.pop_front().unwrap_or(0) as u32,
        0x20 => b.int_raw,
        0x2C => b.int_raw & p.get(BASE + 0x28),
        0x04 => p.get(BASE + off) & !(1 << 5),
        0xF8 => 0x2007_0201,
        _ => p.get(BASE + off),
    }
}

pub fn write(p: &mut Periph, off: u32, v: u32) {
    match off {
        0x04 => {
            p.set(BASE + off, v & !((1 << 5) | (1 << 11)));
            if v & (1 << 5) != 0 {
                I2cBus::run(p);
                p.irq_dirty = true;
                if p.i2c.touch.is_some() {
                    // clearing the touch status releases INT
                    p.gpio_update();
                }
            }
        }
        0x18 => {
            // FIFO_CONF: rx_fifo_rst bit12, tx_fifo_rst bit13
            if v & (1 << 12) != 0 {
                p.i2c.rx.clear();
            }
            if v & (1 << 13) != 0 {
                p.i2c.tx.clear();
            }
            p.set(BASE + off, v);
        }
        0x1C => {
            if p.i2c.tx.len() < 32 {
                p.i2c.tx.push_back(v as u8);
            }
        }
        0x24 => {
            p.i2c.int_raw &= !v;
            p.irq_dirty = true;
        }
        0x28 => {
            p.set(BASE + off, v);
            p.irq_dirty = true;
        }
        0x100..=0x17F => {
            // TXFIFO via the RAM window
            if p.i2c.tx.len() < 32 {
                p.i2c.tx.push_back(v as u8);
            }
        }
        _ => p.set(BASE + off, v),
    }
}

/// Unix seconds -> (year, month, day, hour, min, sec, weekday 0=Sunday).
pub fn civil(t: i64) -> (u32, u32, u32, u32, u32, u32, u32) {
    let days = t.div_euclid(86400);
    let secs = t.rem_euclid(86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    let wd = (days + 4).rem_euclid(7);
    (y as u32, m as u32, d as u32, (secs / 3600) as u32, (secs / 60 % 60) as u32, (secs % 60) as u32, wd as u32)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}
