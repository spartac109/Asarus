//! Build an isolated raw test disk for BIOS or UEFI. Never open a block device.
use asarus_common::config::{Config, Scheme, TargetSystem};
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

fn gpt(file: &mut fs::File, end: u64) -> io::Result<()> {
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
    entries[40..48].copy_from_slice(&(end - 1).to_le_bytes());
    entries[56..62].copy_from_slice(b"E\0F\0I\0");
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
        file.seek(SeekFrom::Start(here * 512))?;
        file.write_all(&hdr)?;
        file.seek(SeekFrom::Start(table * 512))?;
        file.write_all(&entries)?;
    }
    Ok(())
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
fn build(
    dir: &Path,
    disk: &mut fs::File,
    efi: &[u8],
    isos: &[std::path::PathBuf],
    cfg: &[u8],
    gpt_mode: bool,
    trace: bool,
    format: &asarus_common::config::Format,
    windows: Option<&Path>,
) -> io::Result<()> {
    verify_efi(efi)?;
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
        if !m.is_file() || m.len() > u32::MAX as u64 {
            return Err(io::Error::other(
                "Expected regular ISO files smaller than 4 GiB",
            ));
        }
        size += m.len();
    }
    let minimum = if gpt_mode { 256 * 2048u64 } else { 64 * 2048u64 };
    let cluster_minimum = if format.cluster_size != 0 {
        // FAT32 needs at least 65525 clusters; keep metadata headroom too.
        68_000u64 * (format.cluster_size as u64 / 512) + 4096
    } else {
        0
    };
    let sectors = ((size + size / 40).div_ceil(1 << 20) + 16) * 2048;
    let sectors = sectors.max(minimum).max(cluster_minimum);
    if sectors > 16_777_216 || isos.len() > 512 {
        return Err(io::Error::other(
            "Maximum disk size 8 GiB, 512 ISOs, or cluster size too large",
        ));
    }
    let start = (START * SECTOR) as u64;
    let end = start + sectors * 512;
    disk.set_len(end + if gpt_mode { 33 * 512 } else { 0 })?;
    if gpt_mode {
        gpt(disk, end / 512)?;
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

        disk.write_all(&prefix)?;
    }
    let mut partition = fscommon::StreamSlice::new(&mut *disk, start, end)?;
    let cluster = if format.cluster_size != 0 {
        format.cluster_size
    } else if windows.is_some() && sectors >= 1_048_576 {
        4096
    } else {
        512
    };
    fatfs::format_volume(
        &mut partition,
        FormatVolumeOptions::new()
            .fat_type(FatType::Fat32)
            .bytes_per_cluster(cluster)
            .volume_label(format.padded_label()),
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
        root.create_file("asarus.json")?.write_all(cfg)?;
        // Always reserve the boot log for the UEFI loader.
        let _ = trace;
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
    fs.root_dir().open_file("asarus.json")?;
    fs.unmount()?;

    Ok(())
}

fn main() -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let base = exe.parent().unwrap();
    let package = base.join("BOOTX64.EFI").is_file();
    let dir = if package { base } else { Path::new("target") };
    let efi = fs::read(dir.join(if package {
        "BOOTX64.EFI"
    } else {
        "x86_64-unknown-uefi/release/asarus-boot.efi"
    }))?;
    let mut gpt_arg: Option<bool> = None;
    let mut trace_arg: Option<bool> = None;
    let mut label_override: Option<String> = None;
    let mut cluster_override: Option<u32> = None;
    let mut target_override: Option<TargetSystem> = None;
    let mut windows = None;
    let mut config = if package {
        base.join("asarus.json")
    } else {
        "asarus.json".into()
    };
    let mut isos = Vec::new();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--windows" {
            windows =
                Some(std::path::PathBuf::from(args.next().ok_or_else(|| {
                    io::Error::other("Missing extracted Windows folder")
                })?));
        } else if arg == "--gpt" {
            gpt_arg = Some(true);
        } else if arg == "--mbr" {
            gpt_arg = Some(false);
        } else if arg == "--trace" {
            trace_arg = Some(true);
        } else if arg == "--label" {
            let value = args
                .next()
                .ok_or_else(|| io::Error::other("Missing volume label"))?
                .to_string_lossy()
                .to_ascii_uppercase();
            if !asarus_common::config::Format::valid_label(&value) {
                return Err(io::Error::other(
                    "Volume label must be 1..=11 uppercase ASCII letters, digits, space or _",
                ));
            }
            label_override = Some(value);
        } else if arg == "--cluster-size" {
            let value = args
                .next()
                .ok_or_else(|| io::Error::other("Missing cluster size"))?
                .to_string_lossy()
                .parse::<u32>()
                .map_err(|_| io::Error::other("Invalid cluster size"))?;
            if !asarus_common::config::Format::valid_cluster(value) {
                return Err(io::Error::other(
                    "Supported cluster sizes: 512, 4096, 32768 bytes",
                ));
            }
            cluster_override = Some(value);
        } else if arg == "--target" {
            let value = args
                .next()
                .ok_or_else(|| io::Error::other("Missing target system"))?
                .to_string_lossy()
                .into_owned();
            target_override = Some(match value.as_str() {
                "bios" => TargetSystem::Bios,
                "uefi" => TargetSystem::Uefi,
                "both" => TargetSystem::Both,
                "intel_mac" | "mac" => TargetSystem::IntelMac,
                _ => return Err(io::Error::other("Target: bios, uefi, both or intel_mac")),
            });
        } else if arg == "--config" {
            config = args
                .next()
                .ok_or_else(|| io::Error::other("Missing config path"))?
                .into();
        } else {
            isos.push(arg.into());
        }
    }
    let unpacked;
    if let Some(src) = windows.as_ref().filter(|p| p.is_file()) {
        let path = src.canonicalize()?;
        if !path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("iso"))
        {
            return Err(io::Error::other(
                "Expected a Windows .iso file or extracted directory",
            ));
        }
        unpacked = tempfile::tempdir_in(dir)?;
        let exe = std::env::var_os("ASARUS_7Z").unwrap_or_else(|| "7z".into());
        let status = std::process::Command::new(exe)
            .current_dir(unpacked.path())
            .args(["x", "-tUdf", "-y", "-bso0", "--"])
            .arg(path)
            .status()
            .map_err(|e| {
                io::Error::other(format!(
                    "7z required for Windows ISO, or specify an extracted directory: {e}"
                ))
            })?;
        if !status.success() {
            return Err(io::Error::other("Windows ISO extraction failed"));
        }
        windows = Some(unpacked.path().to_owned());
    }
    let cfg_bytes = fs::read(config)?;
    let mut cfg = Config::parse(&cfg_bytes)
        .ok_or_else(|| io::Error::other("Invalid asarus.json"))?;
    if let Some(gpt) = gpt_arg {
        cfg.format.scheme = if gpt { Scheme::Gpt } else { Scheme::Mbr };
    }
    if let Some(target) = target_override {
        cfg.format.target = target;
    }
    if let Some(label) = label_override {
        cfg.format.label = label;
    }
    if let Some(cluster) = cluster_override {
        cfg.format.cluster_size = cluster;
    }
    if !cfg.format.compatible() {
        return Err(io::Error::other(
            "Incompatible scheme and target: BIOS requires MBR, Intel Mac requires GPT",
        ));
    }
    let gpt_mode = cfg.format.scheme == Scheme::Gpt
        || matches!(cfg.format.target, TargetSystem::IntelMac);
    let trace = trace_arg.unwrap_or(matches!(
        cfg.format.target,
        TargetSystem::IntelMac
    ));
    let trace_efi = trace
        .then(|| {
            fs::read(dir.join(if package {
                "ASARUS-TRACE.EFI"
            } else {
                "asarus-boot-trace.efi"
            }))
            .map_err(|e| io::Error::other(format!("Trace EFI loader unavailable: {e}")))
        })
        .transpose()?;
    let effective_efi = trace_efi.as_deref().unwrap_or(&efi);
    let format = cfg.format.clone();
    let cfg = serde_json::to_vec_pretty(&cfg).map_err(io::Error::other)?;
    let dest = dir.join(if windows.is_some() && !gpt_mode {
        "asarus-windows.img"
    } else if gpt_mode {
        "asarus-gpt.img"
    } else {
        "asarus-preview.img"
    });
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    build(
        dir,
        tmp.as_file_mut(),
        effective_efi,
        &isos,
        &cfg,
        gpt_mode,
        trace,
        &format,
        windows.as_deref(),
    )?;
    tmp.as_file().sync_all()?;
    if package {
        tmp.persist_noclobber(&dest)?;
    } else {
        tmp.persist(&dest)?;
    }
    println!(
        "{}: FAT32, {EFI_PATH}, {} ISO, label {}, cluster {}",
        dest.display(),
        isos.len(),
        format.label,
        if format.cluster_size == 0 {
            "auto".into()
        } else {
            format.cluster_size.to_string()
        }
    );
    Ok(())
}
#[test]
fn reject_non_efi_files() {
    assert!(verify_efi(b"MZ").is_err());
    assert!(verify_efi(&[0; 512]).is_err());
}
