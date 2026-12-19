use crate::devices::Device;
use serde::Deserialize;
use std::{
    fs,
    io::{self, Read},
    path::Path,
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, PartialEq, Clone)]
pub enum State {
    Fresh,
    Found(String),
    Broken,
    Unknown,
}

impl State {
    pub fn action(&self) -> &'static str {
        match self {
            Self::Fresh => "Install",
            Self::Found(_) => "Update",
            Self::Broken => "Repair",
            Self::Unknown => "Просмотр",
        }
    }
}

#[derive(Deserialize)]
struct Manifest {
    format: u32,
    version: String,
}

pub(crate) fn inspect(root: &Path) -> State {
    let dir = root.join("asarus");
    match dir.try_exists() {
        Ok(false) if root.is_dir() => return State::Fresh,
        Ok(true) if dir.is_dir() && !dir.is_symlink() => (),
        _ => return State::Unknown,
    }
    let path = dir.join("manifest.json");
    if path.is_symlink() || !path.is_file() {
        return State::Broken;
    }
    let Ok(file) = fs::File::open(path) else {
        return State::Unknown;
    };
    if !file.metadata().is_ok_and(|m| m.len() <= 4096) {
        return State::Broken;
    }
    let Ok(m) = serde_json::from_reader::<_, Manifest>(file.take(4096)) else {
        return State::Broken;
    };
    if m.format != 1 {
        return State::Unknown;
    }
    if m.version.len() > 24
        || m.version.split('.').count() != 3
        || m.version
            .split('.')
            .any(|s| s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()))
        || !root
            .join("EFI")
            .join("BOOT")
            .join("BOOTX64.EFI")
            .metadata()
            .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
    {
        return State::Broken;
    }
    State::Found(m.version)
}

#[cfg(windows)]
pub fn split_marker(root: &Path) -> bool {
    let marker = root.join("ASARUS.XF");
    !marker.is_symlink()
        && marker.metadata().is_ok_and(|m| m.is_file() && m.len() == 1)
        && fs::read(marker).is_ok_and(|b| b == b"2")
}

#[cfg(windows)]
pub fn hidden_boot(device: &Device) -> Option<&Path> {
    let root = device.split.as_ref()?.boot.as_deref()?;
    (device.hidden.iter().any(|name| Path::new(name) == root)
        && crate::writer::volume_path(root.to_str()?).is_ok()
        && split_marker(root))
    .then_some(root)
}

pub fn scan(device: &Device) -> State {
    #[cfg(windows)]
    if let Some(split) = &device.split
        && device.roots.as_slice() == [split.data.as_path()]
    {
        // Windows can keep an EFI volume accessible by GUID after its letter
        // is removed. Don't offer a fresh install on the exFAT data volume.
        if let Some(root) = hidden_boot(device) {
            return inspect(root);
        }
        if crate::devices::fat_status(&split.data) == Some(false) {
            return State::Unknown;
        }
    }
    let states: Vec<_> = device.roots.iter().map(|p| inspect(p)).collect();
    if states.is_empty() || states.contains(&State::Unknown) {
        return State::Unknown;
    }
    let mut marked = states.into_iter().filter(|s| *s != State::Fresh);
    let first = marked.next().unwrap_or(State::Fresh);
    if marked.next().is_some() {
        State::Unknown
    } else {
        first
    }
}

#[cfg(test)]
use asarus_common::Family;
pub use asarus_common::Iso;

// Only read directory entries and sizes. Do not mount or execute any image.
pub fn images(roots: &[std::path::PathBuf]) -> io::Result<Vec<Iso>> {
    let mut list = vec![];
    for root in roots {
        for folder in [root.clone(), root.join("ISO")] {
            if folder.is_symlink() || !folder.try_exists()? {
                continue;
            }
            for entry in fs::read_dir(folder)? {
                let entry = entry?;
                if entry
                    .path()
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("iso"))
                    && entry.file_type()?.is_file()
                {
                    list.push(Iso::new(
                        entry.file_name().to_string_lossy().into_owned(),
                        entry.metadata()?.len(),
                    ));
                }
            }
        }
    }
    list.sort_by_cached_key(|i| i.name.to_lowercase());
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detect_partial_installation_and_versions() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        assert_eq!(inspect(root), State::Fresh);
        fs::create_dir(root.join("asarus")).unwrap();
        assert_eq!(inspect(root), State::Broken);
        let file = root.join("asarus/manifest.json");
        fs::write(&file, "{").unwrap();
        assert_eq!(inspect(root), State::Broken);
        fs::write(&file, r#"{"format":1,"version":"0.0.9"}"#).unwrap();
        assert_eq!(inspect(root), State::Broken);
        fs::create_dir_all(root.join("EFI/BOOT")).unwrap();
        fs::write(root.join("EFI").join("BOOT").join("BOOTX64.EFI"), "loader").unwrap();
        assert_eq!(inspect(root), State::Found("0.0.9".into()));
        fs::write(&file, r#"{"format":2,"version":"1.0.0"}"#).unwrap();
        assert_eq!(inspect(root), State::Unknown);
    }

    #[test]
    fn only_regular_iso_files() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir(root.join("ISO")).unwrap();
        fs::create_dir(root.join("fake.iso")).unwrap();
        fs::write(root.join("ISO/Ubuntu.ISO"), "a").unwrap();
        fs::write(root.join("Win11.iso"), "bc").unwrap();
        fs::write(root.join("Win11.iso.txt"), "c").unwrap();
        let list = images(&[root.to_owned()]).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].family, Family::Linux);
        assert_eq!(list[1].family, Family::Windows);
        assert_eq!(list[1].bytes, 2);
    }
}

fn ensure_dir(parent: &Path, name: &str) -> io::Result<std::path::PathBuf> {
    let path = parent.join(name);
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Refusing symlink directory",
        )),
        Ok(meta) if meta.is_dir() => Ok(path),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Path is not a directory",
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            fs::create_dir(&path)?;
            Ok(path)
        }
        Err(e) => Err(e),
    }
}

fn replace_file(path: &Path, data: &[u8]) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() || meta.file_type().is_symlink() => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Refusing non-regular target file",
            ));
        }
        Ok(_) => (),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e),
    }
    use std::io::Write;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?;
    file.write_all(data)?;
    file.sync_all()
}

/// In-place UEFI bootloader install: does not repartition or format the USB.
pub fn install_uefi(
    root: &Path,
    loader: &[u8],
    trace: bool,
    cfg: &asarus_common::config::Config,
) -> io::Result<()> {
    let meta = fs::symlink_metadata(root)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Ожидается смонтированный корень USB-тома",
        ));
    }
    if !cfg.format.compatible()
        || !asarus_common::config::Format::valid_label(&cfg.format.label)
        || !asarus_common::config::Format::valid_cluster(cfg.format.cluster_size)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Некорректные параметры asarus.json",
        ));
    }
    if !loader.starts_with(b"MZ") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Файл загрузчика не является EFI-приложением",
        ));
    }
    // Validate existing config before touching the USB.
    let config_path = root.join("asarus.json");
    if let Ok(existing) = fs::read(&config_path)
        && asarus_common::config::Config::parse(&existing).is_none()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Существующий asarus.json повреждён и не заменён",
        ));
    }
    // Split media keep their settings and ISO directory on partition 2.
    if !root.join("ASARUS.XF").is_file() {
        if !config_path.exists() {
            save_config(root, cfg)?;
        }
        ensure_dir(root, "ISO")?;
    }
    let efi = ensure_dir(root, "EFI")?;
    let boot = ensure_dir(&efi, "BOOT")?;
    replace_file(&boot.join("BOOTX64.EFI"), loader)?;
    let asarus = ensure_dir(root, "asarus")?;
    let manifest = serde_json::json!({"format":1,"version":VERSION}).to_string();
    replace_file(&asarus.join("manifest.json"), manifest.as_bytes())?;
    // Preallocate the boot log so UEFI firmware can update it without growing
    // the file. The loader overwrites this file on every boot.
    let log = vec![0u8; 32768];
    let _ = trace;
    replace_file(&root.join("ASARUS.LOG"), &log)?;
    Ok(())
}

#[allow(dead_code)]
pub fn create_config(root: &Path) -> io::Result<()> {
    use std::io::Write;
    let mut file = fs::File::create_new(root.join("asarus.json"))?;
    file.write_all(include_bytes!("../asarus.json"))?;
    file.sync_all()
}

/// Update settings only when the existing file is a valid Asarus config.
pub fn save_config(root: &Path, cfg: &asarus_common::config::Config) -> io::Result<()> {
    use std::io::Write;
    let path = root.join("asarus.json");
    if path.is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Refusing symlink config",
        ));
    }
    if path.exists() {
        if !path.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Config is not a file",
            ));
        }
        let existing = fs::read(&path)?;
        if asarus_common::config::Config::parse(&existing).is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Existing asarus.json is invalid and was not replaced",
            ));
        }
    }
    let mut data = serde_json::to_vec_pretty(cfg).map_err(io::Error::other)?;
    data.push(b'\n');
    let mut file = if path.exists() {
        fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&path)?
    } else {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?
    };
    file.write_all(&data)?;
    file.sync_all()
}

#[test]
fn config_is_never_replaced() {
    let tmp = tempfile::tempdir().unwrap();
    create_config(tmp.path()).unwrap();
    let path = tmp.path().join("asarus.json");
    assert!(asarus_common::config::Config::parse(&fs::read(&path).unwrap()).is_some());
    fs::write(&path, "custom").unwrap();
    assert!(create_config(tmp.path()).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "custom");
    let mut cfg = asarus_common::config::Config::default();
    cfg.format.label = "TEST USB".into();
    assert_eq!(
        save_config(tmp.path(), &cfg).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "custom");
    fs::write(&path, br#"{"theme":"gui"}"#).unwrap();
    save_config(tmp.path(), &cfg).unwrap();
    let saved = fs::read(&path).unwrap();
    assert_eq!(
        asarus_common::config::Config::parse(&saved)
            .unwrap()
            .format
            .label,
        "TEST USB"
    );
}

#[test]
fn installs_uefi_loader_in_place() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let cfg = asarus_common::config::Config::default();
    let loader = b"MZ-test-loader";
    install_uefi(root, loader, false, &cfg).unwrap();
    assert_eq!(
        fs::read(root.join("EFI").join("BOOT").join("BOOTX64.EFI")).unwrap(),
        loader
    );
    assert_eq!(inspect(root), State::Found(VERSION.into()));
    assert!(root.join("ISO").is_dir());
    assert!(root.join("asarus.json").is_file());
    // Update repeated works and does not need repartitioning.
    install_uefi(root, b"MZ-updated", false, &cfg).unwrap();
    assert_eq!(
        fs::read(root.join("EFI").join("BOOT").join("BOOTX64.EFI")).unwrap(),
        b"MZ-updated"
    );
    // Install reserves the preallocated boot log for firmware writes.
    install_uefi(root, b"MZ-trace", true, &cfg).unwrap();
    let log = fs::read(root.join("ASARUS.LOG")).unwrap();
    assert_eq!(log.len(), 32768);
    assert!(log.iter().all(|b| *b == 0));
    // Invalid config is never overwritten.
    fs::write(root.join("asarus.json"), "bad").unwrap();
    assert!(
        install_uefi(root, b"MZ-next", false, &cfg)
            .unwrap_err()
            .kind()
            == io::ErrorKind::InvalidData
    );
    assert_eq!(
        fs::read(root.join("EFI").join("BOOT").join("BOOTX64.EFI")).unwrap(),
        b"MZ-trace"
    );
}

#[test]
fn update_leaves_split_data_and_legacy_settings_alone() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let cfg = asarus_common::config::Config::default();
    fs::write(root.join("asarus.json"), br#"{"theme":"cli"}"#).unwrap();
    install_uefi(root, b"MZ-new", false, &cfg).unwrap();
    assert_eq!(
        fs::read(root.join("asarus.json")).unwrap(),
        br#"{"theme":"cli"}"#
    );
    let boot = tempfile::tempdir().unwrap();
    fs::write(boot.path().join("ASARUS.XF"), b"2").unwrap();
    install_uefi(boot.path(), b"MZ-new", false, &cfg).unwrap();
    assert!(!boot.path().join("ISO").exists());
    assert!(!boot.path().join("asarus.json").exists());
}

#[cfg(windows)]
#[test]
fn require_exact_split_marker_and_loader() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let marker = root.join("ASARUS.XF");
    assert!(!split_marker(root));
    for wrong in ["", "1", "22", "2\n"] {
        fs::write(&marker, wrong).unwrap();
        assert!(!split_marker(root));
    }
    fs::write(&marker, b"2").unwrap();
    assert!(split_marker(root));
    assert_eq!(inspect(root), State::Fresh);
    install_uefi(root, b"MZdummy", false, &Default::default()).unwrap();
    assert_eq!(inspect(root), State::Found(VERSION.to_owned()));
    fs::remove_file(root.join("EFI/BOOT/BOOTX64.EFI")).unwrap();
    assert_eq!(inspect(root), State::Broken);
}
