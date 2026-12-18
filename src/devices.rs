use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Debug, Deserialize, Clone)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub bytes: u64,
    pub roots: Vec<PathBuf>,
}

pub fn find() -> Result<Vec<Device>, String> {
    let mut disks = platform()?;
    disks.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(disks)
}

/// Best-effort mounted volume FAT check. Returns None when the OS query fails.
pub fn fat_status(root: &Path) -> Option<bool> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let result = Command::new("powershell.exe")
            .creation_flags(0x08000000)
            .env("ASARUS_ROOT", root)
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "[System.IO.DriveInfo]::new($env:ASARUS_ROOT).DriveFormat",
            ])
            .output()
            .ok()?;
        if !result.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&result.stdout).trim().to_ascii_uppercase();
        return Some(text == "FAT32");
    }
    #[cfg(target_os = "linux")]
    {
        let result = Command::new("stat")
            .args(["-f", "-c", "%T", "--"])
            .arg(root)
            .output()
            .ok()?;
        if !result.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&result.stdout).trim().to_ascii_lowercase();
        return Some(matches!(
            text.as_str(),
            "vfat" | "msdos" | "fat" | "fat32"
        ));
    }
    #[cfg(target_os = "macos")]
    {
        let result = Command::new("/usr/sbin/diskutil")
            .args(["info"])
            .arg(root)
            .output()
            .ok()?;
        if !result.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&result.stdout).to_ascii_lowercase();
        return Some(
            !text.contains("exfat")
                && !text.contains("ex_fat")
                && (text.contains("fat32") || text.contains("msdos") || text.contains("ms-dos")),
        );
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = root;
        None
    }
}

fn output(cmd: &mut Command) -> Result<Vec<u8>, String> {
    let result = cmd.output().map_err(|e| e.to_string())?;
    if result.status.success() {
        Ok(result.stdout)
    } else {
        Err(String::from_utf8_lossy(&result.stderr).trim().to_owned())
    }
}

#[cfg(windows)]
fn platform() -> Result<Vec<Device>, String> {
    use std::os::windows::process::CommandExt;
    let data = output(
        Command::new("powershell.exe")
            .creation_flags(0x08000000)
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                include_str!("devices.ps1"),
            ]),
    )?;
    serde_json::from_slice(&data).map_err(|e| e.to_string())
}

#[cfg(target_os = "linux")]
fn platform() -> Result<Vec<Device>, String> {
    let data = output(Command::new("lsblk").args([
        "--json",
        "--bytes",
        "--paths",
        "--output",
        "NAME,TYPE,MODEL,SIZE,TRAN,MOUNTPOINTS",
    ]))?;
    linux_disks(&data)
}

#[cfg(any(test, target_os = "linux"))]
fn linux_disks(data: &[u8]) -> Result<Vec<Device>, String> {
    #[derive(Deserialize)]
    struct List {
        blockdevices: Vec<Node>,
    }
    #[derive(Deserialize)]
    struct Node {
        name: String,
        model: Option<String>,
        size: u64,
        tran: Option<String>,
        r#type: String,
        mountpoints: Vec<Option<PathBuf>>,
        #[serde(default)]
        children: Vec<Node>,
    }
    fn mounts(n: &Node, paths: &mut Vec<PathBuf>) {
        paths.extend(n.mountpoints.iter().flatten().cloned());
        for sub in &n.children {
            mounts(sub, paths);
        }
    }
    let list: List = serde_json::from_slice(data).map_err(|e| e.to_string())?;
    Ok(list
        .blockdevices
        .into_iter()
        .filter_map(|n| {
            if n.r#type != "disk" || n.tran.as_deref() != Some("usb") {
                return None;
            }
            let mut roots = vec![];
            mounts(&n, &mut roots);
            if roots.iter().any(|p| {
                !p.starts_with("/")
                    || p.parent().is_none()
                    || ["boot", "usr", "var", "home", "etc"]
                        .iter()
                        .any(|s| p.starts_with(format!("/{s}")))
            }) {
                return None;
            }
            Some(Device {
                id: n.name,
                name: n.model.unwrap_or_else(|| "USB".into()),
                bytes: n.size,
                roots,
            })
        })
        .collect())
}

#[cfg(target_os = "macos")]
fn platform() -> Result<Vec<Device>, String> {
    use serde_json::Value;
    fn diskutil(args: &[&str]) -> Result<Value, String> {
        use std::{io::Write, process::Stdio};
        let plist = output(Command::new("/usr/sbin/diskutil").args(args))?;
        let mut child = Command::new("/usr/bin/plutil")
            .args(["-convert", "json", "-o", "-", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&plist)
            .map_err(|e| e.to_string())?;
        let json = child.wait_with_output().map_err(|e| e.to_string())?;
        serde_json::from_slice(&json.stdout).map_err(|e| e.to_string())
    }
    let list = diskutil(&["list", "-plist", "external", "physical"])?;
    let mut disks = vec![];
    for d in list["AllDisksAndPartitions"]
        .as_array()
        .ok_or("diskutil: invalid plist")?
    {
        let Some(id) = d["DeviceIdentifier"].as_str() else {
            continue;
        };
        let info = diskutil(&["info", "-plist", id])?;
        if info["BusProtocol"] != "USB" || info["Internal"] != false {
            continue;
        }
        let roots: Vec<_> = std::iter::once(d)
            .chain(d["Partitions"].as_array().into_iter().flatten())
            .filter_map(|part| part["MountPoint"].as_str())
            .map(PathBuf::from)
            .collect();
        if roots.iter().all(|p| p.starts_with("/Volumes")) {
            disks.push(Device {
                id: id.into(),
                name: info["MediaName"].as_str().unwrap_or("USB").into(),
                bytes: d["Size"].as_u64().unwrap_or(0),
                roots,
            });
        }
    }
    Ok(disks)
}

#[test]
fn linux_excludes_system_and_internal_disks() {
    let list = linux_disks(
        br#"{"blockdevices":[
        {"name":"a","type":"disk","tran":"sata","size":10,"mountpoints":[null]},
        {"name":"b","type":"disk","tran":"usb","size":10,"mountpoints":[null],"children":[
            {"name":"b1","type":"part","size":10,"mountpoints":["/"]}]},
        {"name":"c","type":"disk","tran":"usb","size":10,"mountpoints":["/media/data"]}
    ]}"#,
    )
    .unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, "c");
}
