//! Construct a new exFAT partition on a blank image. Write the filesystem
//! metadata first, then stream the ISO files without buffering them in RAM.
use asarus_common::exfat::{boot_checksum, set_checksum};
use std::{
    collections::HashSet,
    fs::File,
    io::{self, Seek, SeekFrom, Write},
    path::PathBuf,
};

const CLUSTER: u64 = 128 * 1024;
const SPC: u64 = CLUSTER / 512;
const FAT: u64 = 2048;
fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
fn put64(b: &mut [u8], at: usize, v: u64) {
    b[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

fn upper(unit: u16) -> u16 {
    if let Some(c) = char::from_u32(unit as u32) {
        let mut chars = c.to_uppercase();
        if let (Some(one), None) = (chars.next(), chars.next())
            && one.len_utf16() == 1
        {
            return one as u16;
        }
    }
    unit
}

fn entry(name: &[u16], first: u32, len: u64, dir: bool) -> Vec<u8> {
    let names = name.len().div_ceil(15);
    let mut e = vec![0; 32 * (2 + names)];
    e[0] = 0x85;
    e[1] = 1 + names as u8;
    e[4] = if dir { 16 } else { 32 };
    for offset in [8, 12, 16] {
        put32(&mut e, offset, 0x00210000);
    }
    e[32] = 0xc0;
    e[33] = 3; // AllocationPossible | NoFatChain
    e[35] = name.len() as u8;
    let hash = name
        .iter()
        .flat_map(|&c| upper(c).to_le_bytes())
        .fold(0u16, |s, b| s.rotate_right(1).wrapping_add(b as u16));
    e[36..38].copy_from_slice(&hash.to_le_bytes());
    put64(&mut e, 40, len);
    put32(&mut e, 52, first);
    put64(&mut e, 56, len);
    for (chunk, row) in name.chunks(15).zip(e[64..].chunks_exact_mut(32)) {
        row[0] = 0xc1;
        // Filename entries have no allocation. Only the stream owns clusters.
        for (unit, dst) in chunk.iter().zip(row[2..].chunks_exact_mut(2)) {
            dst.copy_from_slice(&unit.to_le_bytes());
        }
    }
    let sum = set_checksum(&e);
    e[2..4].copy_from_slice(&sum.to_le_bytes());
    e
}

pub fn format(
    disk: &mut File,
    base: u64,
    sectors: u64,
    label: &str,
    cfg: &[u8],
    paths: &[PathBuf],
) -> io::Result<u64> {
    let fat_len = (sectors / SPC + 2).div_ceil(128).next_multiple_of(2048);
    let heap = FAT + fat_len;
    let count = (sectors - heap) / SPC;
    let bitmap_len = count.div_ceil(8);
    let bitmap_clusters = bitmap_len.div_ceil(CLUSTER) as u32;
    let table_cluster = 2 + bitmap_clusters;
    let root = table_cluster + 1;
    let config = root + 1;
    let folder = config + 1;
    let offset = |c: u32| (base + heap) * 512 + (c as u64 - 2) * CLUSTER;
    let mut names = HashSet::new();
    let mut files = Vec::new();
    let mut dir_size = 32u64;
    for path in paths {
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| io::Error::other("Invalid ISO name"))?;
        let units: Vec<_> = name.encode_utf16().collect();
        if !name.to_ascii_lowercase().ends_with(".iso")
            || units.len() > 255
            || name.chars().any(|c| c < ' ' || r#""*/:<>?\|"#.contains(c))
            || !names.insert(units.iter().copied().map(upper).collect::<Vec<_>>())
        {
            return Err(io::Error::other("Invalid or duplicate ISO name"));
        }
        let len = path.metadata()?.len();
        if len == 0 {
            return Err(io::Error::other("Empty ISO"));
        }
        dir_size += 32 * (2 + units.len().div_ceil(15)) as u64;
        files.push((units, len));
    }
    let dir_size = dir_size.next_multiple_of(CLUSTER);
    let mut dir = Vec::new();
    let mut next = folder + (dir_size / CLUSTER) as u32;
    let mut starts = Vec::new();
    for (name, len) in &files {
        let n = len.div_ceil(CLUSTER);
        if next as u64 + n > count + 2 {
            return Err(io::Error::other("Not enough space for ISO files"));
        }
        dir.extend(entry(name, next, *len, false));
        starts.push(next);
        next += n as u32;
    }
    dir.resize(dir_size as usize, 0);
    let used = next - 2;
    if used as u64 > count {
        return Err(io::Error::other("No space for exFAT metadata"));
    }
    let mut boot = vec![0; 12 * 512];
    boot[..11].copy_from_slice(b"\xeb\x76\x90EXFAT   ");
    put64(&mut boot, 64, base);
    put64(&mut boot, 72, sectors);
    put32(&mut boot, 80, FAT as u32);
    put32(&mut boot, 84, fat_len as u32);
    put32(&mut boot, 88, heap as u32);
    put32(&mut boot, 92, count as u32);
    put32(&mut boot, 96, root);
    let serial = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos() as u32;
    put32(&mut boot, 100, serial);
    boot[105] = 1;
    boot[108..113].copy_from_slice(&[9, 8, 1, 0x80, (used as u64 * 100 / count) as u8]);
    for sector in 0..=8 {
        boot[sector * 512 + 510..sector * 512 + 512].copy_from_slice(&[85, 170]);
    }
    let checksum = boot_checksum(&boot[..11 * 512]);
    for word in boot[11 * 512..].chunks_exact_mut(4) {
        word.copy_from_slice(&checksum.to_le_bytes());
    }
    disk.seek(SeekFrom::Start(base * 512))?;
    disk.write_all(&boot)?;
    disk.write_all(&boot)?;

    let mut fat = vec![0; (root as usize + 1) * 4];
    put32(&mut fat, 0, 0xfffffff8);
    put32(&mut fat, 4, u32::MAX);
    for c in 2..=root {
        put32(
            &mut fat,
            c as usize * 4,
            if c + 1 < table_cluster {
                c + 1
            } else {
                u32::MAX
            },
        );
    }
    disk.seek(SeekFrom::Start((base + FAT) * 512))?;
    disk.write_all(&fat)?;
    let mut bitmap = vec![0; bitmap_len as usize];
    bitmap[..used as usize / 8].fill(255);
    if used % 8 != 0 {
        bitmap[used as usize / 8] = (1 << (used % 8)) - 1;
    }
    disk.seek(SeekFrom::Start(offset(2)))?;
    disk.write_all(&bitmap)?;
    let table: Vec<_> = (0..=u16::MAX)
        .flat_map(|c| upper(c).to_le_bytes())
        .collect();
    let sum = table
        .iter()
        .fold(0u32, |s, b| s.rotate_right(1).wrapping_add(*b as u32));
    disk.seek(SeekFrom::Start(offset(table_cluster)))?;
    disk.write_all(&table)?;
    let mut entries = vec![0; 96];
    entries[0] = 0x83;
    entries[1] = label.len() as u8;
    for (i, b) in label.bytes().enumerate() {
        entries[2 + i * 2] = b;
    }
    entries[32] = 0x81;
    put32(&mut entries, 52, 2);
    put64(&mut entries, 56, bitmap_len);
    entries[64] = 0x82;
    put32(&mut entries, 68, sum);
    put32(&mut entries, 84, table_cluster);
    put64(&mut entries, 88, table.len() as u64);
    entries.extend(entry(
        &"ISO".encode_utf16().collect::<Vec<_>>(),
        folder,
        dir_size,
        true,
    ));
    entries.extend(entry(
        &"asarus.json".encode_utf16().collect::<Vec<_>>(),
        config,
        cfg.len() as u64,
        false,
    ));
    disk.seek(SeekFrom::Start(offset(root)))?;
    disk.write_all(&entries)?;
    disk.seek(SeekFrom::Start(offset(config)))?;
    disk.write_all(cfg)?;
    disk.seek(SeekFrom::Start(offset(folder)))?;
    disk.write_all(&dir)?;
    for ((path, first), (_, len)) in paths.iter().zip(starts).zip(files) {
        disk.seek(SeekFrom::Start(offset(first)))?;
        let mut src = std::io::BufReader::with_capacity(1 << 20, File::open(path)?);
        if io::copy(&mut src, disk)? != len {
            return Err(io::Error::other("ISO size changed"));
        }
    }
    Ok(offset(next))
}

#[cfg(test)]
mod tests {
    use super::*;
    use asarus_common::exfat::Volume;
    use std::io::Read;

    #[test]
    fn mount_and_read_fragmented_unicode_iso() {
        let temp = tempfile::tempdir().unwrap();
        let iso = temp.path().join("Тест Linux long name.iso");
        let mut payload = vec![19; CLUSTER as usize + 512];
        payload[CLUSTER as usize..].fill(77);
        std::fs::write(&iso, &payload).unwrap();
        let mut disk = tempfile::tempfile().unwrap();
        let sectors = 65536;
        let end = format(
            &mut disk,
            0,
            sectors,
            "ASARUS",
            br#"{"show_sizes":false}"#,
            &[iso],
        )
        .unwrap();
        let first_offset = end - 2 * CLUSTER;
        let mut read = |lba: u64, b: &mut [u8]| {
            disk.seek(SeekFrom::Start(lba * 512))
                .and_then(|_| disk.read_exact(b))
                .is_ok()
        };
        assert!(Volume::open(&mut read, sectors - 1).is_none());
        let mut v = Volume::open(&mut read, sectors).unwrap();
        let cat = v.catalog().unwrap();
        assert!(!cat.config.unwrap().show_sizes);
        assert_eq!(cat.files[0].0.name, "/ISO/Тест Linux long name.iso");
        let mut buf = [0; 32];
        v.read_file(cat.files[0].1, CLUSTER - 8, &mut buf).unwrap();
        assert_eq!(buf[..8], [19; 8]);
        assert_eq!(buf[8..], [77; 24]);
        assert!(v.read_file(cat.files[0].1, u64::MAX, &mut buf).is_none());

        // Move the second cluster, switch off NoFatChain, and recompute the
        // entry set checksum, as a host filesystem would after appending.
        let at = first_offset - CLUSTER;
        let mut set = [0; 128];
        disk.seek(SeekFrom::Start(at)).unwrap();
        disk.read_exact(&mut set).unwrap();
        assert_eq!((set[65], set[97]), (0, 0));
        let first = u32::from_le_bytes(set[52..56].try_into().unwrap());
        set[33] = 1;
        let sum = set_checksum(&set);
        set[2..4].copy_from_slice(&sum.to_le_bytes());
        disk.seek(SeekFrom::Start(at)).unwrap();
        disk.write_all(&set).unwrap();
        disk.seek(SeekFrom::Start(FAT * 512 + 4 * first as u64))
            .unwrap();
        disk.write_all(&(first + 2).to_le_bytes()).unwrap();
        disk.seek(SeekFrom::Start(end)).unwrap();
        disk.write_all(&[91; 512]).unwrap();
        let mut v = Volume::open(
            |lba, b| {
                disk.seek(SeekFrom::Start(lba * 512))
                    .and_then(|_| disk.read_exact(b))
                    .is_ok()
            },
            sectors,
        )
        .unwrap();
        let cat = v.catalog().unwrap();
        v.read_file(cat.files[0].1, CLUSTER - 8, &mut buf).unwrap();
        assert_eq!(buf[..8], [19; 8]);
        assert_eq!(buf[8..], [91; 24]);
    }
}
