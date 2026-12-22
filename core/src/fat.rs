//! Sparse SD card image with a minimal FAT32 formatter and file writer, so
//! files dropped into the browser can be put onto the emulated card.
use std::collections::HashMap;

pub const SECTOR: usize = 512;

/// Block device whose untouched sectors read as zero.
pub struct Disk {
    pub sectors: u32,
    map: HashMap<u32, Box<[u8; SECTOR]>>,
}

impl Disk {
    pub fn new(sectors: u32) -> Self {
        Disk { sectors, map: HashMap::new() }
    }

    /// Use a raw image (e.g. a dumped SD card) as the disk.
    pub fn from_image(img: &[u8]) -> Self {
        let n = img.len().div_ceil(SECTOR);
        let mut d = Disk::new(n as u32);
        for (i, ch) in img.chunks(SECTOR).enumerate() {
            if ch.iter().any(|&b| b != 0) {
                let mut s = [0u8; SECTOR];
                s[..ch.len()].copy_from_slice(ch);
                d.map.insert(i as u32, Box::new(s));
            }
        }
        d
    }

    pub fn read(&self, lba: u32, out: &mut [u8]) {
        match self.map.get(&lba) {
            Some(s) => out.copy_from_slice(&s[..]),
            None => out.fill(0),
        }
    }

    pub fn write(&mut self, lba: u32, data: &[u8]) {
        if lba >= self.sectors {
            return;
        }
        if data.iter().all(|&b| b == 0) {
            self.map.remove(&lba);
            return;
        }
        let s = self.map.entry(lba).or_insert_with(|| Box::new([0; SECTOR]));
        s.copy_from_slice(data);
    }

    pub fn used_sectors(&self) -> usize {
        self.map.len()
    }

    /// Dense copy of the whole image up to the last used sector.
    pub fn export(&self) -> Vec<u8> {
        let last = self.map.keys().max().map(|&m| m + 1).unwrap_or(0);
        let mut v = vec![0u8; last as usize * SECTOR];
        for (&lba, s) in &self.map {
            let o = lba as usize * SECTOR;
            v[o..o + SECTOR].copy_from_slice(&s[..]);
        }
        v
    }

    fn rd_u32(&self, lba: u32, off: usize) -> u32 {
        let mut s = [0u8; SECTOR];
        self.read(lba, &mut s);
        u32::from_le_bytes(s[off..off + 4].try_into().unwrap())
    }
}

/// A FAT32 volume inside a disk (first MBR partition, or a superfloppy).
pub struct Fat {
    part: u32,
    spc: u32,
    fat_start: u32,
    fat_sz: u32,
    nfats: u32,
    data_start: u32,
    root: u32,
    nclusters: u32,
    hint: u32,
}

const EOC: u32 = 0x0FFF_FFFF;
const PART_START: u32 = 2048;

pub fn mkfs(disk: &mut Disk, label: &str) {
    let total = disk.sectors - PART_START;
    let spc: u32 = if disk.sectors > 8 << 21 { 64 } else { 32 };
    let reserved: u32 = 32;
    let nclusters_est = total / spc;
    let fat_sz = (nclusters_est + 2) * 4 / SECTOR as u32 + 1;
    // MBR
    let mut mbr = [0u8; SECTOR];
    let p = 446;
    mbr[p + 4] = 0x0C; // FAT32 LBA
    mbr[p + 1] = 0xFE;
    mbr[p + 2] = 0xFF;
    mbr[p + 3] = 0xFF;
    mbr[p + 5] = 0xFE;
    mbr[p + 6] = 0xFF;
    mbr[p + 7] = 0xFF;
    mbr[p + 8..p + 12].copy_from_slice(&PART_START.to_le_bytes());
    mbr[p + 12..p + 16].copy_from_slice(&total.to_le_bytes());
    mbr[510] = 0x55;
    mbr[511] = 0xAA;
    disk.write(0, &mbr);
    // boot sector
    let mut b = [0u8; SECTOR];
    b[0..3].copy_from_slice(&[0xEB, 0x58, 0x90]);
    b[3..11].copy_from_slice(b"MSWIN4.1");
    b[11..13].copy_from_slice(&512u16.to_le_bytes());
    b[13] = spc as u8;
    b[14..16].copy_from_slice(&(reserved as u16).to_le_bytes());
    b[16] = 2;
    b[21] = 0xF8;
    b[24..26].copy_from_slice(&63u16.to_le_bytes());
    b[26..28].copy_from_slice(&255u16.to_le_bytes());
    b[28..32].copy_from_slice(&PART_START.to_le_bytes());
    b[32..36].copy_from_slice(&total.to_le_bytes());
    b[36..40].copy_from_slice(&fat_sz.to_le_bytes());
    b[44..48].copy_from_slice(&2u32.to_le_bytes());
    b[48..50].copy_from_slice(&1u16.to_le_bytes());
    b[50..52].copy_from_slice(&6u16.to_le_bytes());
    b[64] = 0x80;
    b[66] = 0x29;
    b[67..71].copy_from_slice(&0x5845_4D55u32.to_le_bytes());
    let mut lab = [b' '; 11];
    for (i, c) in label.bytes().take(11).enumerate() {
        lab[i] = c.to_ascii_uppercase();
    }
    b[71..82].copy_from_slice(&lab);
    b[82..90].copy_from_slice(b"FAT32   ");
    b[510] = 0x55;
    b[511] = 0xAA;
    disk.write(PART_START, &b);
    disk.write(PART_START + 6, &b);
    // FSInfo
    let mut fi = [0u8; SECTOR];
    fi[0..4].copy_from_slice(&0x4161_5252u32.to_le_bytes());
    fi[484..488].copy_from_slice(&0x6141_7272u32.to_le_bytes());
    fi[488..492].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    fi[492..496].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    fi[508..512].copy_from_slice(&0xAA55_0000u32.to_le_bytes());
    disk.write(PART_START + 1, &fi);
    disk.write(PART_START + 7, &fi);
    // FATs: media, reserved, root dir EOC
    let mut f = [0u8; SECTOR];
    f[0..4].copy_from_slice(&0x0FFF_FFF8u32.to_le_bytes());
    f[4..8].copy_from_slice(&EOC.to_le_bytes());
    f[8..12].copy_from_slice(&EOC.to_le_bytes());
    disk.write(PART_START + reserved, &f);
    disk.write(PART_START + reserved + fat_sz, &f);
    // volume label entry in the root directory
    let data_start = PART_START + reserved + 2 * fat_sz;
    let mut d = [0u8; SECTOR];
    d[0..11].copy_from_slice(&lab);
    d[11] = 0x08;
    disk.write(data_start, &d);
}

impl Fat {
    pub fn open(disk: &Disk) -> Option<Fat> {
        let mut s = [0u8; SECTOR];
        disk.read(0, &mut s);
        let mut part = 0;
        if s[510] == 0x55 && s[511] == 0xAA && &s[82..87] != b"FAT32" && s[0] != 0xEB {
            part = u32::from_le_bytes(s[454..458].try_into().unwrap());
            disk.read(part, &mut s);
        }
        if &s[82..87] != b"FAT32" {
            return None;
        }
        let spc = s[13] as u32;
        let reserved = u16::from_le_bytes([s[14], s[15]]) as u32;
        let nfats = s[16] as u32;
        let total = u32::from_le_bytes(s[32..36].try_into().unwrap());
        let fat_sz = u32::from_le_bytes(s[36..40].try_into().unwrap());
        let root = u32::from_le_bytes(s[44..48].try_into().unwrap());
        let fat_start = part + reserved;
        let data_start = fat_start + nfats * fat_sz;
        let nclusters = (total - reserved - nfats * fat_sz) / spc;
        Some(Fat { part, spc, fat_start, fat_sz, nfats, data_start, root, nclusters, hint: 3 })
    }

    fn csize(&self) -> usize {
        self.spc as usize * SECTOR
    }

    fn lba(&self, c: u32) -> u32 {
        self.data_start + (c - 2) * self.spc
    }

    fn get(&self, disk: &Disk, c: u32) -> u32 {
        let off = c * 4;
        disk.rd_u32(self.fat_start + off / SECTOR as u32, (off % SECTOR as u32) as usize) & 0x0FFF_FFFF
    }

    fn set(&self, disk: &mut Disk, c: u32, v: u32) {
        let off = c * 4;
        for i in 0..self.nfats {
            let lba = self.fat_start + i * self.fat_sz + off / SECTOR as u32;
            let mut s = [0u8; SECTOR];
            disk.read(lba, &mut s);
            let o = (off % SECTOR as u32) as usize;
            s[o..o + 4].copy_from_slice(&v.to_le_bytes());
            disk.write(lba, &s);
        }
    }

    fn alloc(&mut self, disk: &mut Disk) -> Option<u32> {
        let n = self.nclusters + 2;
        for k in 0..n {
            let c = 2 + (self.hint - 2 + k) % (n - 2);
            if self.get(disk, c) == 0 {
                self.set(disk, c, EOC);
                self.hint = c + 1;
                return Some(c);
            }
        }
        None
    }

    fn zero_cluster(&self, disk: &mut Disk, c: u32) {
        let z = [0u8; SECTOR];
        for i in 0..self.spc {
            disk.write(self.lba(c) + i, &z);
        }
    }

    fn chain(&self, disk: &Disk, mut c: u32) -> Vec<u32> {
        let mut v = vec![];
        while (2..0x0FFF_FFF8).contains(&c) && v.len() < 1 << 22 {
            v.push(c);
            c = self.get(disk, c);
        }
        v
    }

    fn read_chain(&self, disk: &Disk, c: u32, size: Option<usize>) -> Vec<u8> {
        let mut out = vec![];
        let mut s = [0u8; SECTOR];
        'outer: for cl in self.chain(disk, c) {
            for i in 0..self.spc {
                if let Some(n) = size {
                    if out.len() >= n {
                        break 'outer;
                    }
                }
                disk.read(self.lba(cl) + i, &mut s);
                out.extend_from_slice(&s);
            }
        }
        if let Some(n) = size {
            out.truncate(n);
        }
        out
    }

    /// Entries of a directory: (name, attr, first cluster, size, index of the short entry).
    fn entries(&self, disk: &Disk, dir: u32) -> Vec<(String, u8, u32, u32, usize)> {
        let raw = self.read_chain(disk, dir, None);
        let mut v = vec![];
        let mut lfn: Vec<(u8, [u16; 13])> = vec![];
        for (i, e) in raw.chunks(32).enumerate() {
            if e[0] == 0 {
                break;
            }
            if e[0] == 0xE5 {
                lfn.clear();
                continue;
            }
            let attr = e[11];
            if attr == 0x0F {
                let mut u = [0u16; 13];
                let pos = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];
                for (k, &p) in pos.iter().enumerate() {
                    u[k] = u16::from_le_bytes([e[p], e[p + 1]]);
                }
                lfn.push((e[0] & 0x1F, u));
                continue;
            }
            if attr & 0x08 != 0 {
                lfn.clear();
                continue;
            }
            let name = if !lfn.is_empty() {
                lfn.sort_by_key(|x| x.0);
                let units: Vec<u16> =
                    lfn.iter().flat_map(|x| x.1).take_while(|&c| c != 0 && c != 0xFFFF).collect();
                String::from_utf16_lossy(&units)
            } else {
                let base = String::from_utf8_lossy(&e[0..8]).trim_end().to_string();
                let ext = String::from_utf8_lossy(&e[8..11]).trim_end().to_string();
                if ext.is_empty() { base } else { format!("{}.{}", base, ext) }
            };
            lfn.clear();
            let cl = (u16::from_le_bytes([e[20], e[21]]) as u32) << 16 | u16::from_le_bytes([e[26], e[27]]) as u32;
            let size = u32::from_le_bytes(e[28..32].try_into().unwrap());
            v.push((name, attr, cl, size, i));
        }
        v
    }

    fn find(&self, disk: &Disk, dir: u32, name: &str) -> Option<(u8, u32, u32)> {
        self.entries(disk, dir)
            .into_iter()
            .find(|e| e.0.eq_ignore_ascii_case(name))
            .map(|e| (e.1, e.2, e.3))
    }

    /// Write `n` consecutive 32-byte entries into a directory, extending it if needed.
    fn put_entries(&mut self, disk: &mut Disk, dir: u32, ents: &[[u8; 32]]) -> Option<()> {
        let mut chain = self.chain(disk, dir);
        let per = self.csize() / 32;
        let raw = self.read_chain(disk, dir, None);
        let total = raw.len() / 32;
        // find a run of free slots (0x00 or 0xE5)
        let mut start = None;
        let mut run = 0;
        for i in 0..total {
            let b = raw[i * 32];
            if b == 0 || b == 0xE5 {
                if run == 0 {
                    start = Some(i);
                }
                run += 1;
                if run == ents.len() {
                    break;
                }
            } else {
                run = 0;
                start = None;
            }
        }
        let mut idx = if run == ents.len() { start.unwrap() } else { start.unwrap_or(total) };
        let need = idx + ents.len();
        while chain.len() * per < need {
            let c = self.alloc(disk)?;
            self.zero_cluster(disk, c);
            let last = *chain.last().unwrap();
            self.set(disk, last, c);
            chain.push(c);
        }
        for e in ents {
            let cl = chain[idx / per];
            let within = idx % per;
            let lba = self.lba(cl) + (within * 32 / SECTOR) as u32;
            let o = within * 32 % SECTOR;
            let mut s = [0u8; SECTOR];
            disk.read(lba, &mut s);
            s[o..o + 32].copy_from_slice(e);
            disk.write(lba, &s);
            idx += 1;
        }
        Some(())
    }

    fn make_entries(&self, disk: &Disk, dir: u32, name: &str, attr: u8, cl: u32, size: u32) -> Vec<[u8; 32]> {
        let short = short_name(name);
        let mut ents = vec![];
        let sn: [u8; 11] = if let Some(s) = short {
            s
        } else {
            // generate a unique NAME~N.EXT alias
            let (base, ext) = split_ext(name);
            let clean = |s: &str, n: usize| -> Vec<u8> {
                s.bytes()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .map(|c| c.to_ascii_uppercase())
                    .take(n)
                    .collect()
            };
            let b = clean(base, 6);
            let e = clean(ext, 3);
            let existing: Vec<String> =
                self.entries(disk, dir).into_iter().map(|e| e.0.to_ascii_uppercase()).collect();
            let mut out = [b' '; 11];
            for n in 1..1_000_000u32 {
                let tail = format!("~{}", n);
                let keep = 8usize.saturating_sub(tail.len()).min(b.len());
                let mut s = [b' '; 11];
                s[..keep].copy_from_slice(&b[..keep]);
                s[keep..keep + tail.len()].copy_from_slice(tail.as_bytes());
                s[8..8 + e.len()].copy_from_slice(&e);
                let disp = {
                    let bs = String::from_utf8_lossy(&s[0..8]).trim_end().to_string();
                    let es = String::from_utf8_lossy(&s[8..11]).trim_end().to_string();
                    if es.is_empty() { bs } else { format!("{}.{}", bs, es) }
                };
                if !existing.contains(&disp) {
                    out = s;
                    break;
                }
            }
            let sum = sn_checksum(&out);
            let units: Vec<u16> = name.encode_utf16().collect();
            let nent = units.len().div_ceil(13);
            for k in (0..nent).rev() {
                let mut e = [0u8; 32];
                e[0] = (k as u8 + 1) | if k == nent - 1 { 0x40 } else { 0 };
                e[11] = 0x0F;
                e[13] = sum;
                let pos = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];
                for (j, &p) in pos.iter().enumerate() {
                    let i = k * 13 + j;
                    let u = if i < units.len() {
                        units[i]
                    } else if i == units.len() {
                        0
                    } else {
                        0xFFFF
                    };
                    e[p..p + 2].copy_from_slice(&u.to_le_bytes());
                }
                ents.push(e);
            }
            out
        };
        let mut e = [0u8; 32];
        e[0..11].copy_from_slice(&sn);
        e[11] = attr;
        // 2026-01-01 00:00
        let date: u16 = ((2026 - 1980) << 9) | (1 << 5) | 1;
        e[16..18].copy_from_slice(&date.to_le_bytes());
        e[18..20].copy_from_slice(&date.to_le_bytes());
        e[24..26].copy_from_slice(&date.to_le_bytes());
        e[20..22].copy_from_slice(&((cl >> 16) as u16).to_le_bytes());
        e[26..28].copy_from_slice(&(cl as u16).to_le_bytes());
        e[28..32].copy_from_slice(&size.to_le_bytes());
        ents.push(e);
        ents
    }

    fn mkdir_in(&mut self, disk: &mut Disk, parent: u32, name: &str) -> Option<u32> {
        if let Some((attr, cl, _)) = self.find(disk, parent, name) {
            return if attr & 0x10 != 0 { Some(cl) } else { None };
        }
        let c = self.alloc(disk)?;
        self.zero_cluster(disk, c);
        let mut s = [0u8; SECTOR];
        let mut dot = [b' '; 11];
        dot[0] = b'.';
        s[0..11].copy_from_slice(&dot);
        s[11] = 0x10;
        s[20..22].copy_from_slice(&((c >> 16) as u16).to_le_bytes());
        s[26..28].copy_from_slice(&(c as u16).to_le_bytes());
        dot[1] = b'.';
        s[32..43].copy_from_slice(&dot);
        s[43] = 0x10;
        let pc = if parent == self.root { 0 } else { parent };
        s[52..54].copy_from_slice(&((pc >> 16) as u16).to_le_bytes());
        s[58..60].copy_from_slice(&(pc as u16).to_le_bytes());
        disk.write(self.lba(c), &s);
        let ents = self.make_entries(disk, parent, name, 0x10, c, 0);
        self.put_entries(disk, parent, &ents)?;
        Some(c)
    }

    /// Create (or replace) a file; intermediate directories are created.
    pub fn write_file(&mut self, disk: &mut Disk, path: &str, data: &[u8]) -> Result<(), String> {
        let parts: Vec<&str> = path.split(['/', '\\']).filter(|s| !s.is_empty()).collect();
        let (name, dirs) = parts.split_last().ok_or("empty path")?;
        let mut dir = self.root;
        for d in dirs {
            dir = self.mkdir_in(disk, dir, d).ok_or_else(|| format!("cannot create directory {}", d))?;
        }
        if self.find(disk, dir, name).is_some() {
            self.delete_in(disk, dir, name);
        }
        let mut first = 0;
        let mut prev = 0;
        let cs = self.csize();
        for chunk in data.chunks(cs) {
            let c = self.alloc(disk).ok_or("card full")?;
            if prev == 0 {
                first = c;
            } else {
                self.set(disk, prev, c);
            }
            prev = c;
            for (i, sec) in chunk.chunks(SECTOR).enumerate() {
                let mut s = [0u8; SECTOR];
                s[..sec.len()].copy_from_slice(sec);
                disk.write(self.lba(c) + i as u32, &s);
            }
        }
        let ents = self.make_entries(disk, dir, name, 0x20, first, data.len() as u32);
        self.put_entries(disk, dir, &ents).ok_or("directory full")?;
        Ok(())
    }

    fn delete_in(&mut self, disk: &mut Disk, dir: u32, name: &str) {
        let ents = self.entries(disk, dir);
        let Some(e) = ents.iter().find(|e| e.0.eq_ignore_ascii_case(name)) else { return };
        for c in self.chain(disk, e.2) {
            self.set(disk, c, 0);
        }
        // mark the short entry and preceding LFN entries deleted
        let chain = self.chain(disk, dir);
        let per = self.csize() / 32;
        let mut i = e.4 as isize;
        loop {
            let cl = chain[i as usize / per];
            let within = i as usize % per;
            let lba = self.lba(cl) + (within * 32 / SECTOR) as u32;
            let o = within * 32 % SECTOR;
            let mut s = [0u8; SECTOR];
            disk.read(lba, &mut s);
            let is_lfn = s[o + 11] == 0x0F;
            if i as usize != e.4 && !is_lfn {
                break;
            }
            s[o] = 0xE5;
            disk.write(lba, &s);
            i -= 1;
            if i < 0 {
                break;
            }
        }
    }

    /// The first cluster of a directory; None when there is no such directory.
    fn dir_cluster(&self, disk: &Disk, path: &str) -> Option<u32> {
        let mut dir = self.root;
        for d in path.split('/').filter(|s| !s.is_empty()) {
            match self.find(disk, dir, d) {
                Some((attr, cl, _)) if attr & 0x10 != 0 => dir = cl,
                _ => return None,
            }
        }
        Some(dir)
    }

    /// Entries of one directory: (name, size, is a directory).
    pub fn list_dir(&self, disk: &Disk, path: &str) -> Option<Vec<(String, u32, bool)>> {
        let dir = self.dir_cluster(disk, path)?;
        let ents = self.entries(disk, dir).into_iter().filter(|e| e.0 != "." && e.0 != "..");
        Some(ents.map(|(name, attr, _, size, _)| (name, size, attr & 0x10 != 0)).collect())
    }

    /// Create a directory and its missing parents; true when it exists afterwards.
    pub fn mkdir(&mut self, disk: &mut Disk, path: &str) -> bool {
        let mut dir = self.root;
        for d in path.split('/').filter(|s| !s.is_empty()) {
            match self.mkdir_in(disk, dir, d) {
                Some(c) => dir = c,
                None => return false,
            }
        }
        true
    }

    /// Delete a file, or a directory with everything in it. False when there is no such path.
    pub fn remove(&mut self, disk: &mut Disk, path: &str) -> bool {
        let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let Some((name, dirs)) = parts.split_last() else { return false };
        let Some(dir) = self.dir_cluster(disk, &dirs.join("/")) else { return false };
        let Some((attr, cl, _)) = self.find(disk, dir, name) else { return false };
        if attr & 0x10 != 0 {
            self.empty_dir(disk, cl, 0);
        }
        self.delete_in(disk, dir, name);
        true
    }

    fn empty_dir(&mut self, disk: &mut Disk, dir: u32, depth: u32) {
        for (name, attr, cl, _, _) in self.entries(disk, dir) {
            if name == "." || name == ".." {
                continue;
            }
            if attr & 0x10 != 0 && depth < 16 {
                self.empty_dir(disk, cl, depth + 1);
            }
            self.delete_in(disk, dir, &name);
        }
    }

    /// All files: (path, size).
    pub fn list(&self, disk: &Disk) -> Vec<(String, u32)> {
        let mut out = vec![];
        self.walk(disk, self.root, "", &mut out, 0);
        out
    }

    fn walk(&self, disk: &Disk, dir: u32, prefix: &str, out: &mut Vec<(String, u32)>, depth: u32) {
        if depth > 16 {
            return;
        }
        for (name, attr, cl, size, _) in self.entries(disk, dir) {
            if name == "." || name == ".." {
                continue;
            }
            let p = format!("{}/{}", prefix, name);
            if attr & 0x10 != 0 {
                self.walk(disk, cl, &p, out, depth + 1);
            } else {
                out.push((p, size));
            }
        }
    }

    pub fn read_file(&self, disk: &Disk, path: &str) -> Option<Vec<u8>> {
        let mut dir = self.root;
        let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let (name, dirs) = parts.split_last()?;
        for d in dirs {
            let (attr, cl, _) = self.find(disk, dir, d)?;
            if attr & 0x10 == 0 {
                return None;
            }
            dir = cl;
        }
        let (_, cl, size) = self.find(disk, dir, name)?;
        Some(self.read_chain(disk, cl, Some(size as usize)))
    }

    pub fn partition_start(&self) -> u32 {
        self.part
    }
}

fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i + 1..]),
        _ => (name, ""),
    }
}

/// The 8.3 name if `name` is already a valid upper-case short name.
fn short_name(name: &str) -> Option<[u8; 11]> {
    let (b, e) = split_ext(name);
    let ok = |s: &str, n: usize| s.len() <= n
        && s.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || b"_-$~!#%&()@^{}".contains(&c));
    if !ok(b, 8) || !ok(e, 3) || b.is_empty() || name.matches('.').count() > 1 {
        return None;
    }
    let mut s = [b' '; 11];
    s[..b.len()].copy_from_slice(b.as_bytes());
    s[8..8 + e.len()].copy_from_slice(e.as_bytes());
    Some(s)
}

fn sn_checksum(s: &[u8; 11]) -> u8 {
    let mut sum: u8 = 0;
    for &c in s {
        sum = (sum >> 1 | sum << 7).wrapping_add(c);
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let mut d = Disk::new(1 << 22);
        mkfs(&mut d, "CROSSPOINT");
        let mut f = Fat::open(&d).unwrap();
        let data: Vec<u8> = (0..100_000u32).map(|i| i as u8).collect();
        f.write_file(&mut d, "/books/A long book name.epub", &data).unwrap();
        f.write_file(&mut d, "README.TXT", b"hi").unwrap();
        let l = f.list(&d);
        assert!(l.contains(&("/books/A long book name.epub".to_string(), 100_000)));
        assert_eq!(f.read_file(&d, "/books/A long book name.epub").unwrap(), data);
        assert_eq!(f.read_file(&d, "/README.TXT").unwrap(), b"hi");
    }

    #[test]
    fn directories() {
        let mut d = Disk::new(1 << 22);
        mkfs(&mut d, "CROSSPOINT");
        let mut f = Fat::open(&d).unwrap();
        assert!(f.mkdir(&mut d, "/a/New folder"));
        assert!(f.mkdir(&mut d, "/a/New folder"));
        f.write_file(&mut d, "/a/file.txt", b"hi").unwrap();
        assert!(!f.mkdir(&mut d, "/a/file.txt/x"));
        let want = vec![("New folder".to_string(), 0, true), ("file.txt".to_string(), 2, false)];
        assert_eq!(f.list_dir(&d, "/a").unwrap(), want);
        assert_eq!(f.list_dir(&d, "/a/New folder").unwrap(), vec![]);
        assert_eq!(f.list_dir(&d, "/").unwrap().len(), 1);
        assert!(f.list_dir(&d, "/a/file.txt").is_none());
    }

    #[test]
    fn remove_tree() {
        let mut d = Disk::new(1 << 22);
        mkfs(&mut d, "CROSSPOINT");
        let mut f = Fat::open(&d).unwrap();
        let used = |f: &Fat, d: &Disk| (2..200).filter(|&c| f.get(d, c) != 0).count();
        f.write_file(&mut d, "/plugins/keep/manifest.json", b"{}").unwrap();
        let before = used(&f, &d);
        f.write_file(&mut d, "/plugins/gone/manifest.json", b"{}").unwrap();
        f.write_file(&mut d, "/plugins/gone/icons/a long icon name.pbm", &[1; 9000]).unwrap();
        assert!(f.remove(&mut d, "/plugins/gone"));
        assert_eq!(f.list(&d), vec![("/plugins/keep/manifest.json".to_string(), 2)]);
        assert_eq!(used(&f, &d), before, "clusters are freed");
        assert!(!f.remove(&mut d, "/plugins/gone"));
        assert!(!f.remove(&mut d, "/"));
        // the name can be used again
        f.write_file(&mut d, "/plugins/gone/manifest.json", b"new").unwrap();
        assert_eq!(f.read_file(&d, "/plugins/gone/manifest.json").unwrap(), b"new");
    }
}
