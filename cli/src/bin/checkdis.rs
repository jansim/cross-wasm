use std::io::BufRead;
fn main() {
    let path = std::env::args().nth(1).unwrap();
    let f = std::io::BufReader::new(std::fs::File::open(path).unwrap());
    let mut bad = std::collections::HashMap::<String, (u32, String)>::new();
    let mut ok = 0;
    for line in f.lines() {
        let line = line.unwrap();
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 3 { continue; }
        let hex = parts[1].trim();
        let name = parts[2].split_whitespace().next().unwrap_or("");
        if name.is_empty() || name.starts_with("ee.") || name.starts_with(".") || hex.len() % 2 != 0 { continue; }
        // objdump prints bytes in memory order
        let bytes: Vec<u8> = (0..hex.len()/2).map(|i| u8::from_str_radix(&hex[2*i..2*i+2],16).unwrap()).collect();
        // objdump shows little-endian insns as a big-endian number string
        let mut insn = 0u32; for b in &bytes { insn = (insn << 8) | *b as u32; }
        let len = xtemu::disasm::insn_len((insn & 0xff) as u8);
        let mine = xtemu::disasm::mnemonic(insn);
        let base = name.split('.').next().unwrap();
        let theirs_norm = match name {
            n if n.starts_with("rsr.") || n.starts_with("wsr.") || n.starts_with("xsr.") || n.starts_with("rur.") || n.starts_with("wur.") => base,
            n if (n.starts_with("mula.") || n.starts_with("muls.") || n.starts_with("mul.") || n.starts_with("umul.")) && n != "mul.s" => base,
            "ld.qr" | "st.qr" | "mv.qr" => "pie",
            "ritlb0"|"ritlb1"|"iitlb"|"pitlb"|"witlb"|"rdtlb0"|"rdtlb1"|"idtlb"|"pdtlb"|"wdtlb" => "tlb",
            "dhwb"|"dhwbi"|"dhi"|"dii"|"dpfr"|"dpfw"|"dpfro"|"dpfwo"|"ihi"|"iii"|"ipf"|"dpfl"|"dhu"|"diu"|"diwb"|"diwbi"|"ipfl"|"ihu"|"iiu" => "cache",
            "lict"|"sict"|"licw"|"sicw"|"ldct"|"sdct"|"rfdo"|"rfdd" => "imp",
            n => n,
        };
        if len as usize != bytes.len() || mine != theirs_norm {
            let e = bad.entry(format!("{} vs {} len {} vs {}", mine, theirs_norm, len, bytes.len())).or_insert((0, line.clone()));
            e.0 += 1;
        } else { ok += 1; }
    }
    println!("ok {}", ok);
    let mut v: Vec<_> = bad.into_iter().collect(); v.sort_by_key(|x| std::cmp::Reverse(x.1.0));
    for (k,(n,l)) in v.iter().take(60) { println!("{:6} {}   e.g. {}", n, k, l); }
}
