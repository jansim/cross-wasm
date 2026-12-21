//! The ESP32-S3 "PIE" SIMD extension (coprocessor 3, `ee.*` instructions):
//! the subset used by the firmware's image kernels, the JPEG colour
//! converter and the FreeRTOS coprocessor context switch. Encodings were
//! derived from the toolchain assembler with tools/pie_encodings.py.
use crate::cpu::{Bus, Cpu};

pub struct F {
    pub kind: u8,
    pub step: i32,
    pub signed: bool,
    pub bits: &'static [u8],
}

pub struct Op {
    pub name: &'static str,
    pub mask: u32,
    pub matches: u32,
    pub fields: &'static [F],
}

impl F {
    fn get(&self, insn: u32) -> i32 {
        let mut v: u32 = 0;
        for (i, &b) in self.bits.iter().enumerate() {
            v |= ((insn >> b) & 1) << i;
        }
        let n = self.bits.len() as u32;
        let v = if self.signed && v >> (n - 1) & 1 != 0 { v as i32 - (1 << n) } else { v as i32 };
        v * self.step
    }
}

pub static OPS: &[Op] = &[
    Op { name: "ee.andq", mask: 0xcf730f, matches: 0xcd3004, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'q', step: 1, signed: false, bits: &[4, 6, 7] }, F { kind: b'q', step: 1, signed: false, bits: &[5, 10, 11] }] },
    Op { name: "ee.orq", mask: 0xcf730f, matches: 0xcd7004, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'q', step: 1, signed: false, bits: &[4, 6, 7] }, F { kind: b'q', step: 1, signed: false, bits: &[5, 10, 11] }] },
    Op { name: "ee.xorq", mask: 0xcf730f, matches: 0xcd3104, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'q', step: 1, signed: false, bits: &[4, 6, 7] }, F { kind: b'q', step: 1, signed: false, bits: &[5, 10, 11] }] },
    Op { name: "ee.movi.32.a", mask: 0xcf730f, matches: 0xcd7104, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'a', step: 1, signed: false, bits: &[4, 5, 6, 7] }, F { kind: b'i', step: 1, signed: false, bits: &[10, 11] }] },
    Op { name: "ee.movi.32.q", mask: 0xcf730f, matches: 0xcd3204, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'a', step: 1, signed: false, bits: &[4, 5, 6, 7] }, F { kind: b'i', step: 1, signed: false, bits: &[10, 11] }] },
    Op { name: "ee.vadds.s16", mask: 0xcf20ff, matches: 0x8e0064, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'q', step: 1, signed: false, bits: &[8, 9, 10] }, F { kind: b'q', step: 1, signed: false, bits: &[11, 12, 14] }] },
    Op { name: "ee.vadds.s8", mask: 0xcf20ff, matches: 0x8e0084, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'q', step: 1, signed: false, bits: &[8, 9, 10] }, F { kind: b'q', step: 1, signed: false, bits: &[11, 12, 14] }] },
    Op { name: "ee.vsubs.s16", mask: 0xcf20ff, matches: 0x8e20d4, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'q', step: 1, signed: false, bits: &[8, 9, 10] }, F { kind: b'q', step: 1, signed: false, bits: &[11, 12, 14] }] },
    Op { name: "ee.vcmp.eq.s16", mask: 0xcf20ff, matches: 0x8e0094, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'q', step: 1, signed: false, bits: &[8, 9, 10] }, F { kind: b'q', step: 1, signed: false, bits: &[11, 12, 14] }] },
    Op { name: "ee.vmax.s16", mask: 0xcf20ff, matches: 0x8e2024, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'q', step: 1, signed: false, bits: &[8, 9, 10] }, F { kind: b'q', step: 1, signed: false, bits: &[11, 12, 14] }] },
    Op { name: "ee.vmin.s16", mask: 0xcf20ff, matches: 0x8e2054, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'q', step: 1, signed: false, bits: &[8, 9, 10] }, F { kind: b'q', step: 1, signed: false, bits: &[11, 12, 14] }] },
    Op { name: "ee.vmul.s16", mask: 0xcf20ff, matches: 0x8e2084, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'q', step: 1, signed: false, bits: &[8, 9, 10] }, F { kind: b'q', step: 1, signed: false, bits: &[11, 12, 14] }] },
    Op { name: "ee.vld.128.ip", mask: 0x8f000f, matches: 0x830004, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'a', step: 1, signed: false, bits: &[4, 5, 6, 7] }, F { kind: b'i', step: 16, signed: true, bits: &[8, 9, 10, 11, 12, 13, 14, 22] }] },
    Op { name: "ee.vld.h.64.ip", mask: 0x8f000f, matches: 0x880004, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'a', step: 1, signed: false, bits: &[4, 5, 6, 7] }, F { kind: b'i', step: 8, signed: true, bits: &[8, 9, 10, 11, 12, 13, 14, 22] }] },
    Op { name: "ee.vld.l.64.ip", mask: 0x8f000f, matches: 0x890004, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'a', step: 1, signed: false, bits: &[4, 5, 6, 7] }, F { kind: b'i', step: 8, signed: true, bits: &[8, 9, 10, 11, 12, 13, 14, 22] }] },
    Op { name: "ee.vldbc.16.ip", mask: 0xcf000f, matches: 0x850004, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'a', step: 1, signed: false, bits: &[4, 5, 6, 7] }, F { kind: b'i', step: 2, signed: false, bits: &[8, 9, 10, 11, 12, 13, 14] }] },
    Op { name: "ee.vst.128.ip", mask: 0x8f000f, matches: 0x8a0004, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'a', step: 1, signed: false, bits: &[4, 5, 6, 7] }, F { kind: b'i', step: 16, signed: true, bits: &[8, 9, 10, 11, 12, 13, 14, 22] }] },
    Op { name: "ee.vsl.32", mask: 0xcf7f8f, matches: 0xcd3f04, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[4, 5, 6] }, F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }] },
    Op { name: "ee.vsr.32", mask: 0xcf7f8f, matches: 0xcd3f84, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[4, 5, 6] }, F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }] },
    Op { name: "ee.vunzip.32", mask: 0xcf0fff, matches: 0xcc0394, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[12, 13, 14] }, F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }] },
    Op { name: "ee.vunzip.8", mask: 0xcf0fff, matches: 0xcc03a4, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[12, 13, 14] }, F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }] },
    Op { name: "ee.vzip.16", mask: 0xcf0fff, matches: 0xcc03b4, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[12, 13, 14] }, F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }] },
    Op { name: "ee.vzip.8", mask: 0xcf0fff, matches: 0xcc03d4, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[12, 13, 14] }, F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }] },
    Op { name: "ee.zero.q", mask: 0xcf7fff, matches: 0xcd7fa4, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }] },
    Op { name: "mv.qr", mask: 0xcf73df, matches: 0x8f0004, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'q', step: 1, signed: false, bits: &[5, 10, 11] }] },
    Op { name: "ld.qr", mask: 0xcf700f, matches: 0xcd2004, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'a', step: 1, signed: false, bits: &[4, 5, 6, 7] }, F { kind: b'i', step: 16, signed: true, bits: &[8, 9, 10, 11] }] },
    Op { name: "st.qr", mask: 0xcf700f, matches: 0xcd6004, fields: &[F { kind: b'q', step: 1, signed: false, bits: &[15, 20, 21] }, F { kind: b'a', step: 1, signed: false, bits: &[4, 5, 6, 7] }, F { kind: b'i', step: 16, signed: true, bits: &[8, 9, 10, 11] }] },
];

/// Decode a PIE instruction: index into OPS and its operand values.
pub fn decode(insn: u32) -> Option<(usize, [i32; 3])> {
    let mut best: Option<usize> = None;
    for (i, op) in OPS.iter().enumerate() {
        if insn & op.mask == op.matches {
            // prefer the most specific encoding
            if best.map_or(true, |b| op.mask.count_ones() > OPS[b].mask.count_ones()) {
                best = Some(i);
            }
        }
    }
    let i = best?;
    let mut v = [0i32; 3];
    for (k, f) in OPS[i].fields.iter().enumerate() {
        v[k] = f.get(insn);
    }
    Some((i, v))
}

pub fn mnemonic(insn: u32) -> Option<&'static str> {
    decode(insn).map(|(i, _)| OPS[i].name)
}

fn lanes16(q: &[u8; 16]) -> [i16; 8] {
    let mut o = [0i16; 8];
    for i in 0..8 {
        o[i] = i16::from_le_bytes([q[2 * i], q[2 * i + 1]]);
    }
    o
}
fn from16(l: [i16; 8]) -> [u8; 16] {
    let mut o = [0u8; 16];
    for i in 0..8 {
        o[2 * i..2 * i + 2].copy_from_slice(&l[i].to_le_bytes());
    }
    o
}
fn lanes32(q: &[u8; 16]) -> [u32; 4] {
    let mut o = [0u32; 4];
    for i in 0..4 {
        o[i] = u32::from_le_bytes(q[4 * i..4 * i + 4].try_into().unwrap());
    }
    o
}
fn from32(l: [u32; 4]) -> [u8; 16] {
    let mut o = [0u8; 16];
    for i in 0..4 {
        o[4 * i..4 * i + 4].copy_from_slice(&l[i].to_le_bytes());
    }
    o
}

/// Interleave elements of `esz` bytes: a = low halves zipped, b = high halves zipped.
fn zip(a: &[u8; 16], b: &[u8; 16], esz: usize) -> ([u8; 16], [u8; 16]) {
    let mut z = [0u8; 32];
    let n = 16 / esz;
    for i in 0..n {
        let src_a = &a[i * esz..(i + 1) * esz];
        let src_b = &b[i * esz..(i + 1) * esz];
        z[2 * i * esz..(2 * i + 1) * esz].copy_from_slice(src_a);
        z[(2 * i + 1) * esz..(2 * i + 2) * esz].copy_from_slice(src_b);
    }
    (z[..16].try_into().unwrap(), z[16..].try_into().unwrap())
}

/// Inverse of zip: even elements of a||b to a, odd elements to b.
fn unzip(a: &[u8; 16], b: &[u8; 16], esz: usize) -> ([u8; 16], [u8; 16]) {
    let mut z = [0u8; 32];
    z[..16].copy_from_slice(a);
    z[16..].copy_from_slice(b);
    let n = 32 / esz;
    let mut e = [0u8; 16];
    let mut o = [0u8; 16];
    for i in 0..n {
        let src = &z[i * esz..(i + 1) * esz];
        let k = i / 2;
        if i % 2 == 0 {
            e[k * esz..(k + 1) * esz].copy_from_slice(src);
        } else {
            o[k * esz..(k + 1) * esz].copy_from_slice(src);
        }
    }
    (e, o)
}

fn load128(bus: &mut impl Bus, id: usize, addr: u32) -> [u8; 16] {
    let mut q = [0u8; 16];
    for i in 0..4 {
        q[4 * i..4 * i + 4].copy_from_slice(&bus.read32(id, addr + 4 * i as u32).to_le_bytes());
    }
    q
}
fn store128(bus: &mut impl Bus, id: usize, addr: u32, q: &[u8; 16]) {
    for i in 0..4 {
        bus.write32(id, addr + 4 * i as u32, u32::from_le_bytes(q[4 * i..4 * i + 4].try_into().unwrap()));
    }
}

/// Execute a PIE instruction. Returns false if `insn` is not one we know.
pub fn exec(cpu: &mut Cpu, bus: &mut impl Bus, insn: u32) -> bool {
    let Some((i, v)) = decode(insn) else { return false };
    let id = cpu.id;
    let q = |k: usize| v[k] as usize & 7;
    let a = |k: usize| v[k] as u32 & 15;
    let sar = cpu.sr[crate::cpu::SAR] & 31;
    match OPS[i].name {
        "ee.andq" | "ee.orq" | "ee.xorq" => {
            let (x, y) = (cpu.q[q(1)], cpu.q[q(2)]);
            let mut r = [0u8; 16];
            for k in 0..16 {
                r[k] = match OPS[i].name {
                    "ee.andq" => x[k] & y[k],
                    "ee.orq" => x[k] | y[k],
                    _ => x[k] ^ y[k],
                };
            }
            cpu.q[q(0)] = r;
        }
        "ee.zero.q" => cpu.q[q(0)] = [0; 16],
        "mv.qr" => cpu.q[q(0)] = cpu.q[q(1)],
        "ee.movi.32.a" => {
            let l = lanes32(&cpu.q[q(0)]);
            cpu.set_a(a(1), l[v[2] as usize & 3]);
        }
        "ee.movi.32.q" => {
            let mut l = lanes32(&cpu.q[q(0)]);
            l[v[2] as usize & 3] = cpu.a(a(1));
            cpu.q[q(0)] = from32(l);
        }
        "ee.vadds.s16" | "ee.vsubs.s16" | "ee.vmax.s16" | "ee.vmin.s16" | "ee.vcmp.eq.s16" | "ee.vmul.s16" => {
            let x = lanes16(&cpu.q[q(1)]);
            let y = lanes16(&cpu.q[q(2)]);
            let mut r = [0i16; 8];
            for k in 0..8 {
                r[k] = match OPS[i].name {
                    "ee.vadds.s16" => x[k].saturating_add(y[k]),
                    "ee.vsubs.s16" => x[k].saturating_sub(y[k]),
                    "ee.vmax.s16" => x[k].max(y[k]),
                    "ee.vmin.s16" => x[k].min(y[k]),
                    "ee.vcmp.eq.s16" => {
                        if x[k] == y[k] { -1 } else { 0 }
                    }
                    _ => ((x[k] as i32 * y[k] as i32) >> sar) as i16,
                };
            }
            cpu.q[q(0)] = from16(r);
        }
        "ee.vadds.s8" => {
            let (x, y) = (cpu.q[q(1)], cpu.q[q(2)]);
            let mut r = [0u8; 16];
            for k in 0..16 {
                r[k] = (x[k] as i8).saturating_add(y[k] as i8) as u8;
            }
            cpu.q[q(0)] = r;
        }
        "ee.vsl.32" | "ee.vsr.32" => {
            let mut l = lanes32(&cpu.q[q(1)]);
            for x in l.iter_mut() {
                *x = if OPS[i].name == "ee.vsl.32" { *x << sar } else { ((*x as i32) >> sar) as u32 };
            }
            cpu.q[q(0)] = from32(l);
        }
        "ee.vzip.8" | "ee.vzip.16" | "ee.vunzip.8" | "ee.vunzip.32" => {
            let (x, y) = (cpu.q[q(0)], cpu.q[q(1)]);
            let (r0, r1) = match OPS[i].name {
                "ee.vzip.8" => zip(&x, &y, 1),
                "ee.vzip.16" => zip(&x, &y, 2),
                "ee.vunzip.8" => unzip(&x, &y, 1),
                _ => unzip(&x, &y, 4),
            };
            cpu.q[q(0)] = r0;
            cpu.q[q(1)] = r1;
        }
        "ee.vld.128.ip" | "ee.vst.128.ip" | "ee.vld.h.64.ip" | "ee.vld.l.64.ip" | "ee.vldbc.16.ip" => {
            let base = cpu.a(a(1));
            match OPS[i].name {
                "ee.vld.128.ip" => cpu.q[q(0)] = load128(bus, id, base & !15),
                "ee.vst.128.ip" => store128(bus, id, base & !15, &cpu.q[q(0)].clone()),
                "ee.vldbc.16.ip" => {
                    let h = bus.read16(id, base & !1) as u16;
                    cpu.q[q(0)] = from16([h as i16; 8]);
                }
                name => {
                    let ad = base & !7;
                    let lo = bus.read32(id, ad).to_le_bytes();
                    let hi = bus.read32(id, ad + 4).to_le_bytes();
                    let off = if name == "ee.vld.h.64.ip" { 8 } else { 0 };
                    let r = &mut cpu.q[q(0)];
                    r[off..off + 4].copy_from_slice(&lo);
                    r[off + 4..off + 8].copy_from_slice(&hi);
                }
            }
            cpu.set_a(a(1), base.wrapping_add(v[2] as u32));
        }
        "ld.qr" => {
            let ad = cpu.a(a(1)).wrapping_add(v[2] as u32) & !15;
            cpu.q[q(0)] = load128(bus, id, ad);
        }
        "st.qr" => {
            let ad = cpu.a(a(1)).wrapping_add(v[2] as u32) & !15;
            let r = cpu.q[q(0)];
            store128(bus, id, ad, &r);
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decodes_known() {
        assert_eq!(mnemonic(0xcd3424), Some("ee.andq"));
        assert_eq!(mnemonic(0xcd3f84), Some("ee.vsr.32"));
        assert_eq!(mnemonic(0xcd2524), Some("ld.qr"));
        assert_eq!(mnemonic(0xcc83d4), Some("ee.vzip.8"));
        let (i, v) = decode(0x830124).unwrap(); // ee.vld.128.ip q0, a2, 16
        assert_eq!(OPS[i].name, "ee.vld.128.ip");
        assert_eq!(v, [0, 2, 16]);
        let (_, v) = decode(0xcd2524).unwrap(); // ld.qr q0, a2, 80
        assert_eq!(v, [0, 2, 80]);
    }
    #[test]
    fn zip_unzip_inverse() {
        let a: [u8; 16] = core::array::from_fn(|i| i as u8);
        let b: [u8; 16] = core::array::from_fn(|i| 100 + i as u8);
        let (z0, z1) = zip(&a, &b, 1);
        assert_eq!(&z0[..4], &[0, 100, 1, 101]);
        assert_eq!(unzip(&z0, &z1, 1), (a, b));
    }
}
