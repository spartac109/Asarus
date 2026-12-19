#![no_std]
#![no_main]
extern crate alloc;
mod fat;
use alloc::format;
use asarus_common::{Family, Input, Menu, Page, config::Theme, iso9660, screen};
use core::{
    alloc::{GlobalAlloc, Layout},
    ptr,
    sync::atomic::{AtomicUsize, Ordering},
};

// The bridge checks E820 before entry. The heap never overlaps the Linux
// payload at 1 MiB, or the initrd at 64 MiB. Only the bootstrap CPU runs.
struct Arena;
static TOP: AtomicUsize = AtomicUsize::new(0x0e00_0000);
unsafe impl GlobalAlloc for Arena {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let base = (TOP.load(Ordering::Relaxed) + l.align() - 1) & !(l.align() - 1);
        if l.size() > 0x1c00_0000 - base {
            return ptr::null_mut();
        }
        TOP.store(base + l.size(), Ordering::Relaxed);
        base as *mut u8
    }
    unsafe fn dealloc(&self, _: *mut u8, _: Layout) {}
}
#[global_allocator]
static HEAP: Arena = Arena;

fn bios(command: u8) -> u16 {
    unsafe {
        ptr::write_volatile(0x5030 as *mut u8, command);
        let call: extern "C" fn() = core::mem::transmute(0x8200usize);
        call();
        ptr::read_volatile(0x5034 as *const u16)
    }
}

fn line(row: usize, text: &str, active: bool) {
    let ink = if active { 0x1f00 } else { 0x0700 };
    for (col, c) in text.bytes().take(79).enumerate() {
        unsafe {
            ptr::write_volatile(
                (0xb8000 as *mut u16).add(row * 80 + col),
                ink | u16::from(c),
            );
        }
    }
}

fn text(m: &Menu, msg: &str, sizes: bool) {
    bios(5);
    line(1, "  ASARUS    /    Legacy BIOS    /    F2 Theme", true);
    if m.page == Page::Images {
        if m.images.is_empty() {
            line(4, "  No images in / or /ISO", false);
        }
        for (i, img) in m
            .images
            .iter()
            .enumerate()
            .skip(m.selected / 10 * 10)
            .take(10)
        {
            let label = if sizes {
                format!("  {}   {} MiB", img.name, img.bytes >> 20)
            } else {
                format!("  {}", img.name)
            };
            line(4 + i % 10, &label, m.selected == i);
        }
    } else if let Some(img) = m.current() {
        line(3, &img.name, false);
        let labels = match img.family {
            Family::Windows => ["Hardware checks", "Local account", "Diagnostics"],
            _ => ["Safe graphics", "Verbose boot", "Copy to RAM"],
        };
        for (i, label) in labels.iter().enumerate().take(img.options().len()) {
            line(
                i + 5,
                &format!("  [{}] {}", if img.flags[i] { "x" } else { " " }, label),
                m.cursor == i,
            );
        }
        line(10, "  [ Boot ]", m.cursor == img.options().len());
    }
    line(18, msg, false);
    line(21, "  Up/Down   Enter   Space   Esc", false);
}

fn graphics(m: &Menu, cfg: &asarus_common::config::Config, msg: &str) -> bool {
    let base = unsafe { ptr::read_volatile(0x5020 as *const u32) };
    if base < 0x14000000 {
        return false;
    }
    let pitch = unsafe { ptr::read_volatile(0x5024 as *const u16) } as usize;
    if pitch < 3200 || base.checked_add(600 * pitch as u32).is_none() {
        return false;
    }
    let canvas = screen::draw(m, cfg, "Legacy BIOS", msg, false);
    for y in 0..600 {
        let p = (base as usize + y * pitch) as *mut u32;
        for x in 0..800 {
            let pixel = if (60..540).contains(&y) && (100..700).contains(&x) {
                canvas.0[(y - 60) * 600 + x - 100]
            } else {
                screen::BG
            };
            unsafe {
                ptr::write_volatile(p.add(x), pixel);
            }
        }
    }
    true
}

fn launch(l: iso9660::Linux) -> &'static str {
    let k = &l.kernel;
    if k.len() < 1024
        || k[0x1f1] == 0
        || k[0x211] & 1 == 0
        || u16::from_le_bytes([k[0x206], k[0x207]]) < 0x203
    {
        return "Unsupported bzImage";
    }
    let setup = (1 + k[0x1f1] as usize) * 512;
    let ram = 0x0400_0000u32;
    let max = u32::from_le_bytes(k[0x22c..0x230].try_into().unwrap());
    if setup >= k.len()
        || setup > 0xc000
        || l.args.len() >= 2048
        || ram + l.initrd.len() as u32 - 1 > max
    {
        return "Invalid Linux layout";
    }
    // Linux x86 real-mode boot protocol. Setup starts at 7000:0200.
    unsafe {
        let a = 0x70000 as *mut u8;
        ptr::write_bytes(a, 0, 65536);
        ptr::copy_nonoverlapping(k.as_ptr(), a, setup);
        *a.add(0x210) = 0xff;
        *a.add(0x211) |= 0x80;
        ptr::write_unaligned(a.add(0x224).cast::<u16>(), 0xdc00);
        ptr::write_unaligned(a.add(0x228).cast::<u32>(), 0x7e000);
        ptr::write_unaligned(a.add(0x218).cast::<u32>(), ram);
        ptr::write_unaligned(a.add(0x21c).cast::<u32>(), l.initrd.len() as u32);
        ptr::copy_nonoverlapping(l.args.as_ptr(), a.add(0xe000), l.args.len());
        ptr::copy_nonoverlapping(k.as_ptr().add(setup), 0x100000 as *mut u8, k.len() - setup);
        ptr::copy_nonoverlapping(l.initrd.as_ptr(), ram as *mut u8, l.initrd.len());
    }
    bios(4);
    "Linux returned"
}

fn data_volume() -> Option<asarus_common::exfat::Volume<impl FnMut(u64, &mut [u8]) -> bool>> {
    let mut mbr = [0; 512];
    fat::sectors(0, &mut mbr)?;
    if mbr[466] != 7 || mbr[510..] != [85, 170] {
        return None;
    }
    let base = u32::from_le_bytes(mbr[470..474].try_into().ok()?);
    let size = u32::from_le_bytes(mbr[474..478].try_into().ok()?);
    base.checked_add(size)?;
    asarus_common::exfat::Volume::open(
        move |lba, out| {
            lba + out.len() as u64 / 512 <= size as u64
                && fat::sectors(base + lba as u32, out).is_some()
        },
        size as u64,
    )
}

#[unsafe(no_mangle)]
#[unsafe(link_section = ".start")]
pub extern "C" fn start() -> ! {
    let Some(disk) = fat::Volume::open() else {
        bios(5);
        line(2, "Asarus: invalid FAT32 volume", true);
        halt()
    };
    let mut m = Menu {
        images: disk.files.iter().map(|p| p.0.clone()).collect(),
        ..Default::default()
    };
    let mut cfg = disk.config.clone();
    let mut volume = disk.split.then(data_volume).flatten();
    let data = volume.as_mut().and_then(|v| v.catalog());
    if disk.split {
        let Some(cat) = &data else {
            bios(5);
            line(2, "Asarus: cannot read exFAT partition 2", true);
            halt()
        };
        m.images = cat.files.iter().map(|p| p.0.clone()).collect();
        cfg = cat.config.clone().unwrap_or_default();
    }
    cfg.apply(&mut m);
    if cfg.theme == Theme::Gui {
        bios(3);
    }
    let mut msg = "";
    loop {
        let mark = TOP.load(Ordering::Relaxed);
        if cfg.theme == Theme::Cli || !graphics(&m, &cfg, msg) {
            text(&m, msg, cfg.show_sizes);
            cfg.theme = Theme::Cli;
        }
        TOP.store(mark, Ordering::Relaxed);
        let key = bios(2) >> 8;
        msg = "";
        let action = match key {
            0x48 => Input::Up,
            0x50 => Input::Down,
            0x1c => Input::Enter,
            0x39 => Input::Space,
            1 => Input::Esc,
            0x3c => {
                cfg.theme = if cfg.theme == Theme::Gui {
                    Theme::Cli
                } else {
                    bios(3);
                    Theme::Gui
                };
                continue;
            }
            _ => continue,
        };
        if m.handle(action) {
            bios(6);
        }
        if m.page == Page::Options && m.current().is_some_and(|i| i.name == "Windows Setup") {
            let (img, cluster) = &disk.files[m.selected];
            disk.windows(*cluster, img.bytes as usize);
            msg = "Cannot load BOOTMGR";
            m.page = Page::Images;
            continue;
        }
        if m.page == Page::Plan {
            let img = m.current().unwrap();

            msg = if img.family == Family::Windows {
                "Windows PE is not supported"
            } else {
                match iso9660::load(img, |off, out| {
                    if let (Some(vol), Some(cat)) = (&mut volume, &data) {
                        vol.read_file(cat.files[m.selected].1, off, out).is_some()
                    } else {
                        disk.read(disk.files[m.selected].1, off, out).is_some()
                    }
                }) {
                    Ok(linux) if linux.needs_loop => "CachyOS requires UEFI boot",
                    Ok(linux) => launch(linux),
                    Err(e) => e,
                }
            };
            m.page = Page::Options;
            TOP.store(mark, Ordering::Relaxed);
        }
    }
}
fn halt() -> ! {
    loop {
        unsafe {
            core::arch::asm!("cli; hlt");
        }
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    bios(5);
    line(1, "Asarus BIOS error", true);
    halt()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(
    dst: *mut core::ffi::c_void,
    src: *const core::ffi::c_void,
    n: usize,
) -> *mut core::ffi::c_void {
    unsafe {
        core::arch::asm!("push esi","mov esi,eax","rep movsb","pop esi",inout("edi")dst=>_,in("eax")src,inout("ecx")n=>_);
    }
    dst
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memset(
    dst: *mut core::ffi::c_void,
    b: i32,
    n: usize,
) -> *mut core::ffi::c_void {
    unsafe {
        core::arch::asm!("rep stosb",inout("edi")dst=>_,in("al")b as u8,inout("ecx")n=>_);
    }
    dst
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memcmp(
    a: *const core::ffi::c_void,
    b: *const core::ffi::c_void,
    n: usize,
) -> i32 {
    for i in 0..n {
        let d = unsafe { *a.cast::<u8>().add(i) as i32 - *b.cast::<u8>().add(i) as i32 };
        if d != 0 {
            return d;
        }
    }
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn bcmp(
    a: *const core::ffi::c_void,
    b: *const core::ffi::c_void,
    n: usize,
) -> i32 {
    unsafe { memcmp(a, b, n) }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memmove(
    d: *mut core::ffi::c_void,
    s: *const core::ffi::c_void,
    n: usize,
) -> *mut core::ffi::c_void {
    if (d as usize) < (s as usize) {
        return unsafe { memcpy(d, s, n) };
    }
    for i in (0..n).rev() {
        unsafe {
            d.cast::<u8>()
                .add(i)
                .write_volatile(s.cast::<u8>().add(i).read_volatile())
        };
    }
    d
}
#[unsafe(no_mangle)]
extern "C" fn rust_eh_personality() {}

#[unsafe(no_mangle)]
extern "C" fn _Unwind_Resume() -> ! {
    halt()
}
