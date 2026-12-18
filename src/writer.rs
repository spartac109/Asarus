//! Raw image writer for explicitly confirmed removable USB targets.
//! Regular files are accepted too (used by tests and virtual disk images).
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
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

pub fn write_image(
    source: &Path,
    target: &Path,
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
    let mut src = File::open(source)?;
    let mut dst = OpenOptions::new()
        .read(true)
        .write(true)
        .open(target)?;
    let mut buf = vec![0u8; CHUNK];
    let mut done = 0u64;
    progress.store(0, Ordering::Relaxed);
    loop {
        let n = src.read(&mut buf)?;
        if n == 0 {
            break;
        }
        dst.write_all(&buf[..n])?;
        done += n as u64;
        progress.store(done, Ordering::Relaxed);
    }
    dst.flush()?;
    // Some raw device handles reject fsync; data was flushed above.
    let _ = dst.sync_all();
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
