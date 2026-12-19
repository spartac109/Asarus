//! Build in a regular temporary file, including for a subsequent USB write.
use asarus_common::config::Filesystem;
use fatfs::{FatType, FileSystem, FormatVolumeOptions, FsOptions};
use std::{
    fs,
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};

const SECTOR: usize = 512;
const START: usize = 2048;

const EFI_PATH: &str = "EFI/BOOT/BOOTX64.EFI";

fn verify_efi(efi: &[u8]) -> io::Result<()> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Expected x64 EFI application");
    if !efi.starts_with(b"MZ") {
        return Err(invalid());
    }
    let offset =
        u32::from_le_bytes(efi.get(60..64).ok_or_else(invalid)?.try_into().unwrap()) as usize;
    let pe = efi.get(offset..).ok_or_else(invalid)?;
    if !pe.starts_with(b"PE\0\0\x64\x86")
        || pe.get(24..26) != Some(&[11, 2])
        || pe.get(92..94) != Some(&[10, 0])
    {
        return Err(invalid());
    }
    Ok(())
}

fn gpt(file: &mut fs::File, boot_end: u64, end: u64) -> io::Result<Vec<u8>> {
    let mut backup = vec![0; 33 * 512];
    let last = end + 32;
    let mut mbr = [0u8; 512];
    mbr[446..454].copy_from_slice(&[0, 0, 2, 0, 0xee, 255, 255, 255]);
    mbr[454] = 1;
    mbr[458..462].copy_from_slice(&(last as u32).to_le_bytes());
    mbr[510..512].copy_from_slice(&[85, 170]);
    file.write_all(&mbr)?;
    let mut entries = [0u8; 16384];
    // EFI System Partition GUID in on-disk byte order.
    entries[..16].copy_from_slice(&[
        0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b,
    ]);
    let mut id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos()
        .to_le_bytes();
    id[7] = (id[7] & 15) | 64;
    id[8] = (id[8] & 63) | 128;
    entries[16..32].copy_from_slice(&id);
    id[0] ^= 1;
    entries[32..40].copy_from_slice(&(START as u64).to_le_bytes());
    entries[40..48].copy_from_slice(&(boot_end - 1).to_le_bytes());
    entries[56..62].copy_from_slice(b"E\0F\0I\0");
    if boot_end != end {
        let data = &mut entries[128..256];
        data[..16].copy_from_slice(&[
            0xa2, 0xa0, 0xd0, 0xeb, 0xe5, 0xb9, 0x33, 0x44, 0x87, 0xc0, 0x68, 0xb6, 0xb7, 0x26,
            0x99, 0xc7,
        ]);
        data[16..32].copy_from_slice(&id);
        data[16] ^= 2;
        data[32..40].copy_from_slice(&boot_end.to_le_bytes());
        data[40..48].copy_from_slice(&(end - 1).to_le_bytes());
        data[56..68].copy_from_slice(b"A\0S\0A\0R\0U\0S\0");
    }
    for (here, other, table) in [(1u64, last, 2u64), (last, 1, end)] {
        let mut hdr = [0u8; 512];
        hdr[..8].copy_from_slice(b"EFI PART");
        hdr[10] = 1;
        hdr[12] = 92;
        for (i, val) in [
            (24, here),
            (32, other),
            (40, 34),
            (48, end - 1),
            (72, table),
        ] {
            hdr[i..i + 8].copy_from_slice(&val.to_le_bytes());
        }
        hdr[56..72].copy_from_slice(&id);
        hdr[80] = 128;
        hdr[84] = 128;
        hdr[88..92].copy_from_slice(&crc32fast::hash(&entries).to_le_bytes());
        let hash = crc32fast::hash(&hdr[..92]);
        hdr[16..20].copy_from_slice(&hash.to_le_bytes());
        if here == last {
            backup[..16384].copy_from_slice(&entries);
            backup[16384..].copy_from_slice(&hdr);
            continue;
        }
        file.seek(SeekFrom::Start(here * 512))?;
        file.write_all(&hdr)?;
        file.seek(SeekFrom::Start(table * 512))?;
        file.write_all(&entries)?;
    }
    Ok(backup)
}

fn windows_files(
    dir: &Path,
    base: &Path,
    files: &mut Vec<(String, std::path::PathBuf)>,
) -> io::Result<u64> {
    let mut total = 0;
    for e in fs::read_dir(dir)? {
        let e = e?;
        let p = e.path();
        let t = e.file_type()?;
        if t.is_dir() {
            total += windows_files(&p, base, files)?;
        } else if t.is_file() {
            let n = e.metadata()?.len();
            if n > u32::MAX as u64 {
                return Err(io::Error::other("FAT32 file exceeds 4 GiB"));
            }
            let mut name = p
                .strip_prefix(base)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if name.eq_ignore_ascii_case("efi/boot/bootx64.efi") {
                name = "EFI/BOOT/WINX64.EFI".into();
            }
            files.push((name, p));
            total += n;
        } else {
            return Err(io::Error::other("Unsupported directory entry"));
        }
    }
    Ok(total)
}
/// Only these two ranges need writing for a quick format. The backup GPT
/// belongs at the end of the *target*, even for a compact staging file.
pub struct Layout {
    pub prefix: u64,
    pub bytes: u64,
    pub backup: Vec<u8>,
}

pub fn build(
    dir: &Path,
    disk: &mut fs::File,
    efi: &[u8],
    isos: &[std::path::PathBuf],
    cfg: &[u8],
    gpt_mode: bool,
    capacity: Option<u64>,
    format: &asarus_common::config::Format,
    windows: Option<&Path>,
) -> io::Result<Layout> {
    verify_efi(efi)?;
    if !asarus_common::config::Format::valid_label(&format.label)
        || !asarus_common::config::Format::valid_cluster(format.cluster_size)
        || cfg.len() > 16384
        || cfg.is_empty()
    {
        return Err(io::Error::other("Invalid volume settings"));
    }
    if disk.metadata()?.len() != 0 || !disk.metadata()?.is_file() {
        return Err(io::Error::other("Expected empty staging file"));
    }
    let split = format.filesystem == Filesystem::Exfat;
    if split && windows.is_some() {
        return Err(io::Error::other(
            "--windows requires the single FAT32 layout",
        ));
    }
    if isos.len() > 512 {
        return Err(io::Error::other("Maximum 512 ISO files"));
    }
    if split && format.cluster_size != 0 {
        return Err(io::Error::other("Use automatic cluster size for exFAT"));
    }
    let mut files = Vec::new();
    let mut size = 0u64;
    if let Some(src) = windows {
        size = windows_files(src, src, &mut files)?;
        for required in ["efi/boot/winx64.efi", "sources/boot.wim", "bootmgr"] {
            if !files
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(required))
            {
                return Err(io::Error::other("Incomplete Windows source"));
            }
        }
    }
    for p in isos {
        let m = p.metadata()?;
        if !m.is_file() || (!split && m.len() > u32::MAX as u64) {
            return Err(io::Error::other(
                "Expected regular ISO files. Use --exfat for files >= 4 GiB",
            ));
        }
        size = size
            .checked_add(m.len())
            .filter(|&n| n < 1u64 << 41)
            .ok_or_else(|| io::Error::other("ISO total exceeds 2 TiB"))?;
    }
    let minimum = if gpt_mode {
        256 * 2048u64
    } else {
        64 * 2048u64
    };
    let cluster_minimum = if format.cluster_size != 0 {
        // FAT32 needs at least 65525 clusters; keep metadata headroom too.
        68_000u64 * (format.cluster_size as u64 / 512) + 4096
    } else {
        0
    };
    let sectors = ((size + size / 40).div_ceil(1 << 20) + 16) * 2048;
    let sectors = if split {
        512 * 2048
    } else {
        sectors.max(minimum).max(cluster_minimum)
    };
    if sectors > 16_777_216 {
        return Err(io::Error::other(
            "Single FAT32 layout exceeds 8 GiB. Use --exfat",
        ));
    }
    let start = (START * SECTOR) as u64;
    let end = start + sectors * 512;
    let tail = if gpt_mode { 33 * 512 } else { 0 };
    let data_bytes = if split {
        (size + size / 100 + (isos.len() as u64) * 131072 + 64 * 1024 * 1024)
            .next_multiple_of(1 << 20)
    } else {
        0
    };
    let bytes = capacity.unwrap_or(end + data_bytes + tail);
    if bytes % 512 != 0
        || bytes / 512 > u32::MAX as u64
        || bytes < end + tail + if split { 32 << 20 } else { 0 }
        || (!split && capacity.is_some())
    {
        return Err(io::Error::other(
            "Invalid disk size (512-byte sectors, below 2 TiB, at least 545 MiB for exFAT)",
        ));
    }
    let last = (bytes - tail) / 512;
    disk.set_len(end)?;
    let backup = if gpt_mode {
        gpt(disk, end / 512, last)?
    } else {
        let mut prefix = vec![0; start as usize];
        for (name, start, end) in [
            ("mbr", 0, 440),
            ("bridge", 512, 9 * 512),
            ("bios", 9 * 512, 649 * 512),
        ] {
            let code = fs::read(dir.join(format!("{name}.bin")))?;
            if code.is_empty() || code.len() > end - start {
                return Err(io::Error::other("Invalid Legacy boot stage"));
            }
            prefix[start..start + code.len()].copy_from_slice(&code);
        }
        prefix[446..454].copy_from_slice(&[
            0x80,
            32,
            33,
            0,
            if windows.is_some() { 12 } else { 0xef },
            254,
            255,
            255,
        ]);
        prefix[454..458].copy_from_slice(&(START as u32).to_le_bytes());
        prefix[458..462].copy_from_slice(&(sectors as u32).to_le_bytes());
        prefix[510..512].copy_from_slice(&[0x55, 0xaa]);

        if split {
            prefix[462..470].copy_from_slice(&[0, 254, 255, 255, 7, 254, 255, 255]);
            prefix[470..474].copy_from_slice(&((end / 512) as u32).to_le_bytes());
            prefix[474..478].copy_from_slice(&((last - end / 512) as u32).to_le_bytes());
        }
        disk.rewind()?;
        disk.write_all(&prefix)?;
        Vec::new()
    };
    let mut partition = fscommon::StreamSlice::new(&mut *disk, start, end)?;
    let cluster = if format.cluster_size != 0 {
        format.cluster_size
    } else if split || windows.is_some() && sectors >= 1_048_576 {
        4096
    } else {
        512
    };
    fatfs::format_volume(
        &mut partition,
        FormatVolumeOptions::new()
            .fat_type(FatType::Fat32)
            .bytes_per_cluster(cluster)
            .volume_label(if split {
                *b"ASARUS_BOOT"
            } else {
                format.padded_label()
            }),
    )?;
    partition.seek(SeekFrom::Start(50))?;
    let mut b = [0; 2];
    partition.read_exact(&mut b)?;
    for sector in [0, u16::from_le_bytes(b) as u64] {
        partition.seek(SeekFrom::Start(sector * 512 + 28))?;
        partition.write_all(&(START as u32).to_le_bytes())?;
    }
    partition.rewind()?;
    let fs = FileSystem::new(fscommon::BufStream::new(partition), FsOptions::new())?;
    let manifest = serde_json::json!({"format":1,"version":env!("CARGO_PKG_VERSION")}).to_string();
    {
        let root = fs.root_dir();
        root.create_dir("EFI")?
            .create_dir("BOOT")?
            .create_file("BOOTX64.EFI")?
            .write_all(efi)?;
        root.create_dir("asarus")?
            .create_file("manifest.json")?
            .write_all(manifest.as_bytes())?;
        if split {
            root.create_file("ASARUS.XF")?.write_all(b"2")?;
        } else {
            root.create_file("asarus.json")?.write_all(cfg)?;
        }
        // Always reserve the boot log for the UEFI loader.
        root.create_file("ASARUS.LOG")?
            .write_all(&vec![0u8; 32768])?;
        for (name, source) in files {
            if let Some((dir, _)) = name.rsplit_once('/') {
                let mut path = String::new();
                for part in dir.split('/') {
                    if !path.is_empty() {
                        path.push('/');
                    }
                    path.push_str(part);
                    root.create_dir(&path)?;
                }
            }
            if root.open_file(&name).is_ok() {
                return Err(io::Error::other("Reserved or duplicate path"));
            }
            let mut dst = root.create_file(&name)?;
            let mut src = fs::File::open(source)?;
            io::copy(&mut src, &mut dst)?;
            dst.flush()?;
        }
        if !split {
            let iso = root.create_dir("ISO")?;
            for path in isos {
                let name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .filter(|s| s.to_ascii_lowercase().ends_with(".iso"))
                    .ok_or_else(|| io::Error::other("Expected *.iso"))?;
                if iso.open_file(name).is_ok() {
                    return Err(io::Error::other("Duplicate image name"));
                }
                let mut file = fs::File::open(path)?;
                io::copy(&mut file, &mut iso.create_file(name)?)?;
            }
        }
    }
    fs.unmount()?;
    let fs = FileSystem::new(
        fscommon::StreamSlice::new(&mut *disk, start, end)?,
        FsOptions::new(),
    )?;
    let mut copy = Vec::new();
    fs.root_dir().open_file(EFI_PATH)?.read_to_end(&mut copy)?;
    if efi != copy || fs.fat_type() != FatType::Fat32 {
        return Err(io::Error::other("FAT32 readback failed"));
    }
    fs.root_dir()
        .open_file(if split { "ASARUS.XF" } else { "asarus.json" })?;
    fs.unmount()?;

    let prefix = if split {
        let sectors = last - end / 512;
        let prefix =
            crate::exfat_format::format(disk, end / 512, sectors, &format.label, cfg, isos)?;
        let mut volume = asarus_common::exfat::Volume::open(
            |lba, out| {
                disk.seek(SeekFrom::Start(end + lba * 512))
                    .and_then(|_| disk.read_exact(out))
                    .is_ok()
            },
            sectors,
        )
        .ok_or_else(|| io::Error::other("exFAT boot record verification failed"))?;
        if !volume
            .catalog()
            .is_some_and(|cat| cat.files.len() == isos.len() && cat.config.is_some())
        {
            return Err(io::Error::other("exFAT catalog verification failed"));
        }
        prefix
    } else {
        end
    };
    Ok(Layout {
        prefix,
        bytes,
        backup,
    })
}
#[test]
fn reject_non_efi_files() {
    assert!(verify_efi(b"MZ").is_err());
    assert!(verify_efi(&[0; 512]).is_err());
}

#[test]
fn gpt_has_matching_backup_and_separate_data_partition() {
    let mut f = tempfile::tempfile().unwrap();
    let boot_end = 513 * 2048;
    let end = 128 * 1024 * 2048 - 33;
    let tail = gpt(&mut f, boot_end, end).unwrap();
    let mut primary = [0; 34 * 512];
    f.rewind().unwrap();
    f.read_exact(&mut primary).unwrap();
    assert_eq!(primary[1024..], tail[..16384]);
    let entries = &tail[..16384];
    for (at, value) in [
        (32, 2048),
        (40, boot_end - 1),
        (160, boot_end),
        (168, end - 1),
    ] {
        assert_eq!(entries[at..at + 8], value.to_le_bytes());
    }
    for header in [&primary[512..1024], &tail[16384..]] {
        let mut h = header[..92].to_vec();
        h[16..20].fill(0);
        assert_eq!(header[16..20], crc32fast::hash(&h).to_le_bytes());
        assert_eq!(header[88..92], crc32fast::hash(entries).to_le_bytes());
    }
}
