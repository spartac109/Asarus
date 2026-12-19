use alloc::{boxed::Box, format, string::String, vec, vec::Vec};
use asarus_common::{Iso, iso9660};
use uefi::{
    CString16, guid,
    prelude::*,
    proto::{
        device_path::DevicePath,
        loaded_image::LoadedImage,
        media::{
            block::BlockIO,
            file::{File, FileAttribute, FileMode, RegularFile},
        },
    },
};

fn fat_volume_uuid() -> Option<String> {
    let image_handle = boot::image_handle();
    let device = {
        let loaded = boot::open_protocol_exclusive::<LoadedImage>(image_handle).ok()?;
        loaded.device()?
    };
    let open_block = |handle| -> Option<boot::ScopedProtocol<BlockIO>> {
        // Non-exclusive GetProtocol: exclusive open would disconnect the FAT
        // driver and make ASARUS.LOG unwritable afterwards.
        unsafe {
            boot::open_protocol::<BlockIO>(
                boot::OpenProtocolParams {
                    handle,
                    agent: boot::image_handle(),
                    controller: None,
                },
                boot::OpenProtocolAttributes::GetProtocol,
            )
            .ok()
        }
    };
    let block = match open_block(device) {
        Some(block) => block,
        None => {
            let path = unsafe {
                boot::open_protocol::<DevicePath>(
                    boot::OpenProtocolParams {
                        handle: device,
                        agent: boot::image_handle(),
                        controller: None,
                    },
                    boot::OpenProtocolAttributes::GetProtocol,
                )
                .ok()?
            };
            let handle = boot::locate_device_path::<BlockIO>(&mut &*path).ok()?;
            drop(path);
            open_block(handle)?
        }
    };
    let media = block.media();
    if !media.is_media_present() {
        return None;
    }
    let block_size = media.block_size() as usize;
    if !(512..=4096).contains(&block_size) || block_size % 512 != 0 {
        return None;
    }
    let mut sector = vec![0u8; block_size];
    block.read_blocks(media.media_id(), 0, &mut sector).ok()?;
    if sector.len() < 512 || sector[510] != 0x55 || sector[511] != 0xAA {
        return None;
    }
    // FAT32 BPB: root entry count and 16-bit FAT size are zero, volume id at 67.
    let fat32 = u16::from_le_bytes([sector[17], sector[18]]) == 0
        && u16::from_le_bytes([sector[22], sector[23]]) == 0;
    let offset = if fat32 { 67 } else { 39 };
    let id = u32::from_le_bytes(sector.get(offset..offset + 4)?.try_into().ok()?);
    Some(format!("{:04X}-{:04X}", id >> 16, id & 0xffff))
}

// EFI vendor media device path with LINUX_EFI_INITRD_MEDIA_GUID and end node.
static INITRD_PATH: [u8; 24] = [
    4, 3, 20, 0, 0x27, 0xe4, 0x68, 0x55, 0xfc, 0x68, 0x3d, 0x4f, 0xac, 0x74, 0xca, 0x55, 0x52,
    0x31, 0xcc, 0x68, 0x7f, 0xff, 4, 0,
];
const PATH_GUID: uefi::Guid = guid!("09576e91-6d3f-11d2-8e39-00a0c969723b");
const LOAD_GUID: uefi::Guid = guid!("4006c0c1-fcb3-403e-996d-4a6c8724e06d");
#[repr(C)]
struct LoadFile {
    load: unsafe extern "efiapi" fn(*const LoadFile, *const u8, u8, *mut usize, *mut u8) -> Status,
    data: Vec<u8>,
}

unsafe extern "efiapi" fn load(
    this: *const LoadFile,
    _path: *const u8,
    policy: u8,
    size: *mut usize,
    buf: *mut u8,
) -> Status {
    if this.is_null() || size.is_null() {
        return Status::INVALID_PARAMETER;
    }
    if policy != 0 {
        return Status::UNSUPPORTED;
    }
    // The caller supplies an EFI_LOAD_FILE2 buffer with the capacity in *size.
    unsafe {
        let bytes = &(*this).data;
        let capacity = *size;
        *size = bytes.len();
        if buf.is_null() || capacity < bytes.len() {
            return Status::BUFFER_TOO_SMALL;
        }
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, bytes.len());
    }
    Status::SUCCESS
}

fn start(linux: iso9660::Linux) -> uefi::Result {
    let options: Vec<u16> = linux.args.encode_utf16().chain(Some(0)).collect();
    let handle = boot::load_image(
        boot::image_handle(),
        boot::LoadImageSource::FromBuffer {
            buffer: &linux.kernel,
            file_path: None,
        },
    )?;
    let mut image = boot::open_protocol_exclusive::<LoadedImage>(handle)?;
    // The command line stays live across StartImage.
    unsafe {
        image.set_load_options(options.as_ptr().cast(), (options.len() * 2) as u32);
    }
    drop(image);
    let protocol = Box::new(LoadFile {
        load,
        data: linux.initrd,
    });
    let ptr = core::ptr::from_ref(&*protocol).cast();
    let path = INITRD_PATH.as_ptr().cast();
    // Register only for the lifetime of this Linux image. Keep the interface
    // alive if firmware refuses to uninstall it.
    unsafe {
        let id = boot::install_protocol_interface(None, &PATH_GUID, path)?;
        let result = match boot::install_protocol_interface(Some(id), &LOAD_GUID, ptr) {
            Ok(_) => {
                let result = boot::start_image(handle);
                if boot::uninstall_protocol_interface(id, &LOAD_GUID, ptr).is_err() {
                    Box::leak(protocol);
                }
                result
            }
            Err(e) => Err(e),
        };
        let _ = boot::uninstall_protocol_interface(id, &PATH_GUID, path);
        result
    }
}

fn read_iso(file: &mut RegularFile, offset: u64, buf: &mut [u8]) -> bool {
    if file.set_position(offset).is_err() {
        return false;
    }
    let mut pos = 0;
    while pos < buf.len() {
        let end = (pos + (1 << 20)).min(buf.len());
        match file.read(&mut buf[pos..end]) {
            Ok(0) | Err(_) => return false,
            Ok(n) => pos += n,
        }
    }
    true
}

pub fn launch(img: &Iso, log: &mut crate::diag::Log) -> &'static str {
    let name: String = img.name.replace('/', "\\");
    let Ok(path) = CString16::try_from(name.as_str()) else {
        log.line("open ISO: invalid path");
        return "Invalid path";
    };
    let Ok(mut fs) = boot::get_image_file_system(boot::image_handle()) else {
        log.line("open ISO: no volume");
        return "No volume";
    };
    let Ok(mut root) = fs.open_volume() else {
        log.line("open ISO: cannot open volume");
        return "Cannot open volume";
    };
    let Ok(f) = root.open(&path, FileMode::Read, FileAttribute::empty()) else {
        log.line(&format!("open ISO '{name}': not found"));
        return "Cannot open ISO";
    };
    let Some(mut file) = f.into_regular_file() else {
        log.line(&format!("open ISO '{name}': not a regular file"));
        return "Not a file";
    };
    let linux = iso9660::load(img, |offset, buf| read_iso(&mut file, offset, buf));
    let probe = if linux.is_err() {
        Some(iso9660::describe(img, |offset, buf| {
            read_iso(&mut file, offset, buf)
        }))
    } else {
        None
    };
    drop(file);
    drop(root);
    drop(fs);
    finish(img, linux, probe, None, log)
}

pub fn launch_data(
    img: &Iso,
    vol: &mut crate::data::Volume,
    file: asarus_common::exfat::File,
    log: &mut crate::diag::Log,
) -> &'static str {
    let mut read = |offset, buf: &mut [u8]| vol.read_file(file, offset, buf).is_some();
    let linux = iso9660::load(img, &mut read);
    let probe = linux.is_err().then(|| iso9660::describe(img, read));
    let id = vol.serial;
    finish(
        img,
        linux,
        probe,
        Some(format!("{:04X}-{:04X}", id >> 16, id & 65535)),
        log,
    )
}

fn finish(
    img: &Iso,
    linux: Result<iso9660::Linux, &'static str>,
    probe: Option<String>,
    uuid: Option<String>,
    log: &mut crate::diag::Log,
) -> &'static str {
    match linux {
        Err(msg) => {
            log.line(&format!("ISO load failed: {msg}"));
            if let Some(probe) = probe {
                for part in probe.split("] ") {
                    if !part.is_empty() {
                        let line = if part.ends_with(']') { part } else { part };
                        log.line(&format!("probe: {line}]"));
                    }
                }
            }
            msg
        }
        Ok(mut linux) => {
            log.line(&format!(
                "ISO layout ok: needs_loop={} kernel={} initrd={} args={}",
                linux.needs_loop,
                linux.kernel.len(),
                linux.initrd.len(),
                linux.args
            ));
            if linux.needs_loop {
                let Some(uuid) = uuid.or_else(fat_volume_uuid) else {
                    log.line("volume UUID: read failed; cannot build img_dev=UUID=");
                    return "Cannot read USB volume ID";
                };
                let mut iso_path = img.name.replace('\\', "/");
                if !iso_path.starts_with('/') {
                    iso_path.insert(0, '/');
                }
                log.line(&format!("volume UUID={uuid} iso_path={iso_path}"));
                linux.args = linux
                    .args
                    .replace("__ASARUS_VOLUME_UUID__", &uuid)
                    .replace("__ASARUS_ISO_PATH__", &iso_path);
                log.line(&format!("kernel args: {}", linux.args));
            }
            log.line(&format!(
                "starting EFI stub kernel {} bytes",
                linux.kernel.len()
            ));
            match start(linux) {
                Ok(_) => {
                    log.line("StartImage returned Ok (Linux returned)");
                    "Linux returned"
                }
                Err(e) => {
                    log.line(&format!("StartImage failed: {:?}", e.status()));
                    "EFI kernel launch failed"
                }
            }
        }
    }
}
