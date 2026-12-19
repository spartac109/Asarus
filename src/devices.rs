use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Debug, Deserialize, Clone, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub bytes: u64,
    pub identity: String,
    pub sector: u64,
    #[cfg(windows)]
    pub hidden: Vec<String>,
    #[cfg(windows)]
    pub split: Option<SplitVolumes>,
    #[cfg(windows)]
    pub read_only: bool,
    #[cfg(windows)]
    pub complete: bool,
    pub roots: Vec<PathBuf>,
}

#[cfg(windows)]
#[derive(Debug, Deserialize, Clone, PartialEq)]
pub struct SplitVolumes {
    pub boot: Option<PathBuf>,
    pub data: PathBuf,
}

#[cfg(windows)]
impl Device {
    pub fn visible_boot(&self) -> Option<&Path> {
        let split = self.split.as_ref()?;
        let boot = split.boot.as_ref()?;
        let [data, letter] = self.roots.as_slice() else {
            return None;
        };
        (self.complete && data == &split.data && letter == boot && data != letter)
            .then_some(boot.as_path())
    }
}

pub fn find() -> Result<Vec<Device>, String> {
    let mut disks = platform()?;
    disks.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(disks)
}

#[cfg(windows)]
pub fn volume_info(root: &Path) -> std::io::Result<(String, String)> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationW;
    let name: Vec<u16> = root.as_os_str().encode_wide().chain([0]).collect();
    let mut label = [0u16; 261];
    let mut fs = [0u16; 261];
    // Both output buffers remain alive for the synchronous call.
    let ok = unsafe {
        GetVolumeInformationW(
            name.as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            fs.as_mut_ptr(),
            fs.len() as u32,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let decode =
        |s: &[u16]| String::from_utf16_lossy(s.split(|c| *c == 0).next().unwrap_or_default());
    Ok((decode(&label), decode(&fs)))
}

/// Best-effort mounted volume FAT check. Returns None when the OS query fails.
pub fn fat_status(root: &Path) -> Option<bool> {
    #[cfg(windows)]
    {
        return volume_info(root)
            .ok()
            .map(|(_, fs)| fs.eq_ignore_ascii_case("FAT32"));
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
        let text = String::from_utf8_lossy(&result.stdout)
            .trim()
            .to_ascii_lowercase();
        return Some(matches!(text.as_str(), "vfat" | "msdos" | "fat" | "fat32"));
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
        "NAME,TYPE,MODEL,SIZE,TRAN,MOUNTPOINTS,SERIAL,LOG-SEC",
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
        serial: Option<String>,
        #[serde(rename = "log-sec", default)]
        sector: u64,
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
                identity: n.serial.unwrap_or_default(),
                sector: n.sector,
                #[cfg(windows)]
                hidden: Vec::new(),
                #[cfg(windows)]
                split: None,
                #[cfg(windows)]
                read_only: false,
                #[cfg(windows)]
                complete: true,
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
                identity: info["DeviceTreePath"].as_str().unwrap_or_default().into(),
                sector: info["DeviceBlockSize"].as_u64().unwrap_or(0),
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
