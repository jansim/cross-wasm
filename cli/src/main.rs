use std::io::Write;
use xtemu::board::Board;
use xtemu::machine::Machine;

struct Syms(Vec<(u32, u32, String)>);
impl Syms {
    fn load(path: &str) -> Syms {
        let d = match std::fs::read(path) { Ok(d) => d, Err(_) => return Syms(vec![]) };
        let rd16 = |o: usize| u16::from_le_bytes([d[o], d[o + 1]]) as usize;
        let rd32 = |o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap());
        let shoff = rd32(0x20) as usize; let shentsize = rd16(0x2e); let shnum = rd16(0x30);
        let mut out = vec![];
        for i in 0..shnum {
            let sh = shoff + i * shentsize;
            if rd32(sh + 4) != 2 { continue; }
            let off = rd32(sh + 0x10) as usize; let size = rd32(sh + 0x14) as usize; let link = rd32(sh + 0x18) as usize;
            let strsh = shoff + link * shentsize; let stroff = rd32(strsh + 0x10) as usize;
            for j in 0..size / 16 {
                let s = off + j * 16;
                let name = rd32(s) as usize; let val = rd32(s + 4); let sz = rd32(s + 8); let info = d[s + 12];
                if info & 0xf != 2 && info & 0xf != 0 { continue; }
                if val == 0 { continue; }
                let mut e = stroff + name; while d[e] != 0 { e += 1; }
                let n = String::from_utf8_lossy(&d[stroff + name..e]).to_string();
                if n.is_empty() || n.starts_with('$') || n.starts_with(".L") { continue; }
                out.push((val, sz, n));
            }
        }
        out.sort();
        Syms(out)
    }
    fn name(&self, a: u32) -> String {
        let i = self.0.partition_point(|x| x.0 <= a);
        if i == 0 { return format!("{:08x}", a); }
        let (v, _, n) = &self.0[i - 1];
        format!("{}+{:#x}", n, a - v)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Ev {
    Gpio(u32, bool),
    Touch(Option<(u32, u32)>),
    Home(bool),
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut rom = "web/esp32s3_rom.bin".to_string();
    let mut fw = String::new();
    let mut elfs = vec![];
    let mut secs = 5.0f64;
    let mut sample = 0f64;
    let mut out_pgm = String::new();
    let mut out_ram = String::new();
    let mut out_sd = String::new();
    let mut out_flash = String::new();
    let mut skip_setup = false;
    let mut trace_unknown = false;
    let mut itrace = 0u64;
    let mut ctrace: Option<(usize, u64, u64)> = None;
    let mut watch: Option<(u32, u32)> = None;
    let mut panel_rev: Option<u8> = None;
    let mut sd_files: Vec<(String, String)> = vec![];
    // input events: (time in cycles, event)
    let mut events: Vec<(u64, Ev)> = vec![];
    let mut board_arg = "auto".to_string();
    let mut shots = String::new();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--rom" => { rom = args[i + 1].clone(); i += 1; }
            "--elf" => { elfs.push(args[i + 1].clone()); i += 1; }
            "--secs" => { secs = args[i + 1].parse().unwrap(); i += 1; }
            "--sample" => { sample = args[i + 1].parse().unwrap(); i += 1; }
            "--pgm" => { out_pgm = args[i + 1].clone(); i += 1; }
            "--skip-setup" => skip_setup = true,
            "--flash-out" => { out_flash = args[i + 1].clone(); i += 1; }
            "--sd-out" => { out_sd = args[i + 1].clone(); i += 1; }
            "--ram" => { out_ram = args[i + 1].clone(); i += 1; }
            "--unknown" => trace_unknown = true,
            "--panel-rev" => { panel_rev = Some(u8::from_str_radix(args[i + 1].trim_start_matches("0x"), 16).unwrap()); i += 1; }
            "--watch" => {
                // --watch lo:hi (hex): log 32-bit writes to [lo, hi)
                let (lo, hi) = args[i + 1].split_once(':').unwrap();
                watch = Some((u32::from_str_radix(lo, 16).unwrap(), u32::from_str_radix(hi, 16).unwrap()));
                i += 1;
            }
            "--press" => {
                // --press 3.0:down[,4.5:confirm,0:power:2.0...] (optional hold time in seconds)
                for ev in args[i + 1].split(',') {
                    let mut parts = ev.split(':');
                    let (t, b) = (parts.next().unwrap(), parts.next().unwrap());
                    let hold = parts.next().map(|h| (h.parse::<f64>().unwrap() * 240e6) as u64).unwrap_or(24_000_000);
                    let t = (t.parse::<f64>().unwrap() * 240e6) as u64;
                    if b == "home" {
                        events.push((t, Ev::Home(true)));
                        events.push((t + hold, Ev::Home(false)));
                        continue;
                    }
                    let pin = match b { "up" => 0, "down" => 7, "power" => 3, "left" => 5, "right" => 2, "confirm" | "ok" => 8, "back" => 9, x => x.parse().unwrap() };
                    events.push((t, Ev::Gpio(pin, true)));
                    events.push((t + hold, Ev::Gpio(pin, false)));
                }
                i += 1;
            }
            "--board" => { board_arg = args[i + 1].clone(); i += 1; }
            "--tap" => {
                // --tap 3.0:400:240[,5.0:700:100:0.8] (time:x:y[:hold], panel pixels; X4 Pro)
                for ev in args[i + 1].split(',') {
                    let v: Vec<&str> = ev.split(':').collect();
                    let t = (v[0].parse::<f64>().unwrap() * 240e6) as u64;
                    let (x, y): (u32, u32) = (v[1].parse().unwrap(), v[2].parse().unwrap());
                    let hold = v.get(3).map(|h| (h.parse::<f64>().unwrap() * 240e6) as u64).unwrap_or(24_000_000);
                    events.push((t, Ev::Touch(Some((x, y)))));
                    events.push((t + hold, Ev::Touch(None)));
                }
                i += 1;
            }
            "--shots" => { shots = args[i + 1].clone(); i += 1; }
            "--sd" => { let a = &args[i + 1]; let (h, c) = a.split_once('=').unwrap_or((a, a.rsplit('/').next().unwrap())); sd_files.push((h.to_string(), c.to_string())); i += 1; }
            "--ctrace" => { let v: Vec<u64> = args[i + 1].split(':').map(|x| x.parse().unwrap()).collect(); ctrace = Some((v[0] as usize, v[1], v[2])); i += 1; }
            "--itrace" => { itrace = args[i + 1].parse().unwrap(); i += 1; }
            s => fw = s.to_string(),
        }
        i += 1;
    }
    let mut syms = Syms(vec![]);
    for e in &elfs { let s = Syms::load(e); syms.0.extend(s.0); }
    syms.0.sort();
    let mut m = Machine::new(&std::fs::read(&rom).unwrap()).unwrap();
    m.sys.p.log_unknown = trace_unknown;
    m.sys.watch = watch;
    if let Some(r) = panel_rev {
        m.sys.p.display.chip_rev = r;
    }
    let fw_bytes = std::fs::read(&fw).unwrap();
    let detected = Board::detect(&fw_bytes);
    let board = match board_arg.as_str() {
        "x4c" | "classic" => Board::X4Classic,
        "x4pro" | "pro" => Board::X4Pro,
        _ => detected.unwrap_or_default(),
    };
    // a device only runs firmware built for it
    if let Some(d) = detected.filter(|&d| d != board) {
        eprintln!("{} is built for the {}, not the {}", fw, d.name(), board.name());
        std::process::exit(1);
    }
    eprintln!("board: {}", board.name());
    m.set_board(board);
    m.load_firmware(&fw_bytes).unwrap();
    m.sd_format(2048);
    for (h, c) in &sd_files { m.sd_write_file(c, &std::fs::read(h).unwrap()).unwrap(); }
    if skip_setup && !m.skip_setup() { eprintln!("--skip-setup: no NVS partition with room"); }
    m.boot().unwrap();
    for _ in 0..itrace {
        let c = &mut m.cpus[0];
        let pc = c.pc;
        let insn = { use xtemu::cpu::Bus; m.sys.fetch(0, pc) };
        println!("{:08x} {:<10} {:<28} a0={:08x} a1={:08x} a2={:08x} a3={:08x} wb={} ws={:04x} ps={:05x}", pc, xtemu::disasm::mnemonic(insn), syms.name(pc), c.a(0), c.a(1), c.a(2), c.a(3), c.sr[72], c.sr[73], c.sr[230]);
        c.run(&mut m.sys, 1);
    }
    let total = (secs * 240e6) as u64;
    let step = if sample > 0.0 { (sample * 240e6) as u64 } else { 24_000_000 };
    let t0 = std::time::Instant::now();
    let mut done = 0u64;
    let mut insns0 = 0u64;
    events.sort_by_key(|e| e.0);
    let mut ev_i = 0;
    let mut shot_n = 0;
    while done < total {
        while ev_i < events.len() && events[ev_i].0 <= done {
            let ev = events[ev_i].1;
            let pressed = matches!(ev, Ev::Gpio(_, true) | Ev::Home(true) | Ev::Touch(Some(_)));
            if pressed && !shots.is_empty() {
                let path = format!("{}/shot{:02}.pgm", shots, shot_n);
                shot_n += 1;
                let mut f = std::fs::File::create(&path).unwrap();
                write!(f, "P5\n800 480\n255\n").unwrap();
                f.write_all(&m.sys.p.display.visible).unwrap();
            }
            match ev {
                Ev::Gpio(pin, down) => m.set_gpio_input(pin, !down),
                Ev::Touch(p) => m.set_touch(p),
                Ev::Home(down) => m.set_home_key(down),
            }
            ev_i += 1;
        }
    if let Some((core, start, count)) = ctrace { if done >= start {
        let mut last = String::new();
        let all = std::env::var("XT_ALL").is_ok();
        for k in 0..count {
            for ci in 0..2 {
                if m.cpus[ci].stalled { continue; }
                if ci == core {
                    let c = &m.cpus[ci];
                    let n = syms.name(c.pc);
                    let f = n.split('+').next().unwrap_or("").to_string();
                    if all { let insn = { use xtemu::cpu::Bus; m.sys.fetch(ci, c.pc) }; println!("{:08x} {:06x} {:<12} {:<36} a2={:08x} a3={:08x} a4={:08x} a5={:08x} a8={:08x} a9={:08x} a10={:08x} a11={:08x} a12={:08x} a15={:08x}", c.pc, insn & 0xffffff, xtemu::disasm::mnemonic(insn), n, c.a(2), c.a(3), c.a(4), c.a(5), c.a(8), c.a(9), c.a(10), c.a(11), c.a(12), c.a(15)); }
                    if f != last { println!("{} {:08x} {} ps={:05x} a2={:08x} a3={:08x}", m.sys.p.cycles + k % 400, c.pc, n, c.sr[230], c.a(2), c.a(3)); last = f; }
                }
                let c = &mut m.cpus[ci];
                if c.run(&mut m.sys, 1) == 0 { c.advance_idle(1); }
            }
            if k % 400 == 399 { m.sys.p.cycles += 400; m.sys.p.tick(); m.sync_irqs(); }
        }
        return;
    } }
        let mut lim = if ev_i < events.len() { events[ev_i].0 - done } else { u64::MAX };
        if let Some((_, start, _)) = ctrace { if start > done { lim = lim.min(start - done); } }
        let n = m.run(step.min(total - done).min(lim.max(1)));
        done += n;
        let con = m.take_console();
        if !con.is_empty() { std::io::stdout().write_all(&con).unwrap(); }
        let u = std::mem::take(&mut m.sys.p.uart);
        if !u.is_empty() { for l in String::from_utf8_lossy(&u).lines() { println!("[uart] {}", l); } }
        for l in m.sys.trace_log.drain(..) { println!("[trace] {}", l); }
        for l in m.sys.p.trace.drain(..) { println!("[mmio] {}", l); }
        if sample > 0.0 {
            for c in &m.cpus {
                if c.stalled { continue; }
                println!("[t={:.3}s] core{} pc={:08x} {} ps={:05x} wait={} a0={} insns={} lastmmio={:08x}", done as f64 / 240e6, c.id, c.pc, syms.name(c.pc), c.sr[230], c.waiting, syms.name(c.a(0)), c.insn_count, m.sys.p.last_read[c.id]);
            }
        }
        if let Some(h) = &m.halted { println!("HALT: {}", h); break; }
        if n == 0 { break; }
    }
    let insns: u64 = m.cpus.iter().map(|c| c.insn_count).sum::<u64>() - insns0;
    insns0 = insns; let _ = insns0;
    let el = t0.elapsed().as_secs_f64();
    eprintln!("\n--- emulated {:.2}s in {:.2}s wall, {} insns ({:.1} MIPS), idle-skipped {:.2}s, frames {}, restarts {}",
        done as f64 / 240e6, el, insns, insns as f64 / el / 1e6, m.idle_cycles as f64 / 240e6, m.sys.p.display.frame, m.restarts);
    for c in &m.cpus { eprintln!("core{} pc={} exccause={} epc1={} inten={:08x} lvl={:08x} latched={:08x} ps={:x}", c.id, syms.name(c.pc), c.sr[232], syms.name(c.sr[177]), c.sr[228], c.int_level, c.int_latched, c.sr[230]); }
    for core in 0..2u32 { let b = 0x600C_2000 + core*0x800; let v: Vec<String> = (0..99u32).filter_map(|s| { let m = m.sys.p.get(b+4*s)&0x1f; if m != 0 && m!=16 { Some(format!("{}->{}", s, m)) } else { None } }).collect(); eprintln!("map core{}: {}", core, v.join(" ")); }
    eprintln!("systimer conf={:x} ena={:x} raw={:x} t={:?} cnt0={} cnt1={}", m.sys.p.get(0x6002_3000), m.sys.p.get(0x6002_3064), m.sys.p.st_int_raw, m.sys.p.st_t, m.sys.p.st_count(0), m.sys.p.st_count(1));
    eprintln!("display busy_until={} now={} cmds={} refreshes={} gpio18cfg={:08x} gpio_status={:x} gpio_en={:x}", m.sys.p.display.busy_until, m.sys.p.cycles, m.sys.p.display.cmd_count, m.sys.p.display.refreshes, m.sys.p.get(0x6000_4074 + 4*18), m.sys.p.gpio_status, m.sys.p.get(0x6000_4020));
    for (i, (pc, a0s)) in m.restart_snapshot.iter().enumerate() {
        eprintln!("restart snapshot core{} pc={}", i, syms.name(*pc));
        let mut it = a0s.iter();
        while let Some(&a) = it.next() {
            if a >> 16 == 0xEEEE { let pc = *it.next().unwrap(); let va = *it.next().unwrap(); eprintln!("   exception cause={} pc={} excvaddr={:08x}", a & 0xffff, syms.name(pc), va); }
            else if a >> 30 != 0 { eprintln!("   {}", syms.name((a & 0x3fff_ffff) | 0x4000_0000)); }
        }
    }
    eprintln!("from_cpu: {:x} {:x} {:x} {:x}", m.sys.p.get(0x600C_0030), m.sys.p.get(0x600C_0034), m.sys.p.get(0x600C_0038), m.sys.p.get(0x600C_003C));
    if !out_ram.is_empty() {
        let (w, h, px) = m.sys.p.display.ram_image();
        let mut data = format!("P5\n{} {}\n255\n", w, h).into_bytes();
        data.extend_from_slice(&px);
        std::fs::write(&out_ram, data).unwrap();
    }
    if !out_sd.is_empty() {
        for (path, _) in m.sd_list() {
            // a card can hold any name: keep the files inside the folder
            let rel = path.trim_start_matches('/');
            if path.ends_with('/') || rel.split('/').any(|c| c.is_empty() || c == "..") { continue; }
            let Some(data) = m.sd_read_file(&path) else { continue };
            let to = std::path::Path::new(&out_sd).join(rel);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::write(to, data).unwrap();
        }
    }
    if !out_flash.is_empty() {
        std::fs::write(&out_flash, &m.sys.flash).unwrap();
    }
    if !out_pgm.is_empty() {
        let mut f = std::fs::File::create(&out_pgm).unwrap();
        write!(f, "P5\n800 480\n255\n").unwrap();
        f.write_all(&m.sys.p.display.visible).unwrap();
    }
}
