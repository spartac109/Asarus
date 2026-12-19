//! Read-only exFAT for the data partition. All device addresses are relative
//! 512-byte sectors. Only the selected kernel/initrd are loaded into RAM.
use crate::{Iso, config::Config};
use alloc::{format, string::String, vec, vec::Vec};

fn dword(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
fn quad(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}

pub fn set_checksum(bytes: &[u8]) -> u16 {
    bytes
        .iter()
        .enumerate()
        .filter(|(i, _)| !matches!(i, 2 | 3))
        .fold(0u16, |s, (_, b)| s.rotate_right(1).wrapping_add(*b as u16))
}

pub fn boot_checksum(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .enumerate()
        .filter(|(i, _)| !matches!(i, 106 | 107 | 112))
        .fold(0u32, |s, (_, b)| s.rotate_right(1).wrapping_add(*b as u32))
}

#[derive(Clone, Copy)]
pub struct File {
    first: u32,
    linear: bool,
    len: u64,
    valid: u64,
}

#[derive(Default)]
pub struct Catalog {
    pub files: Vec<(Iso, File)>,
    pub config: Option<Config>,
}

pub struct Volume<F> {
    read: F,
    fat: u64,
    heap: u64,
    count: u32,
    spc: u64,
    root: u32,
    pub serial: u32,
    cache: [u8; 512],
    cached: u64,
}

impl<F: FnMut(u64, &mut [u8]) -> bool> Volume<F> {
    pub fn open(mut read: F, capacity: u64) -> Option<Self> {
        let mut b = vec![0u8; 12 * 512];
        if capacity < 24
            || !read(0, &mut b)
            || &b[3..11] != b"EXFAT   "
            || b[510..512] != [85, 170]
            || b[108] != 9
            || b[109] > 16
            || b[110] != 1
            || b[105] != 1
        {
            return None;
        }
        let sum = boot_checksum(&b[..11 * 512]).to_le_bytes();
        if !b[11 * 512..].chunks_exact(4).all(|v| v == sum) {
            return None;
        }
        let size = quad(&b, 72);
        let fat = dword(&b, 80) as u64;
        let fat_len = dword(&b, 84) as u64;
        let heap = dword(&b, 88) as u64;
        let count = dword(&b, 92);
        let spc = 1u64 << b[109];
        let root = dword(&b, 96);
        if size > capacity
            || fat < 24
            || fat + fat_len > heap
            || fat_len * 128 < count as u64 + 2
            || count > 0xfffffff5
            || heap + count as u64 * spc > size
            || !(2..count + 2).contains(&root)
        {
            return None;
        }
        Some(Self {
            read,
            fat,
            heap,
            count,
            spc,
            root,
            serial: dword(&b, 100),
            cache: [0; 512],
            cached: 0,
        })
    }
    fn sector(&self, c: u32) -> Option<u64> {
        (2..self.count + 2)
            .contains(&c)
            .then(|| self.heap + (c - 2) as u64 * self.spc)
    }
    fn next(&mut self, c: u32) -> Option<u32> {
        self.sector(c)?;
        let lba = self.fat + (c / 128) as u64;
        if lba != self.cached {
            self.cached = 0;
            if !(self.read)(lba, &mut self.cache) {
                return None;
            }
            self.cached = lba;
        }
        Some(dword(&self.cache, (c % 128) as usize * 4))
    }
    // The caller may request an unaligned tail. Never read beyond the
    // partition or expose bytes past ValidDataLength.
    pub fn read_file(&mut self, f: File, offset: u64, out: &mut [u8]) -> Option<()> {
        if offset.checked_add(out.len() as u64)? > f.len {
            return None;
        }
        let n = f.valid.saturating_sub(offset).min(out.len() as u64) as usize;
        out[n..].fill(0);
        if n == 0 {
            return Some(());
        }
        let mut dst = &mut out[..n];
        let bytes = self.spc * 512;
        let skip = offset / bytes;
        let mut within = offset % bytes;
        let mut c = f.first;
        if f.linear {
            c = c.checked_add(u32::try_from(skip).ok()?)?;
        } else {
            for _ in 0..skip {
                c = self.next(c)?;
            }
        }
        while !dst.is_empty() {
            let sector = self.sector(c)? + within / 512;
            let start = (within % 512) as usize;
            let available = (bytes - within) as usize;
            let n = available.min(dst.len());
            let take = if start == 0 && n >= 512 {
                n / 512 * 512
            } else {
                (512 - start).min(n)
            };
            let (part, rest) = dst.split_at_mut(take);
            if take % 512 == 0 {
                if !(self.read)(sector, part) {
                    return None;
                }
            } else {
                let mut block = [0; 512];
                if !(self.read)(sector, &mut block) {
                    return None;
                }
                part.copy_from_slice(&block[start..start + take]);
            }
            dst = rest;
            within += take as u64;
            if within == bytes && !dst.is_empty() {
                c = if f.linear {
                    c.checked_add(1)?
                } else {
                    self.next(c)?
                };
                within = 0;
            }
        }
        Some(())
    }

    pub fn catalog(&mut self) -> Option<Catalog> {
        let mut cat = Catalog::default();
        let sub = self.scan(None, "/", &mut cat)?;
        if let Some((folder, name)) = sub {
            self.scan(Some(folder), &format!("/{name}/"), &mut cat)?;
        }
        cat.files.sort_unstable_by(|a, b| a.0.name.cmp(&b.0.name));
        Some(cat)
    }

    fn scan(
        &mut self,
        dir: Option<File>,
        prefix: &str,
        cat: &mut Catalog,
    ) -> Option<Option<(File, String)>> {
        let mut c = dir.map_or(self.root, |d| d.first);
        let mut remaining = dir.map_or(self.count as u64 * self.spc, |d| d.valid / 512);
        let mut sub = None;
        let mut sector = [0; 512];
        let mut set = Vec::with_capacity(19 * 32);
        let mut needed = 0;
        // Bound directory traversal even when a damaged FAT contains a loop.
        for i in 0..remaining.min(16384) {
            if i != 0 && i % self.spc == 0 {
                c = if dir.is_some_and(|d| d.linear) {
                    c.checked_add(1)?
                } else {
                    self.next(c)?
                };
                if c == u32::MAX {
                    return Some(sub);
                }
            }
            let lba = self.sector(c)? + i % self.spc;
            if !(self.read)(lba, &mut sector) {
                return None;
            }
            remaining -= 1;
            for e in sector.chunks_exact(32) {
                if e[0] == 0 {
                    return Some(sub);
                }
                if needed == 0 {
                    if e[0] == 0x85 && (2..=18).contains(&e[1]) {
                        set.clear();
                        set.extend_from_slice(e);
                        needed = e[1];
                    }
                    continue;
                }
                set.extend_from_slice(e);
                needed -= 1;
                if needed != 0 || set[32] != 0xc0 || set_checksum(&set).to_le_bytes() != set[2..4] {
                    continue;
                }
                let len = set[35] as usize;
                if len == 0 || 64 + len.div_ceil(15) * 32 > set.len() {
                    continue;
                }
                let mut units = [0u16; 255];
                for (j, slot) in units[..len].iter_mut().enumerate() {
                    let base = 64 + j / 15 * 32;
                    if set[base] != 0xc1 {
                        return None;
                    }
                    let pos = base + 2 + j % 15 * 2;
                    *slot = u16::from_le_bytes([set[pos], set[pos + 1]]);
                }
                let Ok(name) = String::from_utf16(&units[..len]) else {
                    continue;
                };
                if name.contains(['/', '\\', '\0']) {
                    continue;
                }
                let f = File {
                    first: dword(&set, 52),
                    linear: set[33] & 2 != 0,
                    len: quad(&set, 56),
                    valid: quad(&set, 40),
                };
                let clusters = f.len.div_ceil(self.spc * 512);
                if f.valid > f.len
                    || clusters > self.count as u64
                    || self.sector(f.first).is_none()
                    || (f.linear && f.first as u64 + clusters > self.count as u64 + 2)
                {
                    continue;
                }
                if set[4] & 16 != 0 {
                    if dir.is_none() && name.eq_ignore_ascii_case("ISO") {
                        sub = Some((f, name));
                    }
                } else if dir.is_none()
                    && name.eq_ignore_ascii_case("asarus.json")
                    && f.len <= 16384
                {
                    let mut data = vec![0; f.len as usize];
                    self.read_file(f, 0, &mut data)?;
                    cat.config = Config::parse(&data);
                } else if name.to_ascii_lowercase().ends_with(".iso") && cat.files.len() < 512 {
                    cat.files
                        .push((Iso::new(format!("{prefix}{name}"), f.len), f));
                }
            }
        }
        (remaining == 0).then_some(sub)
    }
}

#[test]
fn seek_beyond_eight_gib_and_clear_uninitialized_tail() {
    let offset = (9u64 << 30) + 510;
    let file = File {
        first: 2,
        linear: true,
        len: offset + 8,
        valid: offset + 6,
    };
    let mut v = Volume {
        read: |sector: u64, out: &mut [u8]| {
            assert!(sector >= 4096 + (9 << 21));
            out.fill((sector % 256) as u8 + 1);
            true
        },
        fat: 2048,
        heap: 4096,
        count: 100_000,
        spc: 256,
        root: 2,
        serial: 1,
        cache: [0; 512],
        cached: 0,
    };
    let mut buf = [99; 8];
    v.read_file(file, offset, &mut buf).unwrap();
    assert_eq!(buf, [1, 1, 2, 2, 2, 2, 0, 0]);
    assert!(v.read_file(file, offset + 1, &mut buf).is_none());
}
