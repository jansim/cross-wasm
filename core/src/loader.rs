//! Image loading: ROM blob, flash image assembly and an emulated 2nd-stage bootloader.

use crate::bus::Sys;

pub const FLASH_SIZE: usize = 16 << 20;

/// Load the packed ROM blob produced by tools/mkrom.py.
pub fn load_rom(sys: &mut Sys, blob: &[u8]) -> Result<(), String> {
    if blob.len() < 4 + 0x60000 + 4 || &blob[0..4] != b"XROM" {
        return Err("bad ROM blob".into());
    }
    sys.rom.copy_from_slice(&blob[4..4 + 0x60000]);
    let mut o = 4 + 0x60000;
    let n = u32::from_le_bytes(blob[o..o + 4].try_into().unwrap());
    o += 4;
    for _ in 0..n {
        let a = u32::from_le_bytes(blob[o..o + 4].try_into().unwrap());
        let l = u32::from_le_bytes(blob[o + 4..o + 8].try_into().unwrap()) as usize;
        o += 8;
        let off = (a - 0x3FC8_0000) as usize;
        sys.sram[off..off + l].copy_from_slice(&blob[o..o + l]);
        o += l;
    }
    Ok(())
}

pub struct Part {
    pub ty: u8,
    pub sub: u8,
    pub off: u32,
    pub size: u32,
    pub name: &'static str,
}

/// CrossPoint's partitions.csv (16 MB dual-OTA).
pub const PARTS: &[Part] = &[
    Part { ty: 1, sub: 0x02, off: 0x9000, size: 0x5000, name: "nvs" },
    Part { ty: 1, sub: 0x00, off: 0xe000, size: 0x2000, name: "otadata" },
    Part { ty: 0, sub: 0x10, off: 0x10000, size: 0x640000, name: "app0" },
    Part { ty: 0, sub: 0x11, off: 0x650000, size: 0x640000, name: "app1" },
    Part { ty: 1, sub: 0x82, off: 0xc90000, size: 0x360000, name: "spiffs" },
    Part { ty: 1, sub: 0x03, off: 0xFF0000, size: 0x10000, name: "coredump" },
];

pub fn partition_table() -> Vec<u8> {
    let mut t = Vec::new();
    for p in PARTS {
        t.extend_from_slice(&[0xAA, 0x50]);
        t.push(p.ty);
        t.push(p.sub);
        t.extend_from_slice(&p.off.to_le_bytes());
        t.extend_from_slice(&p.size.to_le_bytes());
        let mut label = [0u8; 16];
        label[..p.name.len()].copy_from_slice(p.name.as_bytes());
        t.extend_from_slice(&label);
        t.extend_from_slice(&0u32.to_le_bytes());
    }
    let digest = crate::loader::md5(&t);
    t.extend_from_slice(&[0xEB, 0xEB]);
    t.extend_from_slice(&[0xff; 14]);
    t.extend_from_slice(&digest);
    t.resize(0xC00, 0xff);
    t
}

pub enum ImageKind {
    App,
    Merged,
}

pub fn detect(file: &[u8]) -> Result<ImageKind, String> {
    if file.len() > 0x8002 && file[0] == 0xE9 && file[0x8000] == 0xAA && file[0x8001] == 0x50 {
        return Ok(ImageKind::Merged);
    }
    if file.len() > 0x30 && file[0] == 0xE9 {
        // app description magic at 0x20
        let m = u32::from_le_bytes(file[0x20..0x24].try_into().unwrap());
        if m == 0xABCD5432 {
            return Ok(ImageKind::App);
        }
        // also accept any esp image
        return Ok(ImageKind::App);
    }
    Err("not an ESP32 firmware image (missing 0xE9 magic)".into())
}

/// Install a user-supplied image into flash. Keeps the rest of flash (NVS etc.) when
/// `keep` is true.
pub fn install(sys: &mut Sys, file: &[u8]) -> Result<(), String> {
    let kind = detect(file)?;
    let app_hdr = match kind { ImageKind::Merged => boot_hdr_offset(file), ImageKind::App => Some(0) };
    if let Some(h) = app_hdr {
        let chip = file[h + 12];
        if chip != 9 {
            let hint = if chip == 5 { " (an ESP32-C3 image, e.g. for the Xteink X4 or X3)" } else { "" };
            return Err(format!("image is for chip id {}{} — this emulator runs ESP32-S3 (Xteink X4 Classic) firmware", chip, hint));
        }
    }
    match kind {
        ImageKind::Merged => {
            let n = file.len().min(sys.flash.len());
            sys.flash[..n].copy_from_slice(&file[..n]);
        }
        ImageKind::App => {
            if file.len() > 0x640000 {
                return Err("app image larger than the app partition".into());
            }
            let pt = partition_table();
            sys.flash[0x8000..0x8000 + pt.len()].copy_from_slice(&pt);
            sys.flash[0x10000..0x10000 + file.len()].copy_from_slice(file);
            // erase otadata so app0 boots
            for b in &mut sys.flash[0xe000..0x10000] {
                *b = 0xff;
            }
        }
    }
    Ok(())
}

fn boot_hdr_offset(file: &[u8]) -> Option<usize> {
    if file.len() > 0x10010 && file[0x10000] == 0xE9 { Some(0x10000) } else { None }
}

/// Find the app partition to boot (reads otadata like the bootloader).
pub fn boot_partition(sys: &Sys) -> u32 {
    let f = &sys.flash;
    // parse partition table
    let mut apps = Vec::new();
    let mut otadata = None;
    for i in 0..95 {
        let o = 0x8000 + i * 32;
        if f[o] != 0xAA || f[o + 1] != 0x50 {
            break;
        }
        let ty = f[o + 2];
        let sub = f[o + 3];
        let off = u32::from_le_bytes(f[o + 4..o + 8].try_into().unwrap());
        if ty == 0 {
            apps.push((sub, off));
        } else if ty == 1 && sub == 0 {
            otadata = Some(off);
        }
    }
    if apps.is_empty() {
        return 0x10000;
    }
    if let Some(od) = otadata {
        let mut best: Option<(u32, u32)> = None;
        for k in 0..2 {
            let o = od as usize + k * 0x1000;
            let seq = u32::from_le_bytes(f[o..o + 4].try_into().unwrap());
            if seq != 0xffff_ffff && seq != 0 {
                if best.map(|b| seq > b.0).unwrap_or(true) {
                    best = Some((seq, seq));
                }
            }
        }
        if let Some((seq, _)) = best {
            let otas: Vec<u32> = apps.iter().filter(|a| (0x10..0x20).contains(&a.0)).map(|a| a.1).collect();
            if !otas.is_empty() {
                return otas[((seq - 1) as usize) % otas.len()];
            }
        }
    }
    apps.iter().find(|a| a.0 == 0x10 || a.0 == 0x00).map(|a| a.1).unwrap_or(apps[0].1)
}

pub struct BootInfo {
    pub entry: u32,
}

/// Emulate the 2nd stage bootloader: map flash segments, load RAM segments.
pub fn boot(sys: &mut Sys, part_off: u32) -> Result<BootInfo, String> {
    let f = sys.flash.clone();
    let base = part_off as usize;
    if f[base] != 0xE9 {
        return Err(format!("no app image at {:#x}", part_off));
    }
    let nseg = f[base + 1] as usize;
    let entry = u32::from_le_bytes(f[base + 4..base + 8].try_into().unwrap());
    let mut o = base + 24;
    for _ in 0..nseg {
        let addr = u32::from_le_bytes(f[o..o + 4].try_into().unwrap());
        let len = u32::from_le_bytes(f[o + 4..o + 8].try_into().unwrap()) as usize;
        let data_off = o + 8;
        let is_ext = (0x3C00_0000..0x3E00_0000).contains(&addr) || (0x4200_0000..0x4400_0000).contains(&addr);
        if is_ext {
            let vstart = addr & !0xffff;
            let pstart = (data_off as u32) & !0xffff;
            let end = addr + len as u32;
            let pages = ((end - vstart) + 0xffff) >> 16;
            for i in 0..pages {
                let idx = (((vstart & 0x1ff_ffff) >> 16) + i) as usize;
                if idx < 512 {
                    sys.mmu[idx] = (pstart >> 16) + i;
                }
            }
        } else if len > 0 {
            let d = f[data_off..data_off + len].to_vec();
            sys.write_mem(addr, &d);
        }
        o = data_off + len;
    }
    Ok(BootInfo { entry })
}

// --- tiny MD5 (for the partition table checksum) ---
pub fn md5(data: &[u8]) -> [u8; 16] {
    let s: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14,
        20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6,
        10, 15, 21,
    ];
    let k: Vec<u32> = (0..64).map(|i| ((i as f64 + 1.0).sin().abs() * 4294967296.0) as u32).collect();
    let (mut a0, mut b0, mut c0, mut d0) = (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    let mut msg = data.to_vec();
    let bitlen = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bitlen.to_le_bytes());
    for chunk in msg.chunks(64) {
        let m: Vec<u32> = (0..16).map(|i| u32::from_le_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap())).collect();
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f2 = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f2.rotate_left(s[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}
