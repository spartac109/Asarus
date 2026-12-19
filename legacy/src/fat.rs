use crate::bios;
use alloc::{format, string::String, vec, vec::Vec};
use asarus_common::{Iso, config::Config};
fn word(d: &[u8], i: usize) -> u16 {
    u16::from_le_bytes(d[i..i + 2].try_into().unwrap())
}
fn long(d: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(d[i..i + 4].try_into().unwrap())
}

// INT 13h extensions use a 32 KiB bounce buffer below 1 MiB.
pub fn sectors(mut lba: u32, mut out: &mut [u8]) -> Option<()> {
    while !out.is_empty() {
        let n = out.len().min(32768);
        let count = n.div_ceil(512) as u32;
        lba.checked_add(count)?;
        let packet = [16u32 | (count << 16), 0x60000000, lba, 0];
        unsafe {
            core::ptr::copy_nonoverlapping(packet.as_ptr(), 0x5010 as *mut u32, 4);
        }
        if bios(1) & 255 == 0 {
            return None;
        }
        unsafe {
            core::ptr::copy_nonoverlapping(0x60000 as *const u8, out.as_mut_ptr(), n);
        }
        lba += count;
        out = &mut out[n..];
    }
    Some(())
}
pub struct Volume {
    table: Vec<u8>,
    spc: u32,
    first: u32,
    root: u32,
    pub files: Vec<(Iso, u32)>,
    pub config: Config,
    pub split: bool,
}
impl Volume {
    pub fn open() -> Option<Self> {
        let mut b = [0u8; 512];
        sectors(2048, &mut b)?;
        let reserved = word(&b, 14) as u32;
        let size = long(&b, 36);
        if word(&b, 11) != 512
            || !matches!(b[13], 1 | 8 | 64)
            || b[16] != 2
            || !(1..=131072).contains(&size)
        {
            return None;
        }
        let mut table = vec![0; size as usize * 512];
        sectors(2048 + reserved, &mut table)?;
        let mut v = Self {
            table,
            spc: b[13] as u32,
            first: 2048 + reserved + size * 2,
            root: long(&b, 44),
            files: Vec::new(),
            config: Config::default(),
            split: false,
        };
        v.scan(v.root, "/")?;
        v.files.sort_unstable_by(|a, b| a.0.name.cmp(&b.0.name));
        Some(v)
    }
    fn lba(&self, c: u32) -> Option<u32> {
        if !(2..(self.table.len() / 4) as u32).contains(&c) {
            return None;
        }
        Some(self.first + (c - 2) * self.spc)
    }
    fn next(&self, c: u32) -> Option<u32> {
        self.lba(c)?;
        Some(long(&self.table, c as usize * 4) & 0x0fff_ffff)
    }
    pub fn read(&self, mut c: u32, offset: u64, mut data: &mut [u8]) -> Option<()> {
        if offset % 512 != 0 || offset > u32::MAX as u64 {
            return None;
        }
        let bytes = self.spc as usize * 512;
        let mut skip = offset as usize % bytes;
        for _ in 0..offset / bytes as u64 {
            c = self.next(c)?;
        }
        while !data.is_empty() {
            let start = self.lba(c)?;
            let mut n = bytes - skip;
            while n < data.len().min(32768) && self.next(c)? == c + 1 {
                c += 1;
                n += bytes;
            }
            let (chunk, rest) = data.split_at_mut(n.min(data.len()));
            sectors(start + (skip / 512) as u32, chunk)?;
            skip = 0;
            c = self.next(c)?;
            data = rest;
        }
        Some(())
    }
    pub fn windows(&self, c: u32, len: usize) -> Option<()> {
        if !(1024..=0x70000).contains(&len) {
            return None;
        }
        // Stage the file above 1 MiB. The bridge relocates it over our Rust code.
        let file = unsafe { core::slice::from_raw_parts_mut(0x100000 as *mut u8, len) };
        self.read(c, 0, file)?;
        let vbr = unsafe { core::slice::from_raw_parts_mut(0x7c00 as *mut u8, 512) };
        sectors(2048, vbr)?;
        unsafe {
            core::ptr::write_volatile(0x5038 as *mut u32, len as u32);
        }
        bios(7);
        None
    }
    fn scan(&mut self, mut c: u32, prefix: &str) -> Option<()> {
        let mut lfn = [0xffffu16; 260];
        for _ in 0..128 {
            let mut b = vec![0; self.spc as usize * 512];
            sectors(self.lba(c)?, &mut b)?;
            for e in b.chunks_exact(32) {
                if e[0] == 0 {
                    return Some(());
                }
                if e[0] == 229 {
                    lfn.fill(0xffff);
                    continue;
                }
                if e[11] == 15 {
                    let n = usize::from(e[0] & 31);
                    if !(1..=20).contains(&n) {
                        return None;
                    }
                    if e[0] & 64 != 0 {
                        lfn.fill(0xffff);
                    }
                    for (j, k) in [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30]
                        .iter()
                        .enumerate()
                    {
                        lfn[(n - 1) * 13 + j] = word(e, *k);
                    }
                    continue;
                }
                let name = if lfn[0] != 0xffff {
                    let end = lfn
                        .iter()
                        .position(|x| *x == 0 || *x == 0xffff)
                        .unwrap_or(260);
                    String::from_utf16_lossy(&lfn[..end])
                } else {
                    let base = String::from_utf8_lossy(&e[..8]);
                    let ext = String::from_utf8_lossy(&e[8..11]);
                    format!("{}.{}", base.trim_end(), ext.trim_end())
                        .trim_end_matches('.')
                        .into()
                };
                lfn.fill(0xffff);
                let first = (word(e, 20) as u32) << 16 | word(e, 26) as u32;
                let len = long(e, 28);
                if e[11] & 16 != 0 {
                    if prefix == "/" && name.eq_ignore_ascii_case("iso") {
                        self.scan(first, "/ISO/")?;
                    }
                } else if prefix == "/" && name.eq_ignore_ascii_case("asarus.json") && len <= 16384
                {
                    let mut bytes = vec![0; len as usize];
                    self.read(first, 0, &mut bytes)?;
                    self.config = Config::parse(&bytes).unwrap_or_default();
                } else if prefix == "/" && name.eq_ignore_ascii_case("asarus.xf") {
                    self.split = true;
                } else if prefix == "/" && name.eq_ignore_ascii_case("bootmgr") {
                    self.files
                        .push((Iso::new("Windows Setup".into(), len.into()), first));
                } else if name.to_ascii_lowercase().ends_with(".iso") && self.files.len() < 512 {
                    self.files
                        .push((Iso::new(format!("{prefix}{name}"), len.into()), first));
                }
            }
            c = self.next(c)?;
            if c >= 0x0fff_fff8 {
                return Some(());
            }
        }
        None
    }
}
