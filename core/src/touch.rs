//! Goodix GT911 capacitive touch controller of the X4 Pro, on I2C0 with INT on
//! GPIO10, RST on GPIO4 and an active-low power rail on GPIO2.
//!
//! Single touch plus the capacitive Home key ("HaveKey", status bit 4). The
//! host's pointer events are queued as report frames; a frame is loaded into
//! the status/point registers once the firmware has cleared the previous one
//! (it writes 0 to 0x814E after each read), at most one per scan period; the
//! last one repeats every scan while the screen or key is touched. INT
//! is held low while a loaded frame is pending, so a CHANGE interrupt fires on
//! each new report.

use crate::board::{TOUCH_INT, TOUCH_PWR, TOUCH_RST};
use crate::periph::CPU_HZ;
use std::collections::VecDeque;

/// Register window modeled: 0x8040 (command) .. 0x8200.
const BASE: u16 = 0x8040;
const SIZE: usize = 0x1C0;
const STATUS: u16 = 0x814E;
const POINTS: u16 = 0x814F;
/// The panel as the digitizer sees it: mounted portrait.
const RAW_W: u16 = 480;
const RAW_H: u16 = 800;
/// One scan period (~100 Hz report rate).
const SCAN: u64 = CPU_HZ / 100;

#[derive(Clone, Copy, PartialEq, Debug)]
struct Frame {
    /// Raw digitizer coordinates (portrait).
    point: Option<(u16, u16)>,
    home: bool,
}

pub struct Gt911 {
    regs: Vec<u8>,
    ptr: u16,
    /// Bytes of the register pointer still expected in the current write.
    ptr_left: u8,
    /// 7-bit address, latched from the INT level when RST rises.
    pub addr: u8,
    powered: bool,
    in_reset: bool,
    pending: VecDeque<Frame>,
    /// Last state queued, to drop repeats.
    last: Frame,
    next_frame_at: u64,
}

impl Gt911 {
    pub fn new() -> Self {
        let mut regs = vec![0u8; SIZE];
        let mut put = |a: u16, v: &[u8]| {
            let o = (a - BASE) as usize;
            regs[o..o + v.len()].copy_from_slice(v);
        };
        put(0x8140, b"911\0"); // product ID
        put(0x8144, &[0x60, 0x10]); // firmware version
        put(0x8146, &RAW_W.to_le_bytes()); // x resolution
        put(0x8148, &RAW_H.to_le_bytes()); // y resolution
        put(0x814A, &[0x00]); // vendor
        // config block 0x8047..0x80FE: version, x/y max, touch count, module switch 1
        put(0x8047, &[0x41]);
        put(0x8048, &RAW_W.to_le_bytes());
        put(0x804A, &RAW_H.to_le_bytes());
        put(0x804C, &[0x05, 0x0D]);
        let sum = regs[(0x8047 - BASE) as usize..=(0x80FE - BASE) as usize].iter().fold(0u8, |s, &b| s.wrapping_add(b));
        regs[(0x80FF - BASE) as usize] = sum.wrapping_neg();
        regs[(0x8100 - BASE) as usize] = 1; // config fresh
        let idle = Frame { point: None, home: false };
        Gt911 {
            regs,
            ptr: 0,
            ptr_left: 0,
            addr: 0x5D,
            powered: false,
            in_reset: false,
            pending: VecDeque::new(),
            last: idle,
            next_frame_at: 0,
        }
    }

    fn reg(&self, a: u16) -> u8 {
        a.checked_sub(BASE).and_then(|o| self.regs.get(o as usize)).copied().unwrap_or(0)
    }

    fn set_reg(&mut self, a: u16, v: u8) {
        if let Some(r) = a.checked_sub(BASE).and_then(|o| self.regs.get_mut(o as usize)) {
            *r = v;
        }
    }

    /// Whether the controller answers on the bus.
    pub fn present(&self) -> bool {
        self.powered && !self.in_reset
    }

    /// Track the power rail, reset and address strap from the GPIO pads:
    /// `out`/`en` are the GPIO output levels and output enables.
    pub fn gpio(&mut self, out: u64, en: u64) {
        let level = |pin: u32| en & (1 << pin) == 0 || out & (1 << pin) != 0; // undriven pads pull up
        let powered = !level(TOUCH_PWR);
        let in_reset = !level(TOUCH_RST);
        if !powered || in_reset {
            if self.present() {
                // power or reset loss drops any report in flight
                self.set_reg(STATUS, 0);
                self.pending.clear();
            }
        } else if self.in_reset {
            // RST rising: INT low selects 0xBA/0xBB (0x5D), high 0x28/0x29 (0x14)
            self.addr = if level(TOUCH_INT) { 0x14 } else { 0x5D };
        }
        self.powered = powered;
        self.in_reset = in_reset;
    }

    /// INT pad level driven by the controller (true = released, pulled high).
    pub fn int_high(&self) -> bool {
        !(self.present() && self.reg(STATUS) & 0x80 != 0)
    }

    /// Start of a write transaction (after the address byte).
    pub fn start_write(&mut self) {
        self.ptr_left = 2;
    }

    pub fn write(&mut self, v: u8) {
        match self.ptr_left {
            2 => {
                self.ptr = (v as u16) << 8;
                self.ptr_left = 1;
            }
            1 => {
                self.ptr |= v as u16;
                self.ptr_left = 0;
            }
            _ => {
                self.set_reg(self.ptr, v);
                self.ptr = self.ptr.wrapping_add(1);
            }
        }
    }

    pub fn read(&mut self) -> u8 {
        let v = self.reg(self.ptr);
        self.ptr = self.ptr.wrapping_add(1);
        v
    }

    /// Host input in panel pixels (800x480 landscape, as displayed).
    pub fn set_input(&mut self, point: Option<(u32, u32)>, home: bool) {
        // The digitizer is mounted portrait, rotated against the panel: the
        // firmware swaps the axes and flips Y (BoardConfig XTEINK_X4_PRO).
        let point = point.map(|(x, y)| {
            let x = x.min(RAW_H as u32 - 1) as u16;
            let y = y.min(RAW_W as u32 - 1) as u16;
            (RAW_W - 1 - y, x)
        });
        let f = Frame { point, home };
        if f == self.last || !self.present() {
            self.last = f;
            return;
        }
        // a move replaces a queued move (a contact frame queued after another
        // one): presses, releases and key edges are all kept
        let n = self.pending.len();
        if let Some(q) = self.pending.back_mut() {
            if q.point.is_some() && point.is_some() && q.home == home && n > 1 {
                *q = f;
                self.last = f;
                return;
            }
        }
        if self.pending.len() < 32 {
            self.pending.push_back(f);
        }
        self.last = f;
    }

    /// A contact or the Home key is held.
    fn held(&self) -> bool {
        self.last.point.is_some() || self.last.home
    }

    /// Load the next report once the previous one was consumed. Returns true
    /// when INT changed.
    pub fn tick(&mut self, now: u64) -> bool {
        if !self.present() || self.reg(STATUS) & 0x80 != 0 || now < self.next_frame_at {
            return false;
        }
        // while a finger or the Home key is down, the last report repeats
        // every scan: the stock firmware takes silence for a lift
        let f = match self.pending.pop_front() {
            Some(f) => f,
            None if self.held() => self.last,
            None => return false,
        };
        let mut status = 0x80 | if f.home { 0x10 } else { 0 };
        let mut rec = [0u8; 8];
        if let Some((x, y)) = f.point {
            status |= 1;
            rec[0] = 0; // track id
            rec[1..3].copy_from_slice(&x.to_le_bytes());
            rec[3..5].copy_from_slice(&y.to_le_bytes());
            rec[5..7].copy_from_slice(&24u16.to_le_bytes()); // contact size
        }
        for (i, b) in rec.iter().enumerate() {
            self.set_reg(POINTS + i as u16, *b);
        }
        self.set_reg(STATUS, status);
        self.next_frame_at = now + SCAN;
        true
    }

    /// Cycles until `tick` may load a queued report.
    pub fn cycles_to_event(&self, now: u64) -> Option<u64> {
        if (self.pending.is_empty() && !self.held()) || !self.present() || self.reg(STATUS) & 0x80 != 0 {
            None
        } else {
            Some(self.next_frame_at.saturating_sub(now).max(1))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> Gt911 {
        let mut t = Gt911::new();
        // rail on (GPIO2 driven low), INT driven low, RST released high
        let en = (1 << TOUCH_PWR) | (1 << TOUCH_INT) | (1 << TOUCH_RST);
        t.gpio(0, en);
        t.gpio(1 << TOUCH_RST, en);
        t.gpio(1 << TOUCH_RST, (1 << TOUCH_PWR) | (1 << TOUCH_RST));
        t
    }

    fn read(t: &mut Gt911, reg: u16, n: usize) -> Vec<u8> {
        t.start_write();
        t.write((reg >> 8) as u8);
        t.write(reg as u8);
        (0..n).map(|_| t.read()).collect()
    }

    fn clear(t: &mut Gt911) {
        t.start_write();
        for b in [0x81, 0x4E, 0x00] {
            t.write(b);
        }
    }

    #[test]
    fn unpowered_until_rail_low() {
        let mut t = Gt911::new();
        assert!(!t.present());
        t.gpio(1 << TOUCH_PWR, 1 << TOUCH_PWR);
        assert!(!t.present());
        let t = on();
        assert!(t.present());
        assert_eq!(t.addr, 0x5D);
    }

    #[test]
    fn product_id() {
        let mut t = on();
        assert_eq!(read(&mut t, 0x8140, 4), b"911\0");
    }

    #[test]
    fn tap_reports_press_then_release() {
        let mut t = on();
        // tap at panel (700, 100): raw X = 479 - 100, raw Y = 700
        t.set_input(Some((700, 100)), false);
        t.set_input(None, false);
        assert!(t.int_high());
        assert!(t.tick(0));
        assert!(!t.int_high());
        let s = read(&mut t, 0x814E, 1)[0];
        assert_eq!(s, 0x81);
        let p = read(&mut t, 0x8150, 4);
        assert_eq!(u16::from_le_bytes([p[0], p[1]]), 379);
        assert_eq!(u16::from_le_bytes([p[2], p[3]]), 700);
        // nothing new until the firmware clears the status
        assert!(!t.tick(SCAN));
        clear(&mut t);
        assert!(t.int_high());
        assert!(t.tick(SCAN));
        assert_eq!(read(&mut t, 0x814E, 1)[0], 0x80);
        clear(&mut t);
        assert!(!t.tick(10 * SCAN));
    }

    #[test]
    fn held_contact_repeats() {
        let mut t = on();
        t.set_input(Some((700, 100)), false);
        assert!(t.tick(0));
        clear(&mut t);
        assert_eq!(t.cycles_to_event(0), Some(SCAN));
        assert!(!t.tick(SCAN - 1));
        assert!(t.tick(SCAN));
        assert_eq!(read(&mut t, 0x814E, 1)[0], 0x81);
        clear(&mut t);
        t.set_input(None, false);
        assert!(t.tick(2 * SCAN));
        assert_eq!(read(&mut t, 0x814E, 1)[0], 0x80);
        clear(&mut t);
        assert_eq!(t.cycles_to_event(2 * SCAN), None);
        assert!(!t.tick(10 * SCAN));
    }

    #[test]
    fn home_key_bit() {
        let mut t = on();
        t.set_input(None, true);
        t.tick(0);
        assert_eq!(read(&mut t, 0x814E, 1)[0], 0x90);
        clear(&mut t);
        t.set_input(None, false);
        t.tick(SCAN);
        assert_eq!(read(&mut t, 0x814E, 1)[0], 0x80);
    }

    #[test]
    fn alternate_address_with_int_high() {
        let mut t = Gt911::new();
        let en = (1 << TOUCH_PWR) | (1 << TOUCH_INT) | (1 << TOUCH_RST);
        t.gpio(1 << TOUCH_INT, en);
        t.gpio((1 << TOUCH_INT) | (1 << TOUCH_RST), en);
        assert_eq!(t.addr, 0x14);
    }
}
