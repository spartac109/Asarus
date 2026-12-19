//! Find partition 2 only on the boot device. DiskIo handles alignment and
//! allows reading a partition even if firmware has no exFAT driver.
use alloc::{boxed::Box, vec::Vec};
use asarus_common::exfat;
use uefi::{
    prelude::*,
    proto::{
        device_path::DevicePath,
        loaded_image::LoadedImage,
        media::{block::BlockIO, disk::DiskIo},
    },
};

pub type Volume = exfat::Volume<Box<dyn FnMut(u64, &mut [u8]) -> bool>>;

fn path(handle: Handle) -> Option<Vec<u8>> {
    // Read-only GetProtocol, so a mounted filesystem is never disconnected.
    let p = unsafe {
        boot::open_protocol::<DevicePath>(
            boot::OpenProtocolParams {
                handle,
                agent: boot::image_handle(),
                controller: None,
            },
            boot::OpenProtocolAttributes::GetProtocol,
        )
        .ok()?
    };
    Some(p.as_bytes().to_vec())
}

fn parent(path: &[u8], number: u32) -> Option<&[u8]> {
    // EFI Hard Drive Media Device Path (42 bytes) followed by End Entire.
    let i = path.len().checked_sub(46)?;
    (i != 0
        && path[i..i + 4] == [4, 1, 42, 0]
        && path[i + 4..i + 8] == number.to_le_bytes()
        && path[i + 42..] == [127, 255, 4, 0])
    .then_some(&path[..i])
}

pub fn open() -> Option<Volume> {
    let device = boot::open_protocol_exclusive::<LoadedImage>(boot::image_handle())
        .ok()?
        .device()?;
    let boot_path = path(device)?;
    let disk = parent(&boot_path, 1)?;
    let handle = boot::find_handles::<BlockIO>()
        .ok()?
        .into_iter()
        .find(|&h| path(h).is_some_and(|p| parent(&p, 2) == Some(disk)))?;
    let params = || boot::OpenProtocolParams {
        handle,
        agent: boot::image_handle(),
        controller: None,
    };
    // Borrow both protocols without exclusive access. No pointers escape
    // the owned protocol handles, and no write methods are called.
    let block = unsafe {
        boot::open_protocol::<BlockIO>(params(), boot::OpenProtocolAttributes::GetProtocol).ok()?
    };
    let media = block.media();
    if !media.is_logical_partition() || !media.is_media_present() || media.block_size() != 512 {
        return None;
    }
    let capacity = media.last_block().checked_add(1)?;
    let id = media.media_id();
    let io = unsafe {
        boot::open_protocol::<DiskIo>(params(), boot::OpenProtocolAttributes::GetProtocol).ok()?
    };
    Volume::open(
        Box::new(move |lba, buf| io.read_disk(id, lba * 512, buf).is_ok()),
        capacity,
    )
}
