//! Xtensa LX7 interpreter, configured like the ESP32-S3 cores
//! (windowed ABI, loops, booleans, MAC16, MUL/DIV32, single-precision FPU).

pub trait Bus {
    fn read8(&mut self, core: usize, addr: u32) -> u32;
    fn read16(&mut self, core: usize, addr: u32) -> u32;
    fn read32(&mut self, core: usize, addr: u32) -> u32;
    fn write8(&mut self, core: usize, addr: u32, v: u32);
    fn write16(&mut self, core: usize, addr: u32, v: u32);
    fn write32(&mut self, core: usize, addr: u32, v: u32);
    /// Fetch 4 bytes (little endian) for decoding at `addr`.
    fn fetch(&mut self, core: usize, addr: u32) -> u32;
    /// Called when the core executes WAITI / an unknown instruction etc.
    fn trace(&mut self, _core: usize, _msg: &str) {}
    /// True when a peripheral write changed interrupt state; the CPU loop
    /// yields so the machine can deliver it.
    fn irq_dirty(&self) -> bool {
        false
    }
}

// Special register numbers
pub const LBEG: usize = 0;
pub const LEND: usize = 1;
pub const LCOUNT: usize = 2;
pub const SAR: usize = 3;
pub const BR: usize = 4;
pub const LITBASE: usize = 5;
pub const SCOMPARE1: usize = 12;
pub const ACCLO: usize = 16;
pub const ACCHI: usize = 17;
pub const M0: usize = 32;
pub const WINDOWBASE: usize = 72;
pub const WINDOWSTART: usize = 73;
pub const IBREAKENABLE: usize = 96;
pub const MEMCTL: usize = 97;
pub const ATOMCTL: usize = 99;
pub const DDR: usize = 104;
pub const IBREAKA0: usize = 128;
pub const DBREAKA0: usize = 144;
pub const DBREAKC0: usize = 160;
pub const CONFIGID0: usize = 176;
pub const EPC1: usize = 177;
pub const DEPC: usize = 192;
pub const EPS2: usize = 194;
pub const CONFIGID1: usize = 208;
pub const EXCSAVE1: usize = 209;
pub const CPENABLE: usize = 224;
pub const INTERRUPT: usize = 226;
pub const INTCLEAR: usize = 227;
pub const INTENABLE: usize = 228;
pub const PS: usize = 230;
pub const VECBASE: usize = 231;
pub const EXCCAUSE: usize = 232;
pub const DEBUGCAUSE: usize = 233;
pub const CCOUNT: usize = 234;
pub const PRID: usize = 235;
pub const ICOUNT: usize = 236;
pub const ICOUNTLEVEL: usize = 237;
pub const EXCVADDR: usize = 238;
pub const CCOMPARE0: usize = 240;
pub const MISC0: usize = 244;

// PS bits
const PS_INTLEVEL: u32 = 0xf;
const PS_EXCM: u32 = 1 << 4;
const PS_UM: u32 = 1 << 5;
const PS_OWB_SHIFT: u32 = 8;
const PS_OWB: u32 = 0xf << 8;
const PS_CALLINC_SHIFT: u32 = 16;
const PS_CALLINC: u32 = 3 << 16;
const PS_WOE: u32 = 1 << 18;

// Exception causes
pub const CAUSE_ILLEGAL: u32 = 0;
pub const CAUSE_SYSCALL: u32 = 1;
pub const CAUSE_LEVEL1_INT: u32 = 4;
pub const CAUSE_ALLOCA: u32 = 5;
pub const CAUSE_DIVZERO: u32 = 6;
pub const CAUSE_LOAD_STORE_ERROR: u32 = 3;
pub const CAUSE_COPROC0_DISABLED: u32 = 32;

const VEC_KERNEL: u32 = 0x300;
const VEC_USER: u32 = 0x340;
const VEC_DOUBLE: u32 = 0x3c0;
const VEC_WOF4: u32 = 0x00;
const VEC_WUF4: u32 = 0x40;
const VEC_WOF8: u32 = 0x80;
const VEC_WUF8: u32 = 0xc0;
const VEC_WOF12: u32 = 0x100;
const VEC_WUF12: u32 = 0x140;
const EXCM_LEVEL: u32 = 3;

/// Interrupt level for each of the 32 CPU interrupts (ESP32-S3 config).
pub const INT_LEVEL: [u8; 32] = [
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 3, 1, 1, 7, 3, 5, 1, 1, 2, 2, 2, 3, 3, 4, 4, 5, 3, 4, 3, 4, 5,
];
/// Interrupts whose INTERRUPT bit is latched (edge, software, timer, profiling, NMI).
pub const INT_LATCHED: u32 = (1 << 6) | (1 << 7) | (1 << 10) | (1 << 11) | (1 << 14) | (1 << 15)
    | (1 << 16) | (1 << 22) | (1 << 28) | (1 << 29) | (1 << 30);
pub const INT_SOFTWARE: u32 = (1 << 7) | (1 << 29);
const INT_TIMER: [u32; 3] = [6, 15, 16];

const B4CONST: [u32; 16] = [
    0xffff_ffff, 1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 16, 32, 64, 128, 256,
];
const B4CONSTU: [u32; 16] = [32768, 65536, 2, 3, 4, 5, 6, 7, 8, 10, 12, 16, 32, 64, 128, 256];

#[inline(always)]
fn sext(v: u32, bits: u32) -> u32 {
    let s = 32 - bits;
    (((v << s) as i32) >> s) as u32
}

pub struct Cpu {
    pub id: usize,
    pub phys: [u32; 64],
    pub pc: u32,
    pub sr: [u32; 256],
    pub ur_threadptr: u32,
    /// PIE (coprocessor 3) state: Q registers and user registers 0..=18.
    pub q: [[u8; 16]; 8],
    pub ur_pie: [u32; 19],
    pub fcr: u32,
    pub fsr: u32,
    pub f: [f32; 16],
    /// Latched interrupt bits (software/timer/edge).
    pub int_latched: u32,
    /// Level-sensitive interrupt lines driven by the interrupt matrix.
    pub int_level: u32,
    pub ccount: u32,
    pub waiting: bool,
    pub stalled: bool,
    pub irq_check: bool,
    pub insn_count: u64,
    /// Exclusive monitor-less S32C1I is fine; no state needed.
    pub trace_unknown: u32,
    pub last_exc: u32,
    /// Recent general exceptions (cause, pc, excvaddr), for debugging.
    pub exc_log: std::collections::VecDeque<(u32, u32, u32)>,
    pub halt_reason: Option<String>,
    /// Side info for the FP divide/sqrt instruction templates (see exec_fp0).
    pub fside: [FSide; 16],
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FSide {
    None,
    Div(f32, f32),
    Sqrt(f32),
}

impl Cpu {
    pub fn new(id: usize) -> Self {
        let mut c = Cpu {
            id,
            phys: [0; 64],
            pc: 0x4000_0400,
            sr: [0; 256],
            ur_threadptr: 0,
            q: [[0; 16]; 8],
            ur_pie: [0; 19],
            fcr: 0,
            fsr: 0,
            f: [0.0; 16],
            int_latched: 0,
            int_level: 0,
            ccount: 0,
            waiting: false,
            stalled: id != 0,
            irq_check: false,
            insn_count: 0,
            trace_unknown: 0,
            last_exc: 0,
            exc_log: Default::default(),
            halt_reason: None,
            fside: [FSide::None; 16],
        };
        c.reset();
        c
    }

    pub fn reset(&mut self) {
        self.sr = [0; 256];
        self.sr[PS] = 0x1f;
        self.sr[WINDOWSTART] = 1;
        self.sr[WINDOWBASE] = 0;
        self.sr[PRID] = if self.id == 0 { 0xcdcd } else { 0xabab };
        self.sr[VECBASE] = 0x4000_0000;
        self.sr[CONFIGID0] = 0xc2f0_fffe;
        self.sr[CONFIGID1] = 0x2255_70b6;
        self.sr[ATOMCTL] = 0x28;
        self.int_latched = 0;
        self.waiting = false;
        self.irq_check = true;
    }

    #[inline(always)]
    pub fn a(&self, n: u32) -> u32 {
        self.phys[((self.sr[WINDOWBASE] * 4 + n) & 63) as usize]
    }
    #[inline(always)]
    pub fn set_a(&mut self, n: u32, v: u32) {
        let i = ((self.sr[WINDOWBASE] * 4 + n) & 63) as usize;
        self.phys[i] = v;
    }

    pub fn interrupt_reg(&self) -> u32 {
        self.int_latched | self.int_level
    }

    #[inline(always)]
    fn cintlevel(&self) -> u32 {
        let ps = self.sr[PS];
        let il = ps & PS_INTLEVEL;
        if ps & PS_EXCM != 0 {
            il.max(EXCM_LEVEL)
        } else {
            il
        }
    }

    /// Highest pending & enabled interrupt level.
    fn pending_level(&self) -> (u32, u32) {
        let p = self.interrupt_reg() & self.sr[INTENABLE];
        if p == 0 {
            return (0, 0);
        }
        let mut best = 0u32;
        let mut m = p;
        while m != 0 {
            let i = m.trailing_zeros();
            m &= m - 1;
            let l = INT_LEVEL[i as usize] as u32;
            if l > best {
                best = l;
            }
        }
        (best, p)
    }

    pub fn has_pending_irq(&self) -> bool {
        let (lvl, _) = self.pending_level();
        lvl > 0 && lvl > self.cintlevel()
    }

    /// Check and take an interrupt. Returns true if one was taken.
    pub fn check_interrupts(&mut self) -> bool {
        let (level, _) = self.pending_level();
        if level == 0 {
            return false;
        }
        if level <= self.cintlevel() {
            return false;
        }
        self.waiting = false;
        if level > 1 {
            let l = level as usize;
            self.sr[EPC1 + l - 1] = self.pc;
            self.sr[EPS2 + l - 2] = self.sr[PS];
            self.sr[PS] = (self.sr[PS] & !PS_INTLEVEL) | level | PS_EXCM;
            let ofs = match level {
                2 => 0x180,
                3 => 0x1c0,
                4 => 0x200,
                5 => 0x240,
                6 => 0x280,
                _ => 0x2c0,
            };
            self.pc = self.sr[VECBASE].wrapping_add(ofs);
        } else {
            self.sr[EXCCAUSE] = CAUSE_LEVEL1_INT;
            self.sr[EPC1] = self.pc;
            let v = if self.sr[PS] & PS_UM != 0 { VEC_USER } else { VEC_KERNEL };
            self.sr[PS] |= PS_EXCM;
            self.pc = self.sr[VECBASE].wrapping_add(v);
        }
        true
    }

    /// Raise a general (level-1) exception at `pc`.
    pub fn exception(&mut self, pc: u32, cause: u32) {
        self.last_exc = cause;
        if self.exc_log.len() >= 8 {
            self.exc_log.pop_front();
        }
        self.exc_log.push_back((cause, pc, self.sr[EXCVADDR]));
        if self.sr[PS] & PS_EXCM != 0 {
            self.sr[DEPC] = pc;
            self.sr[EXCCAUSE] = cause;
            self.pc = self.sr[VECBASE].wrapping_add(VEC_DOUBLE);
        } else {
            self.sr[EPC1] = pc;
            self.sr[EXCCAUSE] = cause;
            let v = if self.sr[PS] & PS_UM != 0 { VEC_USER } else { VEC_KERNEL };
            self.pc = self.sr[VECBASE].wrapping_add(v);
        }
        self.sr[PS] |= PS_EXCM;
    }

    #[inline(always)]
    fn ws_rot(&self) -> u32 {
        // bit0 = WINDOWBASE+1
        let ws = self.sr[WINDOWSTART] & 0xffff;
        let rep = ws | (ws << 16);
        rep >> (self.sr[WINDOWBASE] + 1)
    }

    fn rotate_window(&mut self, n: i32) {
        self.sr[WINDOWBASE] = ((self.sr[WINDOWBASE] as i32 + n) & 15) as u32;
    }

    /// Raise a window overflow if any live frame lives in the `w` units after the current one.
    /// Returns true if an exception was raised.
    fn window_check(&mut self, pc: u32, w: u32) -> bool {
        let ws = self.ws_rot();
        let mask = (1u32 << w) - 1;
        if ws & mask == 0 {
            return false;
        }
        let n = ws.trailing_zeros() + 1;
        let wb = self.sr[WINDOWBASE];
        self.rotate_window(n as i32);
        self.sr[PS] = (self.sr[PS] & !PS_OWB) | (wb << PS_OWB_SHIFT) | PS_EXCM;
        self.sr[EPC1] = pc;
        let vec = match (ws >> n).trailing_zeros() {
            0 => VEC_WOF4,
            1 => VEC_WOF8,
            _ => VEC_WOF12,
        };
        self.pc = self.sr[VECBASE].wrapping_add(vec);
        true
    }

    fn timer_compare_hit(&mut self) {
        for i in 0..3 {
            if self.ccount == self.sr[CCOMPARE0 + i] {
                self.int_latched |= 1 << INT_TIMER[i];
                self.irq_check = true;
            }
        }
    }

    /// Cycles until the next CCOMPARE match (for fast-forwarding while idle).
    pub fn cycles_to_ccompare(&self) -> u32 {
        let mut best = u32::MAX;
        for i in 0..3 {
            if self.sr[INTENABLE] & (1 << INT_TIMER[i]) != 0 {
                let d = self.sr[CCOMPARE0 + i].wrapping_sub(self.ccount);
                let d = if d == 0 { u32::MAX } else { d };
                best = best.min(d);
            }
        }
        best
    }

    /// Advance the cycle counter by `n` without executing (idle / waiti).
    pub fn advance_idle(&mut self, n: u32) {
        for i in 0..3 {
            let d = self.sr[CCOMPARE0 + i].wrapping_sub(self.ccount);
            if d != 0 && d <= n {
                self.int_latched |= 1 << INT_TIMER[i];
                self.irq_check = true;
            }
        }
        self.ccount = self.ccount.wrapping_add(n);
    }

    fn read_sr(&mut self, n: usize) -> u32 {
        match n {
            INTERRUPT => self.interrupt_reg(),
            CCOUNT => self.ccount,
            WINDOWBASE | WINDOWSTART => self.sr[n],
            _ => self.sr[n],
        }
    }

    fn write_sr(&mut self, n: usize, v: u32) {
        match n {
            INTERRUPT => {
                // INTSET
                self.int_latched |= v & INT_SOFTWARE;
                self.irq_check = true;
            }
            INTCLEAR => {
                self.int_latched &= !(v & INT_LATCHED & !((1 << 6) | (1 << 15) | (1 << 16)));
                self.irq_check = true;
            }
            INTENABLE => {
                self.sr[n] = v;
                self.irq_check = true;
            }
            PS => {
                self.sr[n] = v & 0x0007_0fff;
                self.irq_check = true;
            }
            CCOUNT => self.ccount = v,
            CCOMPARE0 | 241 | 242 => {
                let i = n - CCOMPARE0;
                self.sr[n] = v;
                self.int_latched &= !(1 << INT_TIMER[i]);
                self.irq_check = true;
            }
            WINDOWBASE => self.sr[n] = v & 15,
            WINDOWSTART => self.sr[n] = v & 0xffff,
            LBEG | LEND | LCOUNT | SAR => {
                self.sr[n] = if n == SAR { v & 63 } else { v };
            }
            BR => self.sr[n] = v & 0xffff,
            PRID | CONFIGID0 | CONFIGID1 => {}
            ACCHI => self.sr[n] = sext(v & 0xff, 8),
            _ => self.sr[n] = v,
        }
    }

    fn read_ur(&mut self, n: u32) -> u32 {
        match n {
            231 => self.ur_threadptr,
            232 => self.fcr,
            233 => self.fsr,
            0..=18 => self.ur_pie[n as usize],
            _ => 0,
        }
    }
    fn write_ur(&mut self, n: u32, v: u32) {
        match n {
            231 => self.ur_threadptr = v,
            232 => self.fcr = v & 0xffff_f07f,
            233 => self.fsr = v & 0xffff_ff80,
            0..=18 => self.ur_pie[n as usize] = v,
            _ => {}
        }
    }

    #[inline(always)]
    fn br(&self, b: u32) -> bool {
        (self.sr[BR] >> b) & 1 != 0
    }
    #[inline(always)]
    fn set_br(&mut self, b: u32, v: bool) {
        if v {
            self.sr[BR] |= 1 << b;
        } else {
            self.sr[BR] &= !(1 << b);
        }
    }

    #[inline(always)]
    fn fp_enabled(&mut self, pc: u32) -> bool {
        if self.sr[CPENABLE] & 1 == 0 {
            self.exception(pc, CAUSE_COPROC0_DISABLED);
            false
        } else {
            true
        }
    }

    fn unknown(&mut self, bus: &mut impl Bus, pc: u32, insn: u32) {
        if insn & 0xf == 4 && crate::pie::decode(insn & 0xff_ffff).is_some() {
            if self.sr[CPENABLE] & (1 << 3) == 0 {
                self.exception(pc, CAUSE_COPROC0_DISABLED + 3);
                return;
            }
            if crate::pie::exec(self, bus, insn & 0xff_ffff) {
                self.seq(pc, 3);
                return;
            }
        }
        if self.trace_unknown < 50 {
            self.trace_unknown += 1;
            bus.trace(self.id, &format!("illegal/unimplemented insn {:06x} at {:08x}", insn & 0xffffff, pc));
        }
        self.exception(pc, CAUSE_ILLEGAL);
    }

    /// Execute up to `n` instructions. Returns the number executed.
    pub fn run(&mut self, bus: &mut impl Bus, n: u32) -> u32 {
        let mut i = 0;
        while i < n {
            if self.irq_check {
                self.irq_check = false;
                if self.check_interrupts() {
                    self.irq_check = true;
                }
            }
            if self.waiting || self.stalled {
                break;
            }
            self.step(bus);
            i += 1;
            if bus.irq_dirty() {
                break;
            }
        }
        i
    }

    #[inline(always)]
    pub fn step(&mut self, bus: &mut impl Bus) {
        let pc = self.pc;
        let raw = bus.fetch(self.id, pc);
        let insn = match raw & 0xf {
            0x8..=0xd => raw & 0xffff,
            0xe | 0xf => raw,
            _ => raw & 0xff_ffff,
        };
        self.ccount = self.ccount.wrapping_add(1);
        self.insn_count += 1;
        self.timer_compare_hit();
        // Lazy window overflow: touching a register that belongs to a live
        // caller frame (e.g. the rotw-based spill sequences in FreeRTOS) raises
        // an overflow exception. The register bound is conservative (largest
        // 4-bit field), which at worst spills a frame early.
        if self.sr[PS] & (PS_WOE | PS_EXCM) == PS_WOE {
            let free = (self.ws_rot() | 8).trailing_zeros();
            if free < 3 {
                let m = ((insn >> 4) & 0xf).max((insn >> 8) & 0xf).max((insn >> 12) & 0xf);
                if m / 4 > free && self.window_check(pc, m / 4) {
                    return;
                }
            }
        }
        self.exec(bus, pc, insn);
    }

    #[inline(always)]
    fn seq(&mut self, pc: u32, len: u32) {
        let npc = pc.wrapping_add(len);
        if npc == self.sr[LEND] && self.sr[LCOUNT] != 0 && self.sr[PS] & PS_EXCM == 0 {
            self.sr[LCOUNT] -= 1;
            self.pc = self.sr[LBEG];
        } else {
            self.pc = npc;
        }
    }

    fn exec(&mut self, bus: &mut impl Bus, pc: u32, insn: u32) {
        let op0 = insn & 0xf;
        let t = (insn >> 4) & 0xf;
        let s = (insn >> 8) & 0xf;
        let r = (insn >> 12) & 0xf;
        let id = self.id;
        match op0 {
            0x0 => self.exec_qrst(bus, pc, insn),
            0x1 => {
                // L32R
                let imm16 = insn >> 8;
                let off = (0xffff_0000 | imm16) << 2;
                let addr = ((pc.wrapping_add(3)) & !3).wrapping_add(off);
                let v = bus.read32(id, addr);
                self.set_a(t, v);
                self.seq(pc, 3);
            }
            0x2 => {
                // LSAI
                let imm8 = (insn >> 16) & 0xff;
                let base = self.a(s);
                match r {
                    0x0 => {
                        let v = bus.read8(id, base.wrapping_add(imm8));
                        self.set_a(t, v);
                    }
                    0x1 => {
                        let v = bus.read16(id, base.wrapping_add(imm8 << 1));
                        self.set_a(t, v);
                    }
                    0x2 => {
                        let v = bus.read32(id, base.wrapping_add(imm8 << 2));
                        self.set_a(t, v);
                    }
                    0x4 => bus.write8(id, base.wrapping_add(imm8), self.a(t)),
                    0x5 => bus.write16(id, base.wrapping_add(imm8 << 1), self.a(t)),
                    0x6 => bus.write32(id, base.wrapping_add(imm8 << 2), self.a(t)),
                    0x7 => { /* cache ops: no-op */ }
                    0x9 => {
                        let v = bus.read16(id, base.wrapping_add(imm8 << 1));
                        self.set_a(t, sext(v, 16));
                    }
                    0xa => {
                        // MOVI
                        let imm = sext((s << 8) | imm8, 12);
                        self.set_a(t, imm);
                    }
                    0xb => {
                        // L32AI
                        let v = bus.read32(id, base.wrapping_add(imm8 << 2) & !3);
                        self.set_a(t, v);
                    }
                    0xc => self.set_a(t, base.wrapping_add(sext(imm8, 8))),
                    0xd => self.set_a(t, base.wrapping_add(sext(imm8, 8) << 8)),
                    0xe => {
                        // S32C1I
                        let addr = base.wrapping_add(imm8 << 2) & !3;
                        let old = bus.read32(id, addr);
                        if old == self.sr[SCOMPARE1] {
                            bus.write32(id, addr, self.a(t));
                        }
                        self.set_a(t, old);
                    }
                    0xf => bus.write32(id, base.wrapping_add(imm8 << 2) & !3, self.a(t)),
                    _ => return self.unknown(bus, pc, insn),
                }
                self.seq(pc, 3);
            }
            0x3 => {
                // LSCI: FP loads/stores
                if !self.fp_enabled(pc) {
                    return;
                }
                let imm8 = (insn >> 16) & 0xff;
                let base = self.a(s);
                let addr = base.wrapping_add(imm8 << 2);
                match r {
                    0x0 => self.f[t as usize] = f32::from_bits(bus.read32(id, addr)),
                    0x4 => bus.write32(id, addr, self.f[t as usize].to_bits()),
                    0x8 => {
                        self.f[t as usize] = f32::from_bits(bus.read32(id, addr));
                        self.set_a(s, addr);
                    }
                    0xc => {
                        bus.write32(id, addr, self.f[t as usize].to_bits());
                        self.set_a(s, addr);
                    }
                    _ => return self.unknown(bus, pc, insn),
                }
                self.seq(pc, 3);
            }
            0x4 => {
                if crate::pie::decode(insn).is_some() {
                    self.unknown(bus, pc, insn)
                } else {
                    self.exec_mac16(bus, pc, insn)
                }
            }
            0x5 => {
                // CALLN
                let n = (insn >> 4) & 3;
                let off = sext(insn >> 6, 18) << 2;
                let target = (pc & !3).wrapping_add(off).wrapping_add(4);
                if n == 0 {
                    self.set_a(0, pc.wrapping_add(3));
                } else {
                    self.set_a(n << 2, (n << 30) | (pc.wrapping_add(3) & 0x3fff_ffff));
                    self.sr[PS] = (self.sr[PS] & !PS_CALLINC) | (n << PS_CALLINC_SHIFT);
                }
                self.pc = target;
            }
            0x6 => self.exec_si(bus, pc, insn),
            0x7 => {
                // B
                let imm8 = (insn >> 16) & 0xff;
                let target = pc.wrapping_add(4).wrapping_add(sext(imm8, 8));
                let as_ = self.a(s);
                let at = self.a(t);
                let taken = match r {
                    0x0 => as_ & at == 0,
                    0x1 => as_ == at,
                    0x2 => (as_ as i32) < (at as i32),
                    0x3 => as_ < at,
                    0x4 => !as_ & at == 0,
                    0x5 => (as_ >> (at & 31)) & 1 == 0,
                    0x6 | 0x7 => (as_ >> (((r & 1) << 4) | t)) & 1 == 0,
                    0x8 => as_ & at != 0,
                    0x9 => as_ != at,
                    0xa => (as_ as i32) >= (at as i32),
                    0xb => as_ >= at,
                    0xc => !as_ & at != 0,
                    0xd => (as_ >> (at & 31)) & 1 != 0,
                    _ => (as_ >> (((r & 1) << 4) | t)) & 1 != 0,
                };
                if taken {
                    self.pc = target;
                } else {
                    self.seq(pc, 3);
                }
            }
            0x8 => {
                // L32I.N
                let addr = self.a(s).wrapping_add(r << 2);
                let v = bus.read32(id, addr);
                self.set_a(t, v);
                self.seq(pc, 2);
            }
            0x9 => {
                // S32I.N
                let addr = self.a(s).wrapping_add(r << 2);
                bus.write32(id, addr, self.a(t));
                self.seq(pc, 2);
            }
            0xa => {
                let v = self.a(s).wrapping_add(self.a(t));
                self.set_a(r, v);
                self.seq(pc, 2);
            }
            0xb => {
                let imm = if t == 0 { 0xffff_ffff } else { t };
                let v = self.a(s).wrapping_add(imm);
                self.set_a(r, v);
                self.seq(pc, 2);
            }
            0xc => {
                // ST2
                if t & 8 == 0 {
                    // MOVI.N
                    let imm7 = ((t & 7) << 4) | r;
                    let v = if imm7 >= 96 { imm7.wrapping_sub(128) } else { imm7 };
                    self.set_a(s, v);
                    self.seq(pc, 2);
                } else {
                    let imm6 = ((t & 3) << 4) | r;
                    let target = pc.wrapping_add(4).wrapping_add(imm6);
                    let z = self.a(s) == 0;
                    let taken = if t & 4 == 0 { z } else { !z };
                    if taken {
                        self.pc = target;
                    } else {
                        self.seq(pc, 2);
                    }
                }
            }
            0xd => {
                // ST3
                match r {
                    0 => {
                        let v = self.a(s);
                        self.set_a(t, v);
                        self.seq(pc, 2);
                    }
                    0xf => match t {
                        0 => self.pc = self.a(0),
                        1 => self.retw(bus, pc),
                        2 => {
                            // BREAK.N -> debug exception; treat as nop unless debugger
                            bus.trace(id, &format!("BREAK.N at {:08x}", pc));
                            self.seq(pc, 2);
                        }
                        3 => self.seq(pc, 2),
                        6 => self.unknown(bus, pc, insn),
                        _ => self.unknown(bus, pc, insn),
                    },
                    _ => self.unknown(bus, pc, insn),
                }
            }
            _ => self.unknown(bus, pc, insn),
        }
    }

    fn retw(&mut self, bus: &mut impl Bus, pc: u32) {
        let a0 = self.a(0);
        let n = (a0 >> 30) & 3;
        let wb = self.sr[WINDOWBASE];
        let ws = self.sr[WINDOWSTART];
        let bit = |i: u32| 1u32 << (i & 15);
        let m = if ws & bit(wb.wrapping_sub(1)) != 0 {
            1
        } else if ws & bit(wb.wrapping_sub(2)) != 0 {
            2
        } else if ws & bit(wb.wrapping_sub(3)) != 0 {
            3
        } else {
            0
        };
        if n == 0 || (m != 0 && m != n) {
            bus.trace(self.id, &format!("illegal RETW at {:08x} a0={:08x} ws={:04x} wb={}", pc, a0, ws, wb));
            self.exception(pc, CAUSE_ILLEGAL);
            return;
        }
        let ret_pc = (pc & 0xc000_0000) | (a0 & 0x3fff_ffff);
        let owb = wb;
        self.rotate_window(-(n as i32));
        if ws & bit(self.sr[WINDOWBASE]) != 0 {
            self.sr[WINDOWSTART] &= !bit(owb);
            self.pc = ret_pc;
        } else {
            // underflow
            self.sr[PS] = (self.sr[PS] & !PS_OWB) | (owb << PS_OWB_SHIFT) | PS_EXCM;
            self.sr[EPC1] = pc;
            let v = match n {
                1 => VEC_WUF4,
                2 => VEC_WUF8,
                _ => VEC_WUF12,
            };
            self.pc = self.sr[VECBASE].wrapping_add(v);
        }
    }

    fn exec_si(&mut self, bus: &mut impl Bus, pc: u32, insn: u32) {
        let n = (insn >> 4) & 3;
        let m = (insn >> 6) & 3;
        let s = (insn >> 8) & 0xf;
        let r = (insn >> 12) & 0xf;
        match n {
            0 => {
                // J
                let off = sext(insn >> 6, 18);
                self.pc = pc.wrapping_add(4).wrapping_add(off);
            }
            1 => {
                // BZ
                let imm12 = insn >> 12;
                let target = pc.wrapping_add(4).wrapping_add(sext(imm12, 12));
                let v = self.a(s);
                let taken = match m {
                    0 => v == 0,
                    1 => v != 0,
                    2 => (v as i32) < 0,
                    _ => (v as i32) >= 0,
                };
                if taken {
                    self.pc = target
                } else {
                    self.seq(pc, 3)
                }
            }
            2 => {
                // BI0
                let imm8 = (insn >> 16) & 0xff;
                let target = pc.wrapping_add(4).wrapping_add(sext(imm8, 8));
                let v = self.a(s);
                let c = B4CONST[r as usize];
                let taken = match m {
                    0 => v == c,
                    1 => v != c,
                    2 => (v as i32) < (c as i32),
                    _ => (v as i32) >= (c as i32),
                };
                if taken {
                    self.pc = target
                } else {
                    self.seq(pc, 3)
                }
            }
            _ => {
                // BI1
                match m {
                    0 => {
                        // ENTRY
                        let imm = (insn >> 12) << 3;
                        let ps = self.sr[PS];
                        if s > 3 || (ps & (PS_WOE | PS_EXCM)) != PS_WOE {
                            bus.trace(self.id, &format!("illegal ENTRY at {:08x} ps={:08x}", pc, ps));
                            self.exception(pc, CAUSE_ILLEGAL);
                            return;
                        }
                        let callinc = (ps & PS_CALLINC) >> PS_CALLINC_SHIFT;
                        // eager overflow check for the whole new frame
                        if self.window_check(pc, callinc + 3) {
                            return;
                        }
                        let sp = self.a(s).wrapping_sub(imm);
                        self.set_a((callinc << 2) | (s & 3), sp);
                        self.rotate_window(callinc as i32);
                        let wb = self.sr[WINDOWBASE];
                        self.sr[WINDOWSTART] |= 1 << wb;
                        self.seq(pc, 3);
                    }
                    1 => {
                        let imm8 = (insn >> 16) & 0xff;
                        match r {
                            0 | 1 => {
                                let target = pc.wrapping_add(4).wrapping_add(sext(imm8, 8));
                                let b = self.br(s);
                                if b == (r == 1) {
                                    self.pc = target
                                } else {
                                    self.seq(pc, 3)
                                }
                            }
                            8 | 9 | 0xa => {
                                let v = self.a(s);
                                let lend = pc.wrapping_add(4).wrapping_add(imm8);
                                let enter = match r {
                                    8 => true,
                                    9 => v != 0,
                                    _ => (v as i32) > 0,
                                };
                                self.sr[LCOUNT] = v.wrapping_sub(1);
                                self.sr[LBEG] = pc.wrapping_add(3);
                                self.sr[LEND] = lend;
                                if enter {
                                    self.pc = pc.wrapping_add(3);
                                } else {
                                    self.pc = lend;
                                }
                            }
                            _ => self.unknown(bus, pc, insn),
                        }
                    }
                    _ => {
                        // BLTUI / BGEUI
                        let imm8 = (insn >> 16) & 0xff;
                        let target = pc.wrapping_add(4).wrapping_add(sext(imm8, 8));
                        let v = self.a(s);
                        let c = B4CONSTU[r as usize];
                        let taken = if m == 2 { v < c } else { v >= c };
                        if taken {
                            self.pc = target
                        } else {
                            self.seq(pc, 3)
                        }
                    }
                }
            }
        }
    }

    fn exec_qrst(&mut self, bus: &mut impl Bus, pc: u32, insn: u32) {
        let t = (insn >> 4) & 0xf;
        let s = (insn >> 8) & 0xf;
        let r = (insn >> 12) & 0xf;
        let op1 = (insn >> 16) & 0xf;
        let op2 = (insn >> 20) & 0xf;
        let id = self.id;
        match op1 {
            0 => match op2 {
                0 => {
                    // ST0
                    match r {
                        0 => {
                            let m = (t >> 2) & 3;
                            let n = t & 3;
                            match m {
                                0 => {
                                    if n == 0 {
                                        self.unknown(bus, pc, insn)
                                    } else {
                                        self.unknown(bus, pc, insn)
                                    }
                                }
                                2 => match n {
                                    0 => self.pc = self.a(s),
                                    1 => self.retw(bus, pc),
                                    2 => self.pc = self.a(s),
                                    _ => self.unknown(bus, pc, insn),
                                },
                                3 => {
                                    let target = self.a(s);
                                    if n == 0 {
                                        self.set_a(0, pc.wrapping_add(3));
                                    } else {
                                        self.set_a(n << 2, (n << 30) | (pc.wrapping_add(3) & 0x3fff_ffff));
                                        self.sr[PS] = (self.sr[PS] & !PS_CALLINC) | (n << PS_CALLINC_SHIFT);
                                    }
                                    self.pc = target;
                                }
                                _ => self.unknown(bus, pc, insn),
                            }
                        }
                        1 => {
                            // MOVSP at, as
                            let wb = self.sr[WINDOWBASE];
                            let ws = self.sr[WINDOWSTART];
                            let b = |i: u32| 1u32 << (i & 15);
                            if ws & (b(wb.wrapping_sub(3)) | b(wb.wrapping_sub(2)) | b(wb.wrapping_sub(1))) == 0 {
                                self.exception(pc, CAUSE_ALLOCA);
                                return;
                            }
                            let v = self.a(s);
                            self.set_a(t, v);
                            self.seq(pc, 3);
                        }
                        2 => {
                            // SYNC group: all nops
                            self.seq(pc, 3);
                        }
                        3 => {
                            match t {
                                0 => match s {
                                    0 => {
                                        // RFE
                                        self.sr[PS] &= !PS_EXCM;
                                        self.pc = self.sr[EPC1];
                                        self.irq_check = true;
                                    }
                                    2 => {
                                        // RFDE
                                        self.sr[PS] &= !PS_EXCM;
                                        self.pc = self.sr[DEPC];
                                        self.irq_check = true;
                                    }
                                    4 | 5 => {
                                        // RFWO / RFWU
                                        self.sr[PS] &= !PS_EXCM;
                                        let wb = self.sr[WINDOWBASE];
                                        if s == 4 {
                                            self.sr[WINDOWSTART] &= !(1 << wb);
                                        } else {
                                            self.sr[WINDOWSTART] |= 1 << wb;
                                        }
                                        self.sr[WINDOWBASE] = (self.sr[PS] & PS_OWB) >> PS_OWB_SHIFT;
                                        self.pc = self.sr[EPC1];
                                        self.irq_check = true;
                                    }
                                    _ => self.unknown(bus, pc, insn),
                                },
                                1 => {
                                    // RFI level
                                    let l = s as usize;
                                    if l < 2 || l > 7 {
                                        return self.unknown(bus, pc, insn);
                                    }
                                    self.sr[PS] = self.sr[EPS2 + l - 2];
                                    self.pc = self.sr[EPC1 + l - 1];
                                    self.irq_check = true;
                                }
                                _ => self.unknown(bus, pc, insn),
                            }
                        }
                        4 => {
                            // BREAK s, t
                            if self.trace_unknown < 50 {
                                self.trace_unknown += 1;
                                bus.trace(id, &format!("BREAK {},{} at {:08x}", s, t, pc));
                            }
                            self.halt_reason = Some(format!("BREAK {},{} at {:08x}", s, t, pc));
                            self.seq(pc, 3);
                        }
                        5 => {
                            if s == 0 {
                                self.exception(pc, CAUSE_SYSCALL);
                            } else {
                                // SIMCALL: nop
                                self.seq(pc, 3);
                            }
                        }
                        6 => {
                            // RSIL
                            let old = self.sr[PS];
                            self.set_a(t, old);
                            self.sr[PS] = (old & !PS_INTLEVEL) | s;
                            self.irq_check = true;
                            self.seq(pc, 3);
                        }
                        7 => {
                            // WAITI
                            self.sr[PS] = (self.sr[PS] & !PS_INTLEVEL) | s;
                            self.seq(pc, 3);
                            self.waiting = true;
                            self.irq_check = true;
                        }
                        8..=0xb => {
                            // ANY4/ALL4/ANY8/ALL8
                            let (cnt, all) = match r {
                                8 => (4, false),
                                9 => (4, true),
                                0xa => (8, false),
                                _ => (8, true),
                            };
                            let mask = ((1u32 << cnt) - 1) << s;
                            let b = self.sr[BR] & mask;
                            let v = if all { b == mask } else { b != 0 };
                            self.set_br(t, v);
                            self.seq(pc, 3);
                        }
                        _ => self.unknown(bus, pc, insn),
                    }
                }
                1 => self.alu(pc, r, self.a(s) & self.a(t)),
                2 => self.alu(pc, r, self.a(s) | self.a(t)),
                3 => self.alu(pc, r, self.a(s) ^ self.a(t)),
                4 => {
                    // ST1
                    match r {
                        0 => self.sr[SAR] = self.a(s) & 31,
                        1 => self.sr[SAR] = 32 - (self.a(s) & 31),
                        2 => self.sr[SAR] = (self.a(s) & 3) << 3,
                        3 => self.sr[SAR] = 32 - ((self.a(s) & 3) << 3),
                        4 => self.sr[SAR] = s | ((t & 1) << 4),
                        6 | 7 => {
                            // RER / WER: external registers, ignore
                            if r == 6 {
                                self.set_a(t, 0);
                            }
                        }
                        8 => {
                            let imm = sext(t, 4) as i32;
                            self.rotate_window(imm);
                        }
                        0xe => {
                            let v = self.a(s);
                            let res = if (v as i32) < 0 { (!v).leading_zeros() - 1 } else { v.leading_zeros().wrapping_sub(1) };
                            let res = if v == 0 || v == 0xffff_ffff { 31 } else { res };
                            self.set_a(t, res);
                        }
                        0xf => {
                            let v = self.a(s);
                            self.set_a(t, v.leading_zeros());
                        }
                        _ => return self.unknown(bus, pc, insn),
                    }
                    if self.sr[SAR] > 32 {
                        self.sr[SAR] &= 63;
                    }
                    self.seq(pc, 3);
                }
                5 => {
                    // TLB ops: ignore (identity map). RxTLB returns 0
                    if r == 3 || r == 7 || r == 0xb || r == 0xf || r == 5 || r == 0xd {
                        self.set_a(t, 0);
                    }
                    self.seq(pc, 3);
                }
                6 => {
                    let v = self.a(t);
                    let res = match s {
                        0 => v.wrapping_neg(),
                        1 => (v as i32).wrapping_abs() as u32,
                        _ => return self.unknown(bus, pc, insn),
                    };
                    self.alu(pc, r, res);
                }
                8 => self.alu(pc, r, self.a(s).wrapping_add(self.a(t))),
                9 => self.alu(pc, r, (self.a(s) << 1).wrapping_add(self.a(t))),
                0xa => self.alu(pc, r, (self.a(s) << 2).wrapping_add(self.a(t))),
                0xb => self.alu(pc, r, (self.a(s) << 3).wrapping_add(self.a(t))),
                0xc => self.alu(pc, r, self.a(s).wrapping_sub(self.a(t))),
                0xd => self.alu(pc, r, (self.a(s) << 1).wrapping_sub(self.a(t))),
                0xe => self.alu(pc, r, (self.a(s) << 2).wrapping_sub(self.a(t))),
                0xf => self.alu(pc, r, (self.a(s) << 3).wrapping_sub(self.a(t))),
                _ => self.unknown(bus, pc, insn),
            },
            1 => {
                // RST1
                match op2 {
                    0 | 1 => {
                        let sa = ((op2 & 1) << 4) | t;
                        let v = self.a(s);
                        let res = if sa == 0 { v } else { v << (32 - sa) };
                        // note: SLLI encodes 32-shift
                        self.alu(pc, r, res);
                    }
                    2 | 3 => {
                        let sa = ((op2 & 1) << 4) | s;
                        self.alu(pc, r, ((self.a(t) as i32) >> sa) as u32);
                    }
                    4 => self.alu(pc, r, self.a(t) >> s),
                    6 => {
                        // XSR
                        let sr = ((r << 4) | s) as usize;
                        if !self.sr_access_ok(sr) {
                            return self.unknown(bus, pc, insn);
                        }
                        let old = self.read_sr(sr);
                        let nv = self.a(t);
                        self.write_sr(sr, nv);
                        self.set_a(t, old);
                        self.seq(pc, 3);
                    }
                    8 => {
                        let sar = self.sr[SAR];
                        let v = ((self.a(s) as u64) << 32) | self.a(t) as u64;
                        self.alu(pc, r, (v >> sar) as u32);
                    }
                    9 => {
                        let sar = self.sr[SAR];
                        let v = self.a(t) as u64;
                        self.alu(pc, r, (v >> sar) as u32);
                    }
                    0xa => {
                        let sar = self.sr[SAR];
                        let v = self.a(s) as u64;
                        self.alu(pc, r, (v << (32 - sar.min(32))) as u32);
                    }
                    0xb => {
                        let sar = self.sr[SAR];
                        let v = self.a(t) as i32 as i64;
                        self.alu(pc, r, (v >> sar) as u32);
                    }
                    0xc => self.alu(pc, r, (self.a(s) & 0xffff) * (self.a(t) & 0xffff)),
                    0xd => {
                        let a = self.a(s) as u16 as i16 as i32;
                        let b = self.a(t) as u16 as i16 as i32;
                        self.alu(pc, r, a.wrapping_mul(b) as u32)
                    }
                    0xf => {
                        // IMP: LICT etc., RFDO/RFDD
                        self.seq(pc, 3);
                    }
                    _ => self.unknown(bus, pc, insn),
                }
            }
            2 => {
                // RST2
                match op2 {
                    0..=4 => {
                        let bs = self.br(s);
                        let bt = self.br(t);
                        let v = match op2 {
                            0 => bs && bt,
                            1 => bs && !bt,
                            2 => bs || bt,
                            3 => bs || !bt,
                            _ => bs ^ bt,
                        };
                        self.set_br(r, v);
                        self.seq(pc, 3);
                    }
                    6 => self.alu(pc, r, (self.a(s) < self.a(t)) as u32),
                    7 => self.alu(pc, r, ((self.a(s) as i32) < (self.a(t) as i32)) as u32),
                    8 => self.alu(pc, r, self.a(s).wrapping_mul(self.a(t))),
                    0xa => self.alu(pc, r, ((self.a(s) as u64 * self.a(t) as u64) >> 32) as u32),
                    0xb => {
                        let v = (self.a(s) as i32 as i64) * (self.a(t) as i32 as i64);
                        self.alu(pc, r, (v >> 32) as u32)
                    }
                    0xc..=0xf => {
                        let d = self.a(t);
                        if d == 0 {
                            self.exception(pc, CAUSE_DIVZERO);
                            return;
                        }
                        let n = self.a(s);
                        let v = match op2 {
                            0xc => n / d,
                            0xd => (n as i32).wrapping_div(d as i32) as u32,
                            0xe => n % d,
                            _ => (n as i32).wrapping_rem(d as i32) as u32,
                        };
                        self.alu(pc, r, v);
                    }
                    _ => self.unknown(bus, pc, insn),
                }
            }
            3 => {
                // RST3
                match op2 {
                    0 => {
                        let sr = ((r << 4) | s) as usize;
                        if !self.sr_access_ok(sr) {
                            return self.unknown(bus, pc, insn);
                        }
                        let v = self.read_sr(sr);
                        self.set_a(t, v);
                        self.seq(pc, 3);
                    }
                    1 => {
                        let sr = ((r << 4) | s) as usize;
                        if !self.sr_access_ok(sr) {
                            return self.unknown(bus, pc, insn);
                        }
                        let v = self.a(t);
                        self.write_sr(sr, v);
                        self.seq(pc, 3);
                    }
                    2 => {
                        let v = sext(self.a(s), t + 8);
                        self.alu(pc, r, v);
                    }
                    3 => {
                        let v = self.a(s) as i32;
                        let lim = 1i32 << (t + 7);
                        let res = v.clamp(-lim, lim - 1);
                        self.alu(pc, r, res as u32);
                    }
                    4 => self.alu(pc, r, (self.a(s) as i32).min(self.a(t) as i32) as u32),
                    5 => self.alu(pc, r, (self.a(s) as i32).max(self.a(t) as i32) as u32),
                    6 => self.alu(pc, r, self.a(s).min(self.a(t))),
                    7 => self.alu(pc, r, self.a(s).max(self.a(t))),
                    8..=0xb => {
                        let c = self.a(t);
                        let cond = match op2 {
                            8 => c == 0,
                            9 => c != 0,
                            0xa => (c as i32) < 0,
                            _ => (c as i32) >= 0,
                        };
                        if cond {
                            let v = self.a(s);
                            self.set_a(r, v);
                        }
                        self.seq(pc, 3);
                    }
                    0xc | 0xd => {
                        let b = self.br(t);
                        if b == (op2 == 0xd) {
                            let v = self.a(s);
                            self.set_a(r, v);
                        }
                        self.seq(pc, 3);
                    }
                    0xe => {
                        let ur = (s << 4) | t;
                        let v = self.read_ur(ur);
                        self.set_a(r, v);
                        self.seq(pc, 3);
                    }
                    _ => {
                        let ur = (r << 4) | s;
                        let v = self.a(t);
                        self.write_ur(ur, v);
                        self.seq(pc, 3);
                    }
                }
            }
            4 | 5 => {
                // EXTUI
                let shift = ((op1 & 1) << 4) | s;
                let mask = if op2 == 15 { 0xffff } else { (1u32 << (op2 + 1)) - 1 };
                self.alu(pc, r, (self.a(t) >> shift) & mask);
            }
            8 => {
                // LSCX
                if !self.fp_enabled(pc) {
                    return;
                }
                let addr = self.a(s).wrapping_add(self.a(t));
                match op2 {
                    0 => self.f[r as usize] = f32::from_bits(bus.read32(id, addr & !3)),
                    1 => {
                        self.f[r as usize] = f32::from_bits(bus.read32(id, addr & !3));
                        self.set_a(s, addr);
                    }
                    4 => bus.write32(id, addr & !3, self.f[r as usize].to_bits()),
                    5 => {
                        bus.write32(id, addr & !3, self.f[r as usize].to_bits());
                        self.set_a(s, addr);
                    }
                    _ => return self.unknown(bus, pc, insn),
                }
                self.seq(pc, 3);
            }
            9 => {
                // LSC4: L32E / S32E
                let off = (r << 2).wrapping_sub(64);
                let addr = self.a(s).wrapping_add(off) & !3;
                match op2 {
                    0 => {
                        let v = bus.read32(id, addr);
                        self.set_a(t, v);
                    }
                    4 => bus.write32(id, addr, self.a(t)),
                    5 => {
                        // S32NB (non-buffered store), offset is r*4
                        let a2 = self.a(s).wrapping_add(r << 2) & !3;
                        bus.write32(id, a2, self.a(t));
                    }
                    _ => return self.unknown(bus, pc, insn),
                }
                self.seq(pc, 3);
            }
            0xa => self.exec_fp0(bus, pc, insn),
            0xb => self.exec_fp1(bus, pc, insn),
            _ => self.unknown(bus, pc, insn),
        }
    }

    fn sr_access_ok(&self, _sr: usize) -> bool {
        true
    }

    #[inline(always)]
    fn alu(&mut self, pc: u32, r: u32, v: u32) {
        self.set_a(r, v);
        self.seq(pc, 3);
    }

    fn exec_fp0(&mut self, bus: &mut impl Bus, pc: u32, insn: u32) {
        let t = ((insn >> 4) & 0xf) as usize;
        let s = ((insn >> 8) & 0xf) as usize;
        let r = ((insn >> 12) & 0xf) as usize;
        let op2 = (insn >> 20) & 0xf;
        if !self.fp_enabled(pc) {
            return;
        }
        let fs = self.f[s];
        let ft = self.f[t];
        match op2 {
            0 => self.f[r] = fs + ft,
            1 => self.f[r] = fs - ft,
            2 => self.f[r] = fs * ft,
            4 => self.f[r] = fs.mul_add(ft, self.f[r]),
            5 => self.f[r] = (-fs).mul_add(ft, self.f[r]),
            6 => self.f[r] = fs.mul_add(ft, self.f[r]), // MADDN.S
            7 => {
                // DIVN.S: final step of a divide/sqrt template. The templates are tracked
                // through MKDADJ/MKSADJ -> ADDEXPM so we can produce the exact IEEE result.
                self.f[r] = match self.fside[r] {
                    FSide::Div(a, b) => a / b,
                    FSide::Sqrt(a) => a.sqrt(),
                    FSide::None => fs.mul_add(ft, self.f[r]),
                };
                self.fside[r] = FSide::None;
            }
            8..=0xb | 0xe => {
                let scale = (1u64 << t) as f32;
                let v = (fs as f64) * (scale as f64);
                let res: u32 = match op2 {
                    8 => round_half_even(v) as i32 as u32,
                    9 => sat_i32(v.trunc()),
                    0xa => sat_i32(v.floor()),
                    0xb => sat_i32(v.ceil()),
                    _ => {
                        let tv = v.trunc();
                        if tv.is_nan() || tv >= 4294967296.0 {
                            0xffff_ffff
                        } else if tv < 0.0 {
                            if tv < -2147483648.0 { 0x8000_0000 } else { (tv as i64) as u32 }
                        } else {
                            tv as u32
                        }
                    }
                };
                self.set_a(r as u32, res);
            }
            0xc => {
                let v = self.a(s as u32) as i32 as f64;
                self.f[r] = (v / (1u64 << t) as f64) as f32;
            }
            0xd => {
                let v = self.a(s as u32) as f64;
                self.f[r] = (v / (1u64 << t) as f64) as f32;
            }
            0xf => {
                // FP1OP by t
                match t {
                    0 => self.f[r] = fs,
                    1 => self.f[r] = fs.abs(),
                    3 => {
                        // CONST.S fr, imm(s)
                        self.f[r] = match s {
                            0 => 0.0,
                            1 => 1.0,
                            2 => 2.0,
                            3 => 0.5,
                            4 => 4.0,
                            5 => 0.25,
                            _ => 0.0,
                        };
                    }
                    4 => {
                        let v = self.f[s].to_bits();
                        self.set_a(r as u32, v);
                    }
                    5 => self.f[r] = f32::from_bits(self.a(s as u32)),
                    6 => self.f[r] = -fs,
                    7 => self.f[r] = 1.0 / nexp01(fs).abs().copysign(fs),
                    8 => self.f[r] = 1.0 / fs,
                    9 => self.f[r] = 1.0 / nexp01(fs).abs().sqrt(), // SQRT0.S (rsqrt of normalized)
                    0xa => self.f[r] = 1.0 / fs.sqrt(),
                    0xb => {
                        // NEXP01.S: (we keep value, flip sign as hw does: result = -mantissa in [1,2))
                        self.f[r] = nexp01(fs);
                    }
                    0xc => {
                        self.fside[r] = FSide::Sqrt(fs);
                        self.f[r] = 1.0;
                    }
                    0xd => {
                        self.fside[r] = FSide::Div(fs, self.f[r]);
                        self.f[r] = 1.0;
                    }
                    0xe => self.f[r] = addexp(self.f[r], fs),
                    0xf => {
                        self.fside[r] = self.fside[s];
                        self.f[r] = addexp(self.f[r], fs);
                    }
                    _ => return self.unknown(bus, pc, insn),
                }
            }
            _ => return self.unknown(bus, pc, insn),
        }
        self.seq(pc, 3);
    }


    fn exec_fp1(&mut self, bus: &mut impl Bus, pc: u32, insn: u32) {
        let t = ((insn >> 4) & 0xf) as usize;
        let s = ((insn >> 8) & 0xf) as usize;
        let r = ((insn >> 12) & 0xf) as usize;
        let op2 = (insn >> 20) & 0xf;
        if !self.fp_enabled(pc) {
            return;
        }
        let fs = self.f[s];
        let ft = self.f[t];
        match op2 {
            1..=7 => {
                let un = fs.is_nan() || ft.is_nan();
                let v = match op2 {
                    1 => un,
                    2 => fs == ft,
                    3 => un || fs == ft,
                    4 => fs < ft,
                    5 => un || fs < ft,
                    6 => fs <= ft,
                    _ => un || fs <= ft,
                };
                self.set_br(r as u32, v);
            }
            8..=0xb => {
                let c = self.a(t as u32);
                let cond = match op2 {
                    8 => c == 0,
                    9 => c != 0,
                    0xa => (c as i32) < 0,
                    _ => (c as i32) >= 0,
                };
                if cond {
                    self.f[r] = fs;
                }
            }
            0xc | 0xd => {
                let b = self.br(t as u32);
                if b == (op2 == 0xd) {
                    self.f[r] = fs;
                }
            }
            _ => return self.unknown(bus, pc, insn),
        }
        self.seq(pc, 3);
    }

    fn exec_mac16(&mut self, bus: &mut impl Bus, pc: u32, insn: u32) {
        let t = (insn >> 4) & 0xf;
        let s = (insn >> 8) & 0xf;
        let r = (insn >> 12) & 0xf;
        let op1 = (insn >> 16) & 0xf;
        let op2 = (insn >> 20) & 0xf;
        let id = self.id;
        // LDINC / LDDEC
        if op2 == 0 && op1 == 0 || op2 == 8 && op1 == 0 || op2 == 9 && op1 == 0 {
            // MACI/MACC sub-ops: LDINC (op2=8, op1=0), LDDEC (op2=9,op1=0)
        }
        match (op2, op1) {
            (8, 0) | (9, 0) => {
                // LDINC mw, as  / LDDEC
                let delta = if op2 == 8 { 4u32 } else { 0xffff_fffc };
                let addr = self.a(s).wrapping_add(delta);
                let v = bus.read32(id, addr & !3);
                self.sr[M0 + ((r >> 0) & 3) as usize] = v;
                self.set_a(s, addr);
                self.seq(pc, 3);
                return;
            }
            _ => {}
        }
        // multiply ops
        let half_x = (op1 >> 0) & 1; // first operand half
        let half_y = (op1 >> 1) & 1;
        let kind = op1 >> 2; // 0 UMUL, 1 MUL, 2 MULA, 3 MULS
        let (x, y): (u32, u32) = match op2 {
            7 => (self.a(s), self.a(t)), // AA
            6 => (self.sr[M0 + ((r >> 2) & 1) as usize], self.a(t)), // DA: mx = r bit? (x=m(rbit), y=at)
            5 => (self.a(s), self.sr[M0 + 2 + ((t >> 2) & 1) as usize]), // AD
            4 => (self.sr[M0 + ((r >> 2) & 1) as usize], self.sr[M0 + 2 + ((t >> 2) & 1) as usize]), // DD
            0..=3 => {
                // MACID/MACCD/MACIA/MACCA (with load)
                let (mx, my) = match op2 {
                    0 | 1 => (self.sr[M0 + ((r >> 2) & 1) as usize], self.sr[M0 + 2 + ((t >> 2) & 1) as usize]),
                    _ => (self.sr[M0 + ((r >> 2) & 1) as usize], self.a(t)),
                };
                // load part
                let delta = if op2 & 1 == 0 { 4u32 } else { 0xffff_fffc };
                let addr = self.a(s).wrapping_add(delta);
                let v = bus.read32(id, addr & !3);
                self.sr[M0 + (r & 3) as usize] = v;
                self.set_a(s, addr);
                (mx, my)
            }
            _ => return self.unknown(bus, pc, insn),
        };
        let xs = if half_x == 1 { x >> 16 } else { x & 0xffff };
        let ys = if half_y == 1 { y >> 16 } else { y & 0xffff };
        let acc = ((self.sr[ACCHI] as u64 & 0xff) << 32) | self.sr[ACCLO] as u64;
        let acc = ((acc << 24) as i64) >> 24;
        let prod: i64 = if kind == 0 {
            (xs as i64) * (ys as i64)
        } else {
            (xs as u16 as i16 as i64) * (ys as u16 as i16 as i64)
        };
        let nacc = match kind {
            0 | 1 => prod,
            2 => acc.wrapping_add(prod),
            _ => acc.wrapping_sub(prod),
        };
        self.sr[ACCLO] = nacc as u32;
        self.sr[ACCHI] = sext(((nacc >> 32) as u32) & 0xff, 8);
        self.seq(pc, 3);
    }
}

fn sat_i32(v: f64) -> u32 {
    if v.is_nan() {
        return 0x7fff_ffff;
    }
    if v >= 2147483648.0 {
        0x7fff_ffff
    } else if v < -2147483648.0 {
        0x8000_0000
    } else {
        v as i32 as u32
    }
}

fn round_half_even(v: f64) -> f64 {
    if v.is_nan() {
        return 2147483647.0;
    }
    let r = v.round();
    let r = if (v - v.trunc()).abs() == 0.5 { 2.0 * (v / 2.0).round() } else { r };
    r.clamp(-2147483648.0, 2147483647.0)
}

// Helpers for the division/sqrt templates. NEXP01 normalizes the exponent to 0 or 1
// (value in [1,4)) and negates; ADDEXP adds the exponent of fs to fr.
fn nexp01(x: f32) -> f32 {
    if x == 0.0 || !x.is_finite() {
        return -x;
    }
    let e = x.abs().log2().floor() as i32;
    let p = e - (e & 1);
    let m = (x.abs() as f64) * (2f64).powi(-p);
    -(m as f32).copysign(x)
}
fn addexp(r: f32, s: f32) -> f32 {
    if s == 0.0 || !s.is_finite() {
        return r;
    }
    let e = s.abs().log2().floor() as i32;
    ((r as f64) * (2f64).powi(e)) as f32
}
