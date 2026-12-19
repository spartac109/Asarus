//! Raw image writer for explicitly confirmed removable USB targets.
//! Regular files are accepted too (used by tests and virtual disk images).
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

const CHUNK: usize = 4 * 1024 * 1024;

pub fn raw_target(id: &str) -> io::Result<PathBuf> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "Unsupported USB device id");
    #[cfg(windows)]
    {
        let number = id
            .strip_prefix("Disk ")
            .and_then(|s| s.parse::<u32>().ok())
            .ok_or_else(invalid)?;
        Ok(PathBuf::from(format!(r"\\.\PhysicalDrive{number}")))
    }
    #[cfg(target_os = "linux")]
    {
        if !id.starts_with("/dev/")
            || !id[5..]
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_'))
            || id.contains("..")
        {
            return Err(invalid());
        }
        Ok(PathBuf::from(id))
    }
    #[cfg(target_os = "macos")]
    {
        let number = id
            .strip_prefix("disk")
            .and_then(|s| s.parse::<u32>().ok())
            .ok_or_else(invalid)?;
        Ok(PathBuf::from(format!("/dev/rdisk{number}")))
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = id;
        Err(invalid())
    }
}

pub fn image_info(path: &Path) -> io::Result<u64> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink()
        || !meta.is_file()
        || !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("img"))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Ожидается обычный файл .img",
        ));
    }
    if meta.len() < 512 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Файл образа слишком мал",
        ));
    }
    Ok(meta.len())
}

pub fn recheck(disk: &crate::devices::Device) -> io::Result<()> {
    if !crate::devices::find()
        .map_err(io::Error::other)?
        .contains(disk)
    {
        return Err(io::Error::other("Накопитель изменился. Обновите список."));
    }
    Ok(())
}

fn at(step: impl std::fmt::Display, err: io::Error) -> io::Error {
    io::Error::new(err.kind(), format!("{step} — {err}"))
}

fn open_disk(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| at(format!("Открытие диска {} для записи", path.display()), e))
}

#[cfg(windows)]
fn control(file: &File, code: u32) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    let mut size = 0;
    // These synchronous volume controls take no input/output buffers.
    let ok = unsafe {
        windows_sys::Win32::System::IO::DeviceIoControl(
            file.as_raw_handle(),
            code,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut size,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(windows)]
fn windows_preflight(disk: &crate::devices::Device) -> io::Result<()> {
    // Only query membership in the current token. Never elevate automatically.
    if unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() } == 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Закройте Asarus и запустите asarus.exe от имени администратора. Запись не началась.",
        ));
    }
    if disk.read_only {
        return Err(io::Error::other(
            "Windows пометила USB как доступный только для чтения. Запись не началась.",
        ));
    }
    if !disk.complete {
        return Err(io::Error::other(
            "Не удалось проверить все разделы USB. Обновите список устройств.",
        ));
    }
    for path in [
        std::env::current_exe()?,
        std::env::current_dir()?,
        std::env::temp_dir(),
    ] {
        if disk.roots.iter().any(|root| path.starts_with(root)) {
            return Err(io::Error::other(
                "Asarus или временная папка находится на выбранной флешке. Запустите программу с внутреннего диска.",
            ));
        }
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn volume_path(root: &str) -> io::Result<String> {
    if root.len() == 3 && root.as_bytes()[0].is_ascii_alphabetic() && root.ends_with(":\\") {
        return Ok(format!(r"\\.\{}", &root[..2]));
    }
    if let Some(id) = root
        .strip_prefix(r"\\?\Volume{")
        .and_then(|s| s.strip_suffix("}\\"))
        && id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
    {
        return Ok(root[..root.len() - 1].to_owned());
    }
    Err(io::Error::other("Неверный путь тома USB"))
}

#[cfg(windows)]
fn verify_number(file: &File, disk: &crate::devices::Device) -> io::Result<u32> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::{
        IO::DeviceIoControl,
        Ioctl::{IOCTL_STORAGE_GET_DEVICE_NUMBER, STORAGE_DEVICE_NUMBER},
    };
    let mut info = STORAGE_DEVICE_NUMBER::default();
    let mut n = 0;
    let size = std::mem::size_of_val(&info) as u32;
    // Synchronous query into a fixed-size storage device number structure.
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            IOCTL_STORAGE_GET_DEVICE_NUMBER,
            std::ptr::null(),
            0,
            std::ptr::from_mut(&mut info).cast(),
            size,
            &mut n,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(at("Проверка номера диска", io::Error::last_os_error()));
    }
    if n != size || format!("Disk {}", info.DeviceNumber) != disk.id {
        return Err(io::Error::other(
            "Том больше не принадлежит выбранному USB. Обновите список.",
        ));
    }
    Ok(info.PartitionNumber)
}

#[cfg(windows)]
fn boot_letter(disk: &crate::devices::Device) -> io::Result<&str> {
    let root = disk
        .visible_boot()
        .and_then(Path::to_str)
        .filter(|s| s.len() == 3 && volume_path(s).is_ok())
        .ok_or_else(|| io::Error::other("Нет отдельной буквы загрузочного раздела"))?;
    Ok(root)
}

#[cfg(windows)]
fn remove_boot_letter(disk: &crate::devices::Device) -> io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::DeleteVolumeMountPointW;
    let letter = boot_letter(disk)?;
    let root = Path::new(letter);
    let (label, fs) = crate::devices::volume_info(root)?;
    let (_, data_fs) = crate::devices::volume_info(&disk.roots[0])?;
    if !label.eq_ignore_ascii_case("ASARUS_BOOT")
        || !fs.eq_ignore_ascii_case("FAT32")
        || !data_fs.eq_ignore_ascii_case("exFAT")
        || !crate::media::split_marker(root)
        || !matches!(crate::media::inspect(root), crate::media::State::Found(_))
    {
        return Err(io::Error::other(
            "Не удалось подтвердить загрузочный раздел Asarus. Буква сохранена.",
        ));
    }
    // Query the current mapping again immediately before deleting only the
    // drive-letter mount point. No lock, dismount or raw write is required.
    let handle = OpenOptions::new()
        .access_mode(0)
        .open(volume_path(letter)?)?;
    if verify_number(&handle, disk)? != 1 {
        return Err(io::Error::other(
            "Номер загрузочного раздела изменился. Обновите список.",
        ));
    }
    let name: Vec<u16> = letter.encode_utf16().chain([0]).collect();
    // SAFETY: a validated drive root (X:\) with a trailing NUL.
    if unsafe { DeleteVolumeMountPointW(name.as_ptr()) } == 0 {
        return Err(at("Снятие буквы ASARUS_BOOT", io::Error::last_os_error()));
    }
    Ok(())
}

#[cfg(windows)]
pub fn hide_boot(disk: &crate::devices::Device) -> io::Result<()> {
    if unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() } == 0 {
        return Err(io::Error::other(
            "Запустите Asarus от имени администратора.",
        ));
    }
    recheck(disk)?;
    remove_boot_letter(disk)
}

#[cfg(windows)]
pub fn hide_after_install(disk: &crate::devices::Device) -> bool {
    // The partition refresh is asynchronous. Never reuse pre-format letters.
    for _ in 0..3 {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let Ok(disks) = crate::devices::find() else {
            continue;
        };
        let Some(current) = disks.iter().find(|d| {
            d.id == disk.id
                && d.identity == disk.identity
                && d.bytes == disk.bytes
                && d.name == disk.name
                && d.complete
        }) else {
            continue;
        };
        if current.split.is_none() {
            continue;
        }
        if current.roots.len() == 1 || remove_boot_letter(current).is_ok() {
            return true;
        }
    }
    false
}

#[cfg(windows)]
fn lock_volume(f: &File, name: &str) -> io::Result<()> {
    use windows_sys::Win32::System::Ioctl::FSCTL_LOCK_VOLUME;
    // Explorer and antivirus scanners can briefly retain handles after enumeration.
    for attempt in 0..=12 {
        match control(f, FSCTL_LOCK_VOLUME) {
            Ok(()) => return Ok(()),
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33)) && attempt < 12 => {
                std::thread::sleep(std::time::Duration::from_millis(250))
            }
            Err(e) => {
                return Err(at(
                    format!(
                        "Блокировка тома {name}. Закройте окна Проводника, терминалы и файлы на USB. Запись не началась"
                    ),
                    e,
                ));
            }
        }
    }
    unreachable!()
}

#[cfg(windows)]
fn windows_access(disk: &crate::devices::Device, dismount: bool) -> io::Result<(File, Vec<File>)> {
    windows_preflight(disk)?;
    recheck(disk)?;
    let dst = open_disk(&raw_target(&disk.id)?)?;
    verify_number(&dst, disk)?;
    let names: Vec<_> = disk
        .roots
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .chain(disk.hidden.iter().cloned())
        .collect();
    let mut locks = Vec::new();
    for name in &names {
        let f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(volume_path(name)?)
            .map_err(|e| at(format!("Открытие тома {name} для блокировки"), e))?;
        verify_number(&f, disk)?;
        lock_volume(&f, name)?;
        locks.push(f);
    }
    if dismount {
        for (f, name) in locks.iter().zip(names) {
            control(f, windows_sys::Win32::System::Ioctl::FSCTL_DISMOUNT_VOLUME)
                .map_err(|e| at(format!("Отключение тома {name}"), e))?;
        }
    }
    Ok((dst, locks))
}

/// Probe the same handles and locks, without dismounting or writing sectors.
#[cfg(windows)]
pub fn check_access(disk: &crate::devices::Device) -> io::Result<()> {
    windows_access(disk, false).map(drop)
}

fn prepare(disk: &crate::devices::Device) -> io::Result<(File, Vec<File>)> {
    #[cfg(windows)]
    {
        windows_access(disk, true)
    }
    #[cfg(not(windows))]
    {
        recheck(disk)?;
        #[cfg(target_os = "linux")]
        for root in disk.roots.iter().rev() {
            if !std::process::Command::new("umount")
                .arg("--")
                .arg(root)
                .status()?
                .success()
            {
                return Err(io::Error::other("Не удалось отключить том USB"));
            }
        }
        #[cfg(target_os = "macos")]
        if !std::process::Command::new("/usr/sbin/diskutil")
            .arg("unmountDisk")
            .arg(&disk.id)
            .status()?
            .success()
        {
            return Err(io::Error::other("Не удалось отключить том USB"));
        }
        let mut unmounted = disk.clone();
        unmounted.roots.clear();
        recheck(&unmounted)?;
        Ok((open_disk(&raw_target(&disk.id)?)?, Vec::new()))
    }
}

pub fn install_split(
    disk: &crate::devices::Device,
    cfg: &asarus_common::config::Config,
    progress: Arc<AtomicU64>,
) -> io::Result<()> {
    use asarus_common::config::{Filesystem, Scheme, TargetSystem};
    if disk.sector != 512
        || cfg.format.filesystem != Filesystem::Exfat
        || !cfg.format.compatible()
        || (cfg.format.scheme == Scheme::Gpt && cfg.format.target == TargetSystem::Both)
        || !asarus_common::config::Format::valid_label(&cfg.format.label)
    {
        return Err(io::Error::other(
            "Проверьте настройки и размер сектора (512 Б)",
        ));
    }
    #[cfg(windows)]
    windows_preflight(disk)?;
    let trace = cfg.format.target == TargetSystem::IntelMac;
    let loader = crate::find_loader(trace).map_err(io::Error::other)?;
    let dir = crate::package_dir()
        .filter(|d| d.join("mbr.bin").is_file())
        .unwrap_or_else(|| PathBuf::from("target"));
    let mut stage = tempfile::tempfile().map_err(|e| at("Создание временного файла", e))?;
    let layout = asarus::layout::build(
        &dir,
        &mut stage,
        &loader,
        &[],
        &serde_json::to_vec_pretty(cfg)?,
        cfg.format.scheme == Scheme::Gpt,
        Some(disk.bytes),
        &cfg.format,
        None,
    )
    .map_err(|e| at("Подготовка разметки во временном файле", e))?;
    // Stage and validate all metadata before touching the selected drive.
    let (mut dst, _locks) = prepare(disk)?;
    apply_layout(&mut stage, &mut dst, &layout, &progress)?;
    #[cfg(windows)]
    {
        drop(_locks);
        control(
            &dst,
            windows_sys::Win32::System::Ioctl::IOCTL_DISK_UPDATE_PROPERTIES,
        ).map_err(|e|at("Разметка записана. Windows не обновила список разделов. Переподключите USB без повторной записи",e))?;
    }
    Ok(())
}

fn apply_layout(
    stage: &mut File,
    dst: &mut File,
    layout: &asarus::layout::Layout,
    progress: &AtomicU64,
) -> io::Result<()> {
    use std::io::{Seek, SeekFrom};
    // Replace any old backup GPT even when switching to MBR.
    let tail = 33 * 512;
    dst.seek(SeekFrom::Start(layout.bytes - tail))
        .map_err(|e| at("Переход к концу диска", e))?;
    if layout.backup.is_empty() {
        dst.write_all(&[0; 33 * 512])
            .map_err(|e| at("Очистка резервной GPT в конце диска", e))?;
    } else {
        dst.write_all(&layout.backup)
            .map_err(|e| at("Запись резервной GPT в конце диска", e))?;
    }
    stage.rewind()?;
    dst.rewind()?;
    let mut buffer = vec![0; CHUNK];
    let mut written = 0;
    while written < layout.prefix {
        let n = (layout.prefix - written).min(CHUNK as u64) as usize;
        stage
            .read_exact(&mut buffer[..n])
            .map_err(|e| at("Чтение временного образа", e))?;
        dst.write_all(&buffer[..n]).map_err(|e| {
            at(
                format!("Запись разметки на USB, смещение {written} байт"),
                e,
            )
        })?;
        written += n as u64;
        progress.store(written * 1000 / layout.prefix, Ordering::Relaxed);
    }
    dst.sync_all()
        .map_err(|e| at("Синхронизация USB после записи", e))?;
    Ok(())
}

pub fn write_usb_image(
    source: &Path,
    disk: &crate::devices::Device,
    progress: Arc<AtomicU64>,
) -> io::Result<()> {
    if image_info(source)? > disk.bytes || disk.roots.iter().any(|r| source.starts_with(r)) {
        return Err(io::Error::other("Проверьте размер и расположение образа"));
    }
    let (mut dst, _locks) = prepare(disk)?;
    stream_image(source, &mut dst, disk.bytes, progress)
}

#[cfg(test)]
fn write_image(
    source: &Path,
    target: &Path,
    capacity: u64,
    progress: Arc<AtomicU64>,
) -> io::Result<()> {
    stream_image(source, &mut open_disk(target)?, capacity, progress)
}

fn stream_image(
    source: &Path,
    dst: &mut File,
    capacity: u64,
    progress: Arc<AtomicU64>,
) -> io::Result<()> {
    let total = image_info(source)?;
    if total > capacity {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Образ больше выбранного накопителя",
        ));
    }
    let mut src = File::open(source)
        .map_err(|e| at("Открытие файла IMG", e))?
        .take(total);
    let mut buf = vec![0u8; CHUNK];
    let mut done = 0u64;
    progress.store(0, Ordering::Relaxed);
    loop {
        let n = src.read(&mut buf).map_err(|e| at("Чтение файла IMG", e))?;
        if n == 0 {
            break;
        }
        dst.write_all(&buf[..n])
            .map_err(|e| at(format!("Запись IMG на USB, смещение {done} байт"), e))?;
        done += n as u64;
        progress.store(done, Ordering::Relaxed);
    }
    if done != total {
        return Err(io::Error::other("Размер образа изменился"));
    }
    dst.flush()?;
    dst.sync_all()
        .map_err(|e| at("Синхронизация USB после записи", e))?;
    progress.store(total, Ordering::Relaxed);
    Ok(())
}

/// Native file picker without extra GUI dependencies.
pub fn pick_image() -> Result<Option<PathBuf>, String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let script = "Add-Type -AssemblyName System.Windows.Forms; \
            $d=New-Object System.Windows.Forms.OpenFileDialog; \
            $d.Title='Образ Asarus'; \
            $d.Filter='Образ Asarus (*.img)|*.img|Все файлы (*.*)|*.*'; \
            if($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK){[Console]::Out.Write($d.FileName)}";
        let out = std::process::Command::new("powershell.exe")
            .creation_flags(0x08000000)
            .args(["-NoLogo", "-NoProfile", "-STA", "-Command", script])
            .output()
            .map_err(|e| e.to_string())?;
        let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        return Ok((!path.is_empty()).then(|| PathBuf::from(path)));
    }
    #[cfg(target_os = "linux")]
    {
        let attempts: [(&str, &[&str]); 2] = [
            (
                "zenity",
                &[
                    "--file-selection",
                    "--title=Образ Asarus",
                    "--file-filter=Образ Asarus (*.img) | *.img",
                ],
            ),
            (
                "kdialog",
                &["--getopenfilename", ".", "*.img|Образ Asarus (*.img)"],
            ),
        ];
        for (program, args) in attempts {
            match std::process::Command::new(program).args(args).output() {
                Ok(out) if out.status.success() => {
                    let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                    return Ok((!path.is_empty()).then(|| PathBuf::from(path)));
                }
                Ok(out) if out.status.code() == Some(1) => return Ok(None),
                _ => (),
            }
        }
        Err("Установите zenity/kdialog или перетащите .img в окно".into())
    }
    #[cfg(target_os = "macos")]
    {
        let script = "try\nPOSIX path of (choose file with prompt \"Образ Asarus\")\non error number -128\nend try";
        let out = std::process::Command::new("/usr/bin/osascript")
            .args(["-e", script])
            .output()
            .map_err(|e| e.to_string())?;
        let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        return Ok((!path.is_empty()).then(|| PathBuf::from(path)));
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        Err("Перетащите .img в окно".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_image_and_enforces_capacity() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("test.img");
        let target = tmp.path().join("target.img");
        let data: Vec<u8> = (0..(CHUNK + 17)).map(|i| (i % 251) as u8).collect();
        fs::write(&source, &data).unwrap();
        fs::write(&target, vec![0u8; data.len()]).unwrap();
        let progress = Arc::new(AtomicU64::new(0));
        assert!(write_image(&source, &target, 100, progress.clone()).is_err());
        write_image(&source, &target, data.len() as u64 + 512, progress.clone()).unwrap();
        assert_eq!(progress.load(Ordering::Relaxed), data.len() as u64);
        assert_eq!(fs::read(&target).unwrap(), data);
    }

    #[test]
    fn rejects_non_img_and_short_files() {
        let tmp = tempfile::tempdir().unwrap();
        let wrong = tmp.path().join("test.iso");
        fs::write(&wrong, vec![0u8; 4096]).unwrap();
        assert!(image_info(&wrong).is_err());
        let short = tmp.path().join("short.img");
        fs::write(&short, b"x").unwrap();
        assert!(image_info(&short).is_err());
        let ok = tmp.path().join("ok.img");
        fs::write(&ok, vec![0u8; 4096]).unwrap();
        assert_eq!(image_info(&ok).unwrap(), 4096);
    }

    #[test]
    fn raw_target_validation() {
        assert!(raw_target("bad").is_err());
        assert!(raw_target("../../etc/passwd").is_err());
        #[cfg(windows)]
        assert_eq!(
            raw_target("Disk 3").unwrap().to_string_lossy(),
            r"\\.\PhysicalDrive3"
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            raw_target("/dev/sdb").unwrap().to_string_lossy(),
            "/dev/sdb"
        );
        #[cfg(target_os = "macos")]
        assert_eq!(
            raw_target("disk2").unwrap().to_string_lossy(),
            "/dev/rdisk2"
        );
    }
}

#[test]
fn quick_format_writes_only_planned_ranges() {
    use std::io::{Seek, SeekFrom};
    let mut stage = tempfile::tempfile().unwrap();
    stage.write_all(&[85; 1024]).unwrap();
    let mut dst = tempfile::tempfile().unwrap();
    dst.write_all(&[17; 65536]).unwrap();
    let layout = asarus::layout::Layout {
        bytes: 65536,
        prefix: 1024,
        backup: vec![36; 33 * 512],
    };
    apply_layout(&mut stage, &mut dst, &layout, &AtomicU64::new(0)).unwrap();
    dst.seek(SeekFrom::Start(0)).unwrap();
    let mut bytes = Vec::new();
    dst.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes[..1024], [85; 1024]);
    assert_eq!(bytes[1024..65536 - 33 * 512], [17; 65536 - 33 * 512 - 1024]);
    assert_eq!(bytes[65536 - 33 * 512..], layout.backup);
}

#[cfg(windows)]
#[test]
fn restrict_volume_handles_to_letters_and_guids() {
    assert_eq!(volume_path("G:\\").unwrap(), r"\\.\G:");
    let guid = r"\\?\Volume{12345678-1234-1234-1234-123456789abc}";
    assert_eq!(volume_path(&format!("{guid}\\")).unwrap(), guid);
    for bad in [r"\\.\PhysicalDrive0", r"C:\test", r"\\?\Volume{abc}\", "G:"] {
        assert!(volume_path(bad).is_err());
    }
}

#[cfg(windows)]
#[test]
fn access_error_retains_operation_and_windows_code() {
    let e = at("Блокировка тома G:", io::Error::from_raw_os_error(5));
    assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
    assert!(e.to_string().contains("Блокировка тома G:"));
    assert!(e.to_string().contains("os error 5"));
}

#[cfg(windows)]
#[test]
fn hide_only_the_separate_boot_letter() {
    use crate::devices::Device;
    let mut disk: Device = serde_json::from_str(
        r#"{
        "id":"Disk 9", "identity":"test", "name":"USB", "sector":512, "bytes":8589934592,
        "roots":["G:\\","F:\\"], "split":{"boot":"F:\\","data":"G:\\"},
        "hidden":[], "complete":true,"read_only":false
    }"#,
    )
    .unwrap();
    assert_eq!(boot_letter(&disk).unwrap(), "F:\\");
    disk.complete = false;
    assert!(boot_letter(&disk).is_err());
    disk.complete = true;
    disk.roots.swap(0, 1);
    assert!(boot_letter(&disk).is_err());
    disk.roots.swap(0, 1);
    disk.split.as_mut().unwrap().boot = Some("G:\\".into());
    assert!(boot_letter(&disk).is_err());
    disk.roots.pop();
    disk.split.as_mut().unwrap().boot = None;
    assert!(boot_letter(&disk).is_err());
    disk.split = None;
    assert!(boot_letter(&disk).is_err());
}
