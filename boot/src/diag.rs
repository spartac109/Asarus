use alloc::string::String;
use uefi::{
    prelude::*,
    proto::media::file::{File, FileAttribute, FileMode},
};

const LOG_SIZE: usize = 32768;

/// Always-on boot log written to the preallocated ASARUS.LOG in the root of
/// the boot volume. Installer and image builder reserve 32 KiB so firmware
/// does not have to grow the file while logging.
pub struct Log {
    text: String,
}

impl Log {
    pub fn new() -> Self {
        let mut log = Self {
            text: String::from("ASARUS-LOG 2\r\n"),
        };
        log.line(concat!(
            "boot: Asarus ",
            env!("CARGO_PKG_VERSION"),
            " UEFI x64"
        ));
        log
    }

    pub fn line(&mut self, message: &str) {
        if self.text.len() >= LOG_SIZE - 2 {
            return;
        }
        for ch in message.chars() {
            if ch == '\r' || ch == '\n' {
                continue;
            }
            if self.text.len() >= LOG_SIZE - 2 {
                break;
            }
            self.text.push(ch);
        }
        self.text.push_str("\r\n");
        self.flush();
    }

    fn flush(&self) {
        let Ok(mut fs) = boot::get_image_file_system(boot::image_handle()) else {
            return;
        };
        let Ok(mut root) = fs.open_volume() else {
            return;
        };
        let file = match root.open(
            cstr16!("ASARUS.LOG"),
            FileMode::ReadWrite,
            FileAttribute::empty(),
        ) {
            Ok(file) => file,
            Err(_) => {
                let Ok(file) = root.open(
                    cstr16!("ASARUS.LOG"),
                    FileMode::CreateReadWrite,
                    FileAttribute::empty(),
                ) else {
                    return;
                };
                file
            }
        };
        let Some(mut file) = file.into_regular_file() else {
            return;
        };
        if file.set_position(0).is_err() {
            return;
        }
        let data = self.text.as_bytes();
        let mut offset = 0usize;
        while offset < data.len() {
            let end = (offset + 256).min(data.len());
            if file.write(&data[offset..end]).is_err() {
                let _ = file.flush();
                return;
            }
            offset = end;
        }
        let zeros = [0u8; 256];
        let mut left = LOG_SIZE.saturating_sub(data.len());
        while left > 0 {
            let n = left.min(zeros.len());
            if file.write(&zeros[..n]).is_err() {
                break;
            }
            left -= n;
        }
        let _ = file.flush();
    }
}
