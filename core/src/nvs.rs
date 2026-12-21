//! Just enough of ESP-IDF's NVS (non-volatile storage) format to read and set
//! small integer entries in the flash image, for example to mark a firmware's
//! first-run setup as done.

const PAGE: usize = 4096;
const ENTRIES: usize = 126;
const ACTIVE: u32 = 0xffff_fffe;
const FULL: u32 = 0xffff_fffc;
const EMPTY: u32 = 0xffff_ffff;
const U8: u8 = 0x01;

fn crc32(data: &[u8]) -> u32 {
    // esp_rom_crc32_le(0xffffffff, ...), as NVS computes it
    let mut c = 0u32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xedb8_8320 } else { c >> 1 };
        }
    }
    !c
}

fn rd32(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}

/// The offset and size of the `nvs` data partition named in the partition
/// table at 0x8000.
pub fn find_partition(flash: &[u8]) -> Option<(usize, usize)> {
    for e in flash.get(0x8000..0x8c00)?.chunks(32) {
        if e[0] != 0xaa || e[1] != 0x50 {
            break;
        }
        if e[2] == 1 && e[3] == 2 {
            let (off, size) = (rd32(e, 4) as usize, rd32(e, 8) as usize);
            if off + size <= flash.len() && size >= 2 * PAGE {
                return Some((off, size));
            }
        }
    }
    None
}

struct Nvs<'a> {
    d: &'a mut [u8],
}

impl Nvs<'_> {
    fn pages(&self) -> usize {
        self.d.len() / PAGE
    }
    fn state(&self, p: usize) -> u32 {
        rd32(self.d, p * PAGE)
    }
    fn slot(&self, p: usize, i: usize) -> u8 {
        (self.d[p * PAGE + 32 + i / 4] >> ((i % 4) * 2)) & 3
    }
    fn set_slot(&mut self, p: usize, i: usize, v: u8) {
        let b = &mut self.d[p * PAGE + 32 + i / 4];
        *b = (*b & !(3 << ((i % 4) * 2))) | (v << ((i % 4) * 2));
    }
    fn entry(&self, p: usize, i: usize) -> &[u8] {
        let o = p * PAGE + 64 + i * 32;
        &self.d[o..o + 32]
    }
    /// Written entries of the in-use pages: (page, index, entry).
    fn items(&self) -> Vec<(usize, usize, [u8; 32])> {
        let mut v = vec![];
        for p in 0..self.pages() {
            let s = self.state(p);
            if s != ACTIVE && s != FULL {
                continue;
            }
            let mut i = 0;
            while i < ENTRIES {
                if self.slot(p, i) != 2 {
                    i += 1;
                    continue;
                }
                let e: [u8; 32] = self.entry(p, i).try_into().unwrap();
                v.push((p, i, e));
                i += (e[2] as usize).max(1);
            }
        }
        v
    }
    fn key(e: &[u8]) -> &[u8] {
        let k = &e[8..24];
        &k[..k.iter().position(|&b| b == 0).unwrap_or(16)]
    }
    fn namespace(&self, name: &str) -> Option<u8> {
        self.items().into_iter().find(|(_, _, e)| e[0] == 0 && Self::key(e) == name.as_bytes()).map(|(_, _, e)| e[24])
    }
    fn find(&self, ns: u8, key: &str) -> Option<(usize, usize, [u8; 32])> {
        self.items().into_iter().find(|(_, _, e)| e[0] == ns && e[3] == 0xff && Self::key(e) == key.as_bytes())
    }
    /// A free slot on the active page, starting a fresh page when there is
    /// none.
    fn free_slot(&mut self) -> Option<(usize, usize)> {
        let active = (0..self.pages()).find(|&p| self.state(p) == ACTIVE);
        if let Some(p) = active {
            // entries are appended: the slot after the last used one
            let next = (0..ENTRIES).rev().find(|&i| self.slot(p, i) != 3).map_or(0, |i| i + 1);
            if next < ENTRIES {
                return Some((p, next));
            }
        }
        let seq = (0..self.pages())
            .filter(|&p| matches!(self.state(p), ACTIVE | FULL))
            .map(|p| rd32(self.d, p * PAGE + 4))
            .max();
        // NVS keeps one empty page spare for garbage collection
        let empties: Vec<usize> = (0..self.pages()).filter(|&p| self.state(p) == EMPTY).collect();
        if empties.len() < 2 {
            return None;
        }
        let p = empties[0];
        if let Some(a) = active {
            self.d[a * PAGE..a * PAGE + 4].copy_from_slice(&FULL.to_le_bytes());
        }
        let h = &mut self.d[p * PAGE..p * PAGE + 32];
        h.fill(0xff);
        h[0..4].copy_from_slice(&ACTIVE.to_le_bytes());
        h[4..8].copy_from_slice(&seq.map_or(0, |s| s + 1).to_le_bytes());
        h[8] = 0xfe; // format version 2
        let c = crc32(&h[4..28]);
        h[28..32].copy_from_slice(&c.to_le_bytes());
        Some((p, 0))
    }
    fn write(&mut self, ns: u8, key: &str, typ: u8, data: [u8; 8]) -> bool {
        let Some((p, i)) = self.free_slot() else { return false };
        let mut e = [0xffu8; 32];
        e[0] = ns;
        e[1] = typ;
        e[2] = 1;
        e[3] = 0xff;
        e[8..24].fill(0);
        e[8..8 + key.len().min(15)].copy_from_slice(&key.as_bytes()[..key.len().min(15)]);
        e[24..32].copy_from_slice(&data);
        let mut c = e[0..4].to_vec();
        c.extend_from_slice(&e[8..32]);
        e[4..8].copy_from_slice(&crc32(&c).to_le_bytes());
        let o = p * PAGE + 64 + i * 32;
        self.d[o..o + 32].copy_from_slice(&e);
        self.set_slot(p, i, 2);
        true
    }
}

/// Read an entry of one byte (u8/i8) from NVS.
pub fn get_u8(part: &[u8], namespace: &str, key: &str) -> Option<u8> {
    let mut copy = part.to_vec();
    let n = Nvs { d: &mut copy };
    let ns = n.namespace(namespace)?;
    n.find(ns, key).filter(|(_, _, e)| e[1] & 0x0f == 1).map(|(_, _, e)| e[24])
}

/// Set a u8 entry in NVS, creating the namespace if needed and erasing the
/// entry it replaces. `part` is the whole NVS partition. Returns false if
/// there is no room.
pub fn set_u8(part: &mut [u8], namespace: &str, key: &str, value: u8) -> bool {
    let mut n = Nvs { d: part };
    let ns = match n.namespace(namespace) {
        Some(ns) => ns,
        None => {
            let used: Vec<u8> = n.items().iter().filter(|(_, _, e)| e[0] == 0).map(|(_, _, e)| e[24]).collect();
            let Some(idx) = (1..=254u8).find(|i| !used.contains(i)) else { return false };
            let mut d = [0xff; 8];
            d[0] = idx;
            if !n.write(0, namespace, U8, d) {
                return false;
            }
            idx
        }
    };
    let old = n.find(ns, key);
    let mut d = [0xff; 8];
    d[0] = value;
    if !n.write(ns, key, U8, d) {
        return false;
    }
    if let Some((p, i, e)) = old {
        for k in 0..(e[2] as usize).max(1) {
            n.set_slot(p, i + k, 0);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_esp_rom() {
        // header of a page written by ESP-IDF: ACTIVE, seq 0, version 0xfe
        let mut h = [0xffu8; 32];
        h[4..8].fill(0);
        h[8] = 0xfe;
        assert_eq!(crc32(&h[4..28]), 0xb9ba_2d84);
    }

    #[test]
    fn set_and_replace() {
        let mut part = vec![0xffu8; 5 * PAGE];
        assert!(set_u8(&mut part, "fw", "oobe", 1));
        assert!(set_u8(&mut part, "fw", "lang", 1));
        assert_eq!(get_u8(&part, "fw", "oobe"), Some(1));
        assert!(set_u8(&mut part, "fw", "oobe", 0));
        assert_eq!(get_u8(&part, "fw", "oobe"), Some(0));
        assert_eq!(get_u8(&part, "fw", "lang"), Some(1));
        assert_eq!(get_u8(&part, "other", "oobe"), None);
        // one namespace entry, two live values, one erased
        let n = Nvs { d: &mut part };
        assert_eq!(n.items().len(), 3);
    }
}
