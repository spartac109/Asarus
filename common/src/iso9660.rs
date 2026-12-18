//! Primary ISO 9660 volume, single-extent files. All offsets are relative to the ISO.
use crate::Iso;
use alloc::{format, string::String, vec, vec::Vec};

type Result<T> = core::result::Result<T, &'static str>;
#[derive(Clone, Copy)]
struct Extent {
    start: u64,
    len: usize,
    directory: bool,
}
impl Extent {
    fn parse(d: &[u8], total: u64) -> Option<Self> {
        if d.len() < 34 || d[25] & 0x80 != 0 || d[1] != 0 || d[26] != 0 {
            return None;
        }
        let start = u32::from_le_bytes(d[2..6].try_into().ok()?) as u64 * 2048;
        let len = u32::from_le_bytes(d[10..14].try_into().ok()?) as usize;
        (start + len as u64 <= total).then_some(Self {
            start,
            len,
            directory: d[25] & 2 != 0,
        })
    }
}
pub struct Linux {
    pub kernel: Vec<u8>,
    pub initrd: Vec<u8>,
    pub args: String,
    /// Archiso/CachyOS live initramfs needs img_dev + img_loop filled by the loader.
    pub needs_loop: bool,
}

fn extract(
    e: Extent,
    limit: usize,
    read: &mut impl FnMut(u64, &mut [u8]) -> bool,
) -> Result<Vec<u8>> {
    if e.len == 0 || e.len > limit {
        return Err("Unsupported file size");
    }
    let mut data = vec![0; e.len];
    if !read(e.start, &mut data) {
        return Err("ISO read failed");
    }
    Ok(data)
}

fn normalized_eq(key: &[u8], name: &[u8]) -> bool {
    key.len() == name.len()
        && key.iter().zip(name).all(|(&a, &b)| {
            let a = if a == b'-' { b'_' } else { a };
            let b = if b == b'-' { b'_' } else { b };
            a.eq_ignore_ascii_case(&b)
        })
}

fn find(buf: &[u8], name: &[u8], directory: bool, total: u64) -> Option<Extent> {
    for block in buf.chunks(2048) {
        let mut b = block;
        while let Some(&n) = b.first() {
            if n == 0 {
                break;
            }
            let entry = b.get(..n as usize)?;
            let mut key = entry.get(33..33 + *entry.get(32)? as usize)?;
            key = key.strip_suffix(b";1").unwrap_or(key);
            key = key.strip_suffix(b".").unwrap_or(key);
            if normalized_eq(key, name) {
                return Extent::parse(entry, total).filter(|e| e.directory == directory);
            }
            b = &b[n as usize..];
        }
    }
    None
}

fn find_archiso(
    root: &[u8],
    total: u64,
    read: &mut impl FnMut(u64, &mut [u8]) -> bool,
) -> Option<(Extent, Extent)> {
    let arch = find(root, b"arch", true, total)?;
    let arch_buf = extract(arch, 256 * 1024, read).ok()?;
    let boot = find(&arch_buf, b"boot", true, total)?;
    let boot_buf = extract(boot, 256 * 1024, read).ok()?;
    let x86 = match find(&boot_buf, b"x86_64", true, total) {
        Some(dir) => dir,
        None => find(&boot_buf, b"x86", true, total)?,
    };
    let x86_buf = extract(x86, 256 * 1024, read).ok()?;
    let pairs: &[(&[u8], &[&[u8]])] = &[
        (
            b"vmlinuz-linux-cachyos",
            &[
                b"initramfs-linux-cachyos.img" as &[u8],
                b"initramfs-linux-cachyos",
            ],
        ),
        (
            b"vmlinuz-linux-cachyos-lts",
            &[b"initramfs-linux-cachyos-lts.img", b"initramfs-linux-cachyos-lts"],
        ),
        (
            b"vmlinuz-linux",
            &[b"initramfs-linux.img", b"initramfs-linux"],
        ),
    ];
    for (kernel_name, initrds) in pairs {
        if let Some(kernel) = find(&x86_buf, kernel_name, false, total) {
            for initrd_name in *initrds {
                if let Some(initrd) = find(&x86_buf, initrd_name, false, total) {
                    return Some((kernel, initrd));
                }
            }
        }
    }
    None
}

fn ascii(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| {
            if (0x20..0x7f).contains(b) {
                *b as char
            } else {
                '?'
            }
        })
        .collect()
}

fn list_names(buf: &[u8], out: &mut String, limit: usize) {
    let mut count = 0usize;
    for block in buf.chunks(2048) {
        let mut b = block;
        while let Some(&n) = b.first() {
            if n == 0 {
                break;
            }
            let Some(entry) = b.get(..n as usize) else {
                return;
            };
            let Some(&len) = entry.get(32) else {
                return;
            };
            let Some(mut key) = entry.get(33..33 + len as usize) else {
                return;
            };
            key = key.strip_suffix(b";1").unwrap_or(key);
            key = key.strip_suffix(b".").unwrap_or(key);
            if !(len == 1 && (key == [0] || key == [1])) {
                if count < limit {
                    out.push_str(if entry[25] & 2 != 0 { "[d]" } else { "[f]" });
                    out.push_str(&ascii(key));
                    out.push(' ');
                }
                count += 1;
            }
            b = &b[n as usize..];
        }
    }
    if count > limit {
        out.push_str("...");
    }
}

/// Detailed ASCII probe for ASARUS.LOG. Never fails; reports what was readable.
pub fn describe(image: &Iso, mut read: impl FnMut(u64, &mut [u8]) -> bool) -> String {
    let mut out = String::new();
    let mut pvd = [0u8; 2048];
    if !read(32768, &mut pvd) {
        return String::from("PVD read failed");
    }
    out.push_str(&format!(
        "PVD={} block_le={} ",
        ascii(&pvd[..7]),
        u16::from_le_bytes([pvd[128], pvd[129]])
    ));
    let Some(root_extent) = Extent::parse(&pvd[156..], image.bytes) else {
        out.push_str("root_extent=invalid");
        return out;
    };
    let Ok(root) = extract(root_extent, 256 * 1024, &mut read) else {
        out.push_str("root_dir_read_failed");
        return out;
    };
    out.push_str("root=[");
    list_names(&root, &mut out, 40);
    out.push_str("] ");
    for dirname in [&b"arch"[..], &b"boot"[..], &b"casper"[..]] {
        let Some(dir) = find(&root, dirname, true, image.bytes) else {
            continue;
        };
        let Ok(buf) = extract(dir, 256 * 1024, &mut read) else {
            out.push_str(&format!("/{}=read_failed ", ascii(dirname)));
            continue;
        };
        out.push_str(&format!("/{}=[", ascii(dirname)));
        list_names(&buf, &mut out, 40);
        out.push_str("] ");
        if dirname == b"arch"
            && let Some(boot) = find(&buf, b"boot", true, image.bytes)
            && let Ok(boot_buf) = extract(boot, 256 * 1024, &mut read)
        {
            out.push_str("/arch/boot=[");
            list_names(&boot_buf, &mut out, 40);
            out.push_str("] ");
            for xname in [&b"x86_64"[..], &b"x86"[..]] {
                if let Some(xdir) = find(&boot_buf, xname, true, image.bytes)
                    && let Ok(xbuf) = extract(xdir, 256 * 1024, &mut read)
                {
                    out.push_str(&format!("/arch/boot/{}=[", ascii(xname)));
                    list_names(&xbuf, &mut out, 40);
                    out.push_str("] ");
                }
            }
        }
    }
    out
}

pub fn load(image: &Iso, mut read: impl FnMut(u64, &mut [u8]) -> bool) -> Result<Linux> {
    let mut pvd = [0u8; 2048];
    if !read(32768, &mut pvd) || &pvd[..7] != b"\x01CD001\x01" || pvd[128..130] != [0, 8] {
        return Err("Expected ISO 9660, 2048-byte sectors");
    }
    let root_extent = Extent::parse(&pvd[156..], image.bytes).ok_or("Invalid root")?;
    let root = extract(root_extent, 256 * 1024, &mut read)?;
    let (contents, kernel, initrd, args, needs_loop, kernel_limit, initrd_limit);
    if let Some(casper) = find(&root, b"casper", true, image.bytes) {
        if image
            .name
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '\\'))
        {
            return Err("Rename ISO without spaces or quotes");
        }
        contents = extract(casper, 256 * 1024, &mut read)?;
        kernel = find(&contents, b"vmlinuz", false, image.bytes).ok_or("Unsupported kernel layout")?;
        initrd = find(&contents, b"initrd", false, image.bytes).ok_or("Unsupported initrd layout")?;
        args = format!("boot=casper iso-scan/filename={}", image.name);
        needs_loop = false;
        kernel_limit = 32 << 20;
        initrd_limit = 160 << 20;
    } else if let Some((k, r)) = find_archiso(&root, image.bytes, &mut read) {
        if image
            .name
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '\\'))
        {
            return Err("Rename ISO without spaces or quotes");
        }
        // CachyOS / archiso loopback boot. UUID and path are substituted by the
        // UEFI loader after reading the FAT volume serial and ISO file path.
        return finish(
            image,
            extract(k, 64 << 20, &mut read)?,
            extract(r, 512 << 20, &mut read)?,
            format!(
                "archisobasedir=arch img_dev=UUID=__ASARUS_VOLUME_UUID__ img_loop=__ASARUS_ISO_PATH__ cow_spacesize=10G copytoram=auto module_blacklist=pcspkr i915.modeset=1 amdgpu.modeset=1 nvme_load=yes"
            ),
            true,
        );
    } else {
        let boot = find(&root, b"boot", true, image.bytes).ok_or("Unsupported ISO layout")?;
        contents = extract(boot, 256 * 1024, &mut read)?;
        kernel = find(&contents, b"vmlinuz64", false, image.bytes).ok_or("Unsupported kernel layout")?;
        initrd = find(&contents, b"corepure64.gz", false, image.bytes).ok_or("Unsupported initrd layout")?;
        args = String::from("loglevel=3");
        needs_loop = false;
        kernel_limit = 32 << 20;
        initrd_limit = 160 << 20;
    }
    let _ = contents;
    finish(
        image,
        extract(kernel, kernel_limit, &mut read)?,
        extract(initrd, initrd_limit, &mut read)?,
        args,
        needs_loop,
    )
}

fn finish(image: &Iso, k: Vec<u8>, r: Vec<u8>, args: String, needs_loop: bool) -> Result<Linux> {
    if k.get(514..518) != Some(b"HdrS") {
        return Err("Invalid Linux kernel");
    }
    let mut args = args;
    for (enabled, flag) in image
        .flags
        .iter()
        .zip([" nomodeset", " loglevel=7", " toram"])
    {
        if *enabled {
            if needs_loop && flag == " toram" {
                args.push_str(" copytoram=y");
            } else {
                args.push_str(flag);
            }
        }
    }
    if !image.flags[1] {
        args.push_str(" quiet");
    }
    Ok(Linux {
        kernel: k,
        initrd: r,
        args,
        needs_loop,
    })
}

#[test]
fn invalid_images_fail_closed() {
    let img = Iso::new("a.iso".into(), 30000);
    assert!(load(&img, |_, _| false).is_err());
    assert!(load(&img, |_, _| true).is_err());
    assert!(Extent::parse(&[0xff; 36], 1).is_none());
}

#[test]
fn parses_cachyos_archiso_layout() {
    // Minimal in-memory ISO 9660 with /arch/boot/x86_64 and CachyOS names.
    let blocks = 60usize;
    let mut iso = vec![0u8; blocks * 2048];
    iso[16 * 2048..16 * 2048 + 7].copy_from_slice(b"\x01CD001\x01");
    iso[16 * 2048 + 128..16 * 2048 + 130].copy_from_slice(&[0, 8]);
    let record = |name: &[u8], lba: u32, size: u32, dir: bool| -> Vec<u8> {
        let mut r = vec![0u8; 33 + name.len() + (name.len() % 2)];
        r[0] = r.len() as u8;
        r[2..6].copy_from_slice(&lba.to_le_bytes());
        r[6..10].copy_from_slice(&lba.to_be_bytes());
        r[10..14].copy_from_slice(&size.to_le_bytes());
        r[14..18].copy_from_slice(&size.to_be_bytes());
        if dir {
            r[25] = 2;
        }
        r[28..30].copy_from_slice(&[1, 0]);
        r[32] = name.len() as u8;
        r[33..33 + name.len()].copy_from_slice(name);
        r
    };
    fn put(iso: &mut [u8], lba: usize, data: &[u8]) {
        let start = lba * 2048;
        iso[start..start + data.len()].copy_from_slice(data);
    }
    // PVD root extent record at 156.
    let root_rec = record(&[0], 20, 2048, true);
    iso[16 * 2048 + 156..16 * 2048 + 156 + root_rec.len()].copy_from_slice(&root_rec);
    // root(20) -> arch(21) -> boot(22) -> x86_64(23) -> files(30,40).
    put(&mut iso, 20, &record(b"arch", 21, 2048, true));
    put(&mut iso, 21, &record(b"boot", 22, 2048, true));
    put(&mut iso, 22, &record(b"x86_64", 23, 2048, true));
    let mut files = record(b"VMLINUZ_LINUX_CACHYOS;1", 30, 4096, false);
    files.extend_from_slice(&record(
        b"INITRAMFS_LINUX_CACHYOS.IMG;1",
        40,
        100,
        false,
    ));
    put(&mut iso, 23, &files);
    iso[30 * 2048 + 514..30 * 2048 + 518].copy_from_slice(b"HdrS");
    let img = Iso::new("CachyOS.iso".into(), iso.len() as u64);
    let linux = load(&img, |off, buf| {
        let off = off as usize;
        if off + buf.len() > iso.len() {
            return false;
        }
        buf.copy_from_slice(&iso[off..off + buf.len()]);
        true
    })
    .unwrap();
    assert!(linux.needs_loop);
    assert!(linux.args.contains("img_dev=UUID=__ASARUS_VOLUME_UUID__"));
    assert!(linux.args.contains("img_loop=__ASARUS_ISO_PATH__"));
    assert_eq!(linux.kernel.len(), 4096);
    assert_eq!(linux.initrd.len(), 100);
}
