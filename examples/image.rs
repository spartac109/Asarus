//! Build a disk image in a regular temporary file.
use asarus_common::config::{Config, Filesystem, Scheme, TargetSystem};
use std::{
    fs,
    io::{self, Seek, SeekFrom, Write},
    path::Path,
};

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
    let mut split = false;
    let mut capacity = None;
    let mut config = if package {
        base.join("asarus.json")
    } else {
        "asarus.json".into()
    };
    let mut isos = Vec::new();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--exfat" {
            split = true;
        } else if arg == "--size-mib" {
            capacity = Some(
                args.next()
                    .and_then(|v| v.to_str()?.parse::<u64>().ok()?.checked_mul(1 << 20))
                    .ok_or_else(|| io::Error::other("Expected size in MiB"))?,
            );
        } else if arg == "--windows" {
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
    if split && windows.is_some() {
        return Err(io::Error::other("--windows requires FAT32"));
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
    let mut cfg =
        Config::parse(&cfg_bytes).ok_or_else(|| io::Error::other("Invalid asarus.json"))?;
    if split
        || isos
            .iter()
            .any(|p: &std::path::PathBuf| p.metadata().is_ok_and(|m| m.len() > u32::MAX as u64))
    {
        cfg.format.filesystem = Filesystem::Exfat;
        cfg.format.cluster_size = 0;
    }
    let split = cfg.format.filesystem == Filesystem::Exfat;
    if capacity.is_some() && !split {
        return Err(io::Error::other("--size-mib requires --exfat"));
    }
    if split && windows.is_some() {
        return Err(io::Error::other("--windows requires FAT32"));
    }
    if let Some(gpt) = gpt_arg {
        cfg.format.scheme = if gpt { Scheme::Gpt } else { Scheme::Mbr };
    }
    if let Some(target) = target_override {
        cfg.format.target = target;
        if gpt_arg.is_none() {
            match target {
                TargetSystem::IntelMac => cfg.format.scheme = Scheme::Gpt,
                TargetSystem::Both | TargetSystem::Bios => cfg.format.scheme = Scheme::Mbr,
                TargetSystem::Uefi => (),
            }
        }
    }
    if let Some(label) = label_override {
        cfg.format.label = label;
    }
    if let Some(cluster) = cluster_override {
        cfg.format.cluster_size = cluster;
    }
    if cfg.format.scheme == Scheme::Gpt && cfg.format.target == TargetSystem::Both {
        if target_override == Some(TargetSystem::Both) {
            return Err(io::Error::other("Both requires MBR"));
        }
        cfg.format.target = TargetSystem::Uefi;
    }
    if !cfg.format.compatible() {
        return Err(io::Error::other(
            "Incompatible scheme and target: BIOS requires MBR, Intel Mac requires GPT",
        ));
    }
    let gpt_mode =
        cfg.format.scheme == Scheme::Gpt || matches!(cfg.format.target, TargetSystem::IntelMac);
    let trace = trace_arg.unwrap_or(matches!(cfg.format.target, TargetSystem::IntelMac));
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
    let dest = dir.join(if split {
        if gpt_mode {
            "asarus-exfat-gpt.img"
        } else {
            "asarus-exfat-mbr.img"
        }
    } else if windows.is_some() && !gpt_mode {
        "asarus-windows.img"
    } else if gpt_mode {
        "asarus-gpt.img"
    } else {
        "asarus-preview.img"
    });
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    let layout = asarus::layout::build(
        dir,
        tmp.as_file_mut(),
        effective_efi,
        &isos,
        &cfg,
        gpt_mode,
        capacity,
        &format,
        windows.as_deref(),
    )?;
    tmp.as_file().set_len(layout.bytes)?;
    tmp.seek(SeekFrom::End(-(layout.backup.len() as i64)))?;
    tmp.write_all(&layout.backup)?;
    tmp.as_file().sync_all()?;
    if package {
        tmp.persist_noclobber(&dest)?;
    } else {
        tmp.persist(&dest)?;
    }
    println!(
        "{}: {}, EFI/BOOT/BOOTX64.EFI, {} ISO, label {}, cluster {}",
        dest.display(),
        if split { "FAT32 + exFAT" } else { "FAT32" },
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
