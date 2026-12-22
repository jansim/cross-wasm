//! Plain C ABI for the browser build (no wasm-bindgen): the JS side copies
//! data into memory obtained from `xt_alloc` and reads results out of a
//! shared staging buffer (`xt_buf_ptr`, with its length returned by the call
//! that filled it or by `xt_buf_len`).

use crate::board::Board;
use crate::machine::Machine;
use std::cell::RefCell;

thread_local! {
    static M: RefCell<Option<Machine>> = const { RefCell::new(None) };
    static ROM: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static BUF: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn set_buf(v: Vec<u8>) -> u32 {
    let n = v.len() as u32;
    BUF.with(|b| *b.borrow_mut() = v);
    n
}

fn err(e: String) -> i32 {
    set_buf(e.into_bytes());
    -1
}

unsafe fn bytes<'a>(p: *const u8, n: u32) -> &'a [u8] {
    if n == 0 { &[] } else { std::slice::from_raw_parts(p, n as usize) }
}

unsafe fn text(p: *const u8, n: u32) -> String {
    String::from_utf8_lossy(bytes(p, n)).into_owned()
}

fn with<R>(f: impl FnOnce(&mut Machine) -> R, d: R) -> R {
    M.with(|m| match m.borrow_mut().as_mut() {
        Some(m) => f(m),
        None => d,
    })
}

#[no_mangle]
pub extern "C" fn xt_alloc(n: u32) -> *mut u8 {
    let mut v = vec![0u8; n.max(1) as usize];
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

#[no_mangle]
pub unsafe extern "C" fn xt_free(p: *mut u8, n: u32) {
    drop(Vec::from_raw_parts(p, n.max(1) as usize, n.max(1) as usize));
}

#[no_mangle]
pub extern "C" fn xt_buf_ptr() -> *const u8 {
    BUF.with(|b| b.borrow().as_ptr())
}

/// Length of the staging buffer: e.g. the error text after a -1 return.
#[no_mangle]
pub extern "C" fn xt_buf_len() -> u32 {
    BUF.with(|b| b.borrow().len() as u32)
}

#[no_mangle]
pub unsafe extern "C" fn xt_set_rom(p: *const u8, n: u32) {
    ROM.with(|r| *r.borrow_mut() = bytes(p, n).to_vec());
}

/// Create a machine with a blank SD card, install a firmware image (a merged
/// 16 MiB flash dump, or an app .bin) and boot it. `board`: 0 = X4 Classic,
/// 1 = X4 Pro, anything else = detect from the image (X4 Classic when it
/// names neither). Returns 0 or -1 (error text in buf).
#[no_mangle]
pub unsafe extern "C" fn xt_load(p: *const u8, n: u32, sd_mib: u32, board: u32) -> i32 {
    let rom = ROM.with(|r| r.borrow().clone());
    let mut m = match Machine::new(&rom) {
        Ok(m) => m,
        Err(e) => return err(e),
    };
    let fw = bytes(p, n);
    let board = match board {
        0 | 1 => Board::from_id(board),
        _ => Board::detect(fw).unwrap_or_default(),
    };
    m.set_board(board);
    if let Err(e) = m.load_firmware(fw) {
        return err(e);
    }
    // keep the card from a previous session
    let old_disk = M.with(|o| o.borrow_mut().as_mut().and_then(|o| o.sys.p.sd.disk.take()));
    match old_disk {
        Some(d) => m.sys.p.sd.disk = Some(d),
        None if sd_mib > 0 => m.sd_format(sd_mib),
        None => {}
    }
    if let Err(e) = m.boot() {
        return err(e);
    }
    M.with(|o| *o.borrow_mut() = Some(m));
    0
}

/// Power-cycle the device (keeps flash and the SD card).
#[no_mangle]
pub extern "C" fn xt_reset() -> i32 {
    with(|m| m.reset(1).map(|_| 0).unwrap_or_else(err), -1)
}

/// 1 if the stock Xteink firmware is loaded and its first-run setup isn't done.
#[no_mangle]
pub extern "C" fn xt_setup_pending() -> u32 {
    with(|m| m.setup_pending() as u32, 0)
}

/// Mark the stock Xteink firmware's first-run setup as done; it takes effect
/// at the next restart. Returns 0, or -1 if the flash has no NVS partition
/// with room.
#[no_mangle]
pub extern "C" fn xt_skip_setup() -> i32 {
    with(|m| if m.skip_setup() { 0 } else { -1 }, -1)
}

/// Run up to `cycles` (240 MHz) emulated cycles. Returns cycles advanced.
#[no_mangle]
pub extern "C" fn xt_run(cycles: f64) -> f64 {
    with(|m| m.run(cycles as u64) as f64, 0.0)
}

/// Emulated time in seconds.
#[no_mangle]
pub extern "C" fn xt_time() -> f64 {
    with(|m| m.sys.p.cycles as f64 / crate::periph::CPU_HZ as f64, 0.0)
}

/// Executed instruction count of both cores.
#[no_mangle]
pub extern "C" fn xt_insns() -> f64 {
    with(|m| m.cpus.iter().map(|c| c.insn_count).sum::<u64>() as f64, 0.0)
}

/// bit0 halted, bit1 deep sleep, bit2 display busy
#[no_mangle]
pub extern "C" fn xt_status() -> u32 {
    with(
        |m| {
            (m.halted.is_some() as u32)
                | ((m.sleeping as u32) << 1)
                | ((m.sys.p.display.busy(m.sys.p.cycles) as u32) << 2)
        },
        1,
    )
}

#[no_mangle]
pub extern "C" fn xt_halt_reason() -> u32 {
    with(|m| set_buf(m.halted.clone().unwrap_or_default().into_bytes()), 0)
}

#[no_mangle]
pub extern "C" fn xt_restarts() -> u32 {
    with(|m| m.restarts, 0)
}

/// Panel contents: width*height bytes, 0 = black, 255 = white.
#[no_mangle]
pub extern "C" fn xt_fb_ptr() -> *const u8 {
    with(|m| m.sys.p.display.visible.as_ptr(), std::ptr::null())
}

#[no_mangle]
pub extern "C" fn xt_fb_width() -> u32 {
    crate::display::W as u32
}

#[no_mangle]
pub extern "C" fn xt_fb_height() -> u32 {
    crate::display::H as u32
}

/// Increments every time the panel finishes a refresh.
#[no_mangle]
pub extern "C" fn xt_fb_frame() -> u32 {
    with(|m| m.sys.p.display.frame, 0)
}

/// Press (1) or release (0) a button wired to `pin` (active low).
#[no_mangle]
pub extern "C" fn xt_button(pin: u32, pressed: u32) {
    with(|m| m.set_gpio_input(pin, pressed == 0), ())
}

/// The device a firmware image is built for, from the board names it
/// carries: 0 = X4 Classic, 1 = X4 Pro, 255 = it names neither.
#[no_mangle]
pub unsafe extern "C" fn xt_detect(p: *const u8, n: u32) -> u32 {
    Board::detect(bytes(p, n)).map(|b| b.id()).unwrap_or(255)
}

/// The emulated device: 0 = X4 Classic, 1 = X4 Pro.
#[no_mangle]
pub extern "C" fn xt_board() -> u32 {
    with(|m| m.board().id(), 0)
}

/// Touch the screen at panel pixel (x, y) of the 800x480 panel (down = 1), or
/// lift the finger (down = 0). X4 Pro only.
#[no_mangle]
pub extern "C" fn xt_touch(x: u32, y: u32, down: u32) {
    with(|m| m.set_touch(if down != 0 { Some((x, y)) } else { None }), ())
}

/// Press (1) or release (0) the X4 Pro's capacitive Home key.
#[no_mangle]
pub extern "C" fn xt_home(down: u32) {
    with(|m| m.set_home_key(down != 0), ())
}

/// Console output (USB-serial-JTAG + UART0) since the last call; length in buf.
#[no_mangle]
pub extern "C" fn xt_console() -> u32 {
    with(
        |m| {
            let mut v = m.take_console();
            v.append(&mut m.sys.p.uart);
            set_buf(v)
        },
        0,
    )
}

/// Characters typed into UART0.
#[no_mangle]
pub unsafe extern "C" fn xt_uart_input(p: *const u8, n: u32) {
    let d = bytes(p, n).to_vec();
    with(|m| { m.sys.p.uart_rx.extend(d); m.sys.p.irq_dirty = true; }, ())
}

#[no_mangle]
pub extern "C" fn xt_set_time(unix: f64) {
    with(|m| m.set_time(unix as i64), ())
}

#[no_mangle]
pub unsafe extern "C" fn xt_sd_write(pp: *const u8, pn: u32, dp: *const u8, dn: u32) -> i32 {
    let path = text(pp, pn);
    let data = bytes(dp, dn);
    with(|m| m.sd_write_file(&path, data).map(|_| 0).unwrap_or_else(err), -1)
}

/// Newline separated "path\tsize" list; length in buf.
#[no_mangle]
pub extern "C" fn xt_sd_list() -> u32 {
    with(
        |m| {
            let mut s = String::new();
            for (p, n) in m.sd_list() {
                s.push_str(&format!("{}\t{}\n", p, n));
            }
            set_buf(s.into_bytes())
        },
        0,
    )
}

/// File contents into buf; returns length, or -1 when not found.
#[no_mangle]
pub unsafe extern "C" fn xt_sd_read(pp: *const u8, pn: u32) -> i32 {
    let path = text(pp, pn);
    with(|m| m.sd_read_file(&path).map(|d| set_buf(d) as i32).unwrap_or(-1), -1)
}

/// Newline separated "name\tsize\td|f" entries of a directory into buf;
/// returns the length, or -1 when there is no such directory.
#[no_mangle]
pub unsafe extern "C" fn xt_sd_list_dir(pp: *const u8, pn: u32) -> i32 {
    let path = text(pp, pn);
    with(
        |m| {
            let Some(ents) = m.sd_list_dir(&path) else { return -1 };
            let lines = ents.iter().map(|(n, s, d)| format!("{}\t{}\t{}\n", n, s, if *d { 'd' } else { 'f' }));
            set_buf(lines.collect::<String>().into_bytes()) as i32
        },
        -1,
    )
}

/// Create a directory with its parents; returns 0, or -1 when that fails.
#[no_mangle]
pub unsafe extern "C" fn xt_sd_mkdir(pp: *const u8, pn: u32) -> i32 {
    let path = text(pp, pn);
    with(|m| if m.sd_mkdir(&path) { 0 } else { -1 }, -1)
}

/// Delete a file or a directory tree; returns 0, or -1 when not found.
#[no_mangle]
pub unsafe extern "C" fn xt_sd_remove(pp: *const u8, pn: u32) -> i32 {
    let path = text(pp, pn);
    with(|m| if m.sd_remove(&path) { 0 } else { -1 }, -1)
}

#[no_mangle]
pub unsafe extern "C" fn xt_sd_image(p: *const u8, n: u32) {
    let d = bytes(p, n);
    with(|m| m.sd_image(d), ())
}

#[no_mangle]
pub extern "C" fn xt_sd_format(mib: u32) {
    with(|m| m.sd_format(mib), ())
}
