#![no_std]
#![no_main]

extern crate alloc;
mod data;
mod diag;
mod linux;
use asarus_common::{
    config::{Config, Theme},
    screen,
};
use uefi::proto::console::gop::{BltOp, BltPixel, BltRegion, GraphicsOutput};

fn config() -> Option<Config> {
    let mut fs = boot::get_image_file_system(boot::image_handle()).ok()?;
    let mut root = fs.open_volume().ok()?;
    let mut f = root
        .open(
            cstr16!("asarus.json"),
            FileMode::Read,
            FileAttribute::empty(),
        )
        .ok()?
        .into_regular_file()?;
    let mut bytes = alloc::vec![0;16385];
    let n = f.read(&mut bytes).ok()?;
    Config::parse(&bytes[..n])
}

fn graphical(m: &Menu, cfg: &Config, msg: &str) -> uefi::Result {
    let handle = boot::get_handle_for_protocol::<GraphicsOutput>()?;
    let mut gop = boot::open_protocol_exclusive::<GraphicsOutput>(handle)?;
    let (w, h) = gop.current_mode_info().resolution();
    if w < screen::W || h < screen::H {
        return Err(Status::UNSUPPORTED.into());
    }
    let canvas = screen::draw(m, cfg, "UEFI x64", msg, false);
    let (scale, div) = screen::uefi_scale(w, h);
    let (width, height) = (screen::W * scale / div, screen::H * scale / div);
    let mut buf = Vec::new();
    buf.try_reserve_exact(width * height)
        .map_err(|_| uefi::Error::new(Status::OUT_OF_RESOURCES, ()))?;
    if div == 2 {
        // Each pair produces [a, average(a,b), b] on each axis.
        // Mask off the low bits to avoid carrying across colour channels.
        let avg = |a: u32, b: u32| (a & b) + (((a ^ b) & 0xfefefe) >> 1);
        for rows in canvas.0.chunks_exact(2 * screen::W) {
            let (upper, lower) = rows.split_at(screen::W);
            for line in 0..3 {
                let sample = |x: usize| match line {
                    0 => upper[x],
                    1 => avg(upper[x], lower[x]),
                    _ => lower[x],
                };
                for x in (0..screen::W).step_by(2) {
                    let (a, b) = (sample(x), sample(x + 1));
                    buf.extend([a, avg(a, b), b].map(BltPixel::from));
                }
            }
        }
    } else {
        for row in canvas.0.chunks_exact(screen::W) {
            for _ in 0..scale {
                for &pixel in row {
                    buf.extend(core::iter::repeat_n(BltPixel::from(pixel), scale));
                }
            }
        }
    }
    gop.blt(BltOp::VideoFill {
        color: screen::BG.into(),
        dest: (0, 0),
        dims: (w, h),
    })?;
    gop.blt(BltOp::BufferToVideo {
        buffer: &buf,
        src: BltRegion::Full,
        dest: ((w - width) / 2, (h - height) / 2),
        dims: (width, height),
    })
}

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use asarus_common::{Family, Input, Iso, Menu, Page};
use uefi::{
    prelude::*,
    println,
    proto::{
        console::text::{Color, Key, ScanCode},
        media::file::{Directory, File, FileAttribute, FileMode},
    },
    system,
};

fn scan(dir: &mut Directory, prefix: &str, images: &mut Vec<Iso>) -> uefi::Result {
    while let Some(entry) = dir.read_entry_boxed()? {
        let name = entry.file_name().to_string();
        if entry.is_regular_file() && name.to_ascii_lowercase().ends_with(".iso") {
            if images.len() >= 512 {
                return Err(uefi::Error::new(Status::OUT_OF_RESOURCES, ()));
            }
            images.push(Iso::new(format!("{prefix}{name}"), entry.file_size()));
        }
    }
    Ok(())
}

fn windows() -> Option<()> {
    use uefi::proto::{
        device_path::{DevicePath, build},
        loaded_image::LoadedImage,
    };
    let parent = boot::image_handle();
    let dev = boot::open_protocol_exclusive::<LoadedImage>(parent)
        .ok()?
        .device()?;
    let dp = boot::open_protocol_exclusive::<DevicePath>(dev).ok()?;
    let mut bytes = Vec::new();
    let mut builder = build::DevicePathBuilder::with_vec(&mut bytes);
    for node in dp.node_iter() {
        builder = builder.push(&node).ok()?;
    }
    let device_path = builder
        .push(&build::media::FilePath {
            path_name: cstr16!("\\EFI\\BOOT\\WINX64.EFI"),
        })
        .ok()?
        .finalize()
        .ok()?;
    drop(dp);
    let child = boot::load_image(
        parent,
        boot::LoadImageSource::FromDevicePath {
            device_path,
            boot_policy: Default::default(),
        },
    )
    .ok()?;
    boot::start_image(child).ok()
}

fn catalog() -> uefi::Result<Vec<Iso>> {
    let mut fs = boot::get_image_file_system(boot::image_handle())?;
    let mut root = fs.open_volume()?;
    let mut images = Vec::new();
    if root
        .open(
            cstr16!("\\EFI\\BOOT\\WINX64.EFI"),
            FileMode::Read,
            FileAttribute::empty(),
        )
        .is_ok()
    {
        images.push(Iso::new("Windows Setup".into(), 0));
    }
    scan(&mut root, "/", &mut images)?;
    match root.open(cstr16!("ISO"), FileMode::Read, FileAttribute::empty()) {
        Ok(f) => {
            if let Some(mut dir) = f.into_directory() {
                scan(&mut dir, "/ISO/", &mut images)?;
            }
        }
        Err(e) if e.status() == Status::NOT_FOUND => (),
        Err(e) => return Err(e),
    }
    images.sort_by_cached_key(|i| (i.name != "Windows Setup", i.name.to_ascii_lowercase()));
    Ok(images)
}

fn color(fg: Color) {
    system::with_stdout(|out| {
        let _ = out.set_color(fg, Color::Black);
    });
}

fn line(selected: bool, label: &str) {
    if selected {
        color(Color::LightGreen);
    } else {
        color(Color::LightGray);
    }
    println!("  {} {}", if selected { ">" } else { " " }, label);
}

fn short(name: &str) -> String {
    name.chars()
        .take(55)
        .map(|c| {
            if c.is_ascii_graphic() || c == ' ' {
                c
            } else {
                '?'
            }
        })
        .collect()
}

fn render(menu: &Menu, error: Option<Status>, msg: &str, cfg: &Config) {
    color(Color::LightCyan);
    system::with_stdout(|out| {
        let _ = out.clear();
    });
    println!(
        "\n  ASARUS    /    UEFI x64    /    {}    F2 Theme\n",
        env!("CARGO_PKG_VERSION")
    );
    color(Color::White);
    if !msg.is_empty() {
        println!("  {msg}");
    }
    if let Some(e) = error {
        println!("  Cannot read the boot volume: {e:?}");
    } else if menu.images.is_empty() {
        println!("  No ISO files. Copy images to / or /ISO on the data volume.");
    } else if menu.page == Page::Images {
        println!(
            "  Select image    [{}/{}]\n",
            menu.selected + 1,
            menu.images.len()
        );
        let first = menu.selected / 10 * 10;
        for (n, img) in menu.images.iter().enumerate().skip(first).take(10) {
            let name = short(&img.name);
            let label = if cfg.show_sizes {
                format!("{name:<55} {:>5} MiB", img.bytes / 1048576)
            } else {
                name
            };
            line(n == menu.selected, &label);
        }
    } else if let Some(iso) = menu.current() {
        println!("  {}\n", short(&iso.name));
        let labels: &[&str] = match iso.family {
            Family::Windows => &[
                "Skip TPM and Secure Boot checks",
                "Allow a local account",
                "Disable diagnostic data collection",
            ],
            Family::Linux => &[
                "Safe graphics (nomodeset)",
                "Verbose boot",
                "Copy to RAM (toram)",
            ],
            Family::Other => &[],
        };
        if labels.is_empty() {
            println!("  Unknown image. No specific options.");
        }
        for (n, label) in labels.iter().enumerate() {
            line(
                menu.page == Page::Options && menu.cursor == n,
                &format!("[{}] {label}", if iso.flags[n] { 'x' } else { ' ' }),
            );
        }
        if menu.page == Page::Options {
            line(menu.cursor == labels.len(), "[ OK ]");
        } else {
            color(Color::Yellow);
            println!("\n  Preview only. ISO startup is not implemented.");
        }
    }
    color(Color::LightCyan);
    println!("\n  Up/Down  Move     Space  Toggle     Enter  Select     Esc  Back");
    color(Color::LightGray);
}

fn key(cfg: &mut Config) -> uefi::Result<Option<Input>> {
    loop {
        if let Some(event) = system::with_stdin(|s| s.wait_for_key_event()) {
            boot::wait_for_event(&mut [event]).map_err(|e| uefi::Error::new(e.status(), ()))?;
        }
        match system::with_stdin(|s| s.read_key())? {
            Some(Key::Special(ScanCode::FUNCTION_2)) => {
                cfg.theme = if cfg.theme == Theme::Gui {
                    Theme::Cli
                } else {
                    Theme::Gui
                };
                return Ok(None);
            }
            Some(Key::Special(ScanCode::ESCAPE)) => return Ok(Some(Input::Esc)),
            Some(Key::Special(ScanCode::UP)) => return Ok(Some(Input::Up)),
            Some(Key::Special(ScanCode::DOWN)) => return Ok(Some(Input::Down)),
            Some(Key::Printable(c)) => match char::from(c) {
                '\r' | '\n' => return Ok(Some(Input::Enter)),
                ' ' => return Ok(Some(Input::Space)),
                '\x1b' => return Ok(Some(Input::Esc)),
                _ => (),
            },
            _ => (),
        }
    }
}

#[entry]
fn main() -> Status {
    if let Err(e) = uefi::helpers::init() {
        return e.status();
    }
    let mut log = diag::Log::new();
    let _ = boot::set_watchdog_timer(0, 0x10000, None);
    #[cfg(feature = "diagnostics")]
    {
        log.line("01 EFI x64 started");
        system::with_stdout(|out| {
            let _ = out.reset(false);
        });
        println!("ASARUS 01: x64 EFI entered. Reading boot volume...");
        boot::stall(1500000);
    }
    let mut menu = Menu::default();
    let mut error = None;
    let split = boot::get_image_file_system(boot::image_handle())
        .ok()
        .and_then(|mut fs| fs.open_volume().ok())
        .is_some_and(|mut root| {
            root.open(cstr16!("ASARUS.XF"), FileMode::Read, FileAttribute::empty())
                .is_ok()
        });
    let mut volume = split.then(data::open).flatten();
    let data = volume.as_mut().and_then(|v| v.catalog());
    let images = if split {
        log.line("storage: exFAT partition 2");
        data.as_ref()
            .map(|c| c.files.iter().map(|(img, _)| img.clone()).collect())
            .ok_or_else(|| uefi::Error::new(Status::VOLUME_CORRUPTED, ()))
    } else {
        catalog()
    };
    match images {
        Ok(images) => {
            log.line(&format!("catalog: {} image(s)", images.len()));
            for img in images.iter().take(32) {
                log.line(&format!(
                    "  image {} bytes={} family={}",
                    img.name,
                    img.bytes,
                    match img.family {
                        Family::Linux => "linux",
                        Family::Windows => "windows",
                        Family::Other => "other",
                    }
                ));
            }
            menu.images = images;
        }
        Err(e) => {
            log.line(&format!("catalog error: {:?}", e.status()));
            error = Some(e.status());
        }
    }
    let parsed_cfg = if split {
        data.as_ref().and_then(|c| c.config.clone())
    } else {
        config()
    };
    log.line(if parsed_cfg.is_some() {
        "config: asarus.json parsed"
    } else {
        "config: defaults (asarus.json missing or invalid)"
    });
    let mut cfg = parsed_cfg.unwrap_or_default();
    #[cfg(feature = "diagnostics")]
    {
        log.line("02 volume scanned");
        println!("ASARUS 02: catalog ready. F2 switches theme.");
        boot::stall(1500000);
    }
    cfg.apply(&mut menu);
    let mut msg = if split && error.is_some() {
        "Cannot read exFAT partition 2"
    } else if error.is_some() {
        "Cannot read boot volume"
    } else {
        ""
    };
    loop {
        if cfg.theme == Theme::Cli || graphical(&menu, &cfg, msg).is_err() {
            render(&menu, error, msg, &cfg);
        }
        #[cfg(feature = "diagnostics")]
        log.line(if cfg.theme == Theme::Cli {
            "03 text menu rendered, waiting for keyboard"
        } else {
            "04 graphics requested"
        });
        let input = match key(&mut cfg) {
            Ok(Some(k)) => k,
            Ok(None) => {
                #[cfg(feature = "diagnostics")]
                log.line("F2 received");
                continue;
            }
            Err(e) => {
                log.line(&format!("keyboard error: {:?}", e.status()));
                return e.status();
            }
        };
        msg = "";
        if menu.handle(input) {
            log.line("menu exit");
            return Status::SUCCESS;
        }
        if menu.page == Page::Options && menu.current().is_some_and(|i| i.name == "Windows Setup") {
            msg = if windows().is_some() {
                "Windows returned"
            } else {
                "Windows Boot Manager failed"
            };
            log.line(&format!("Windows Setup: {msg}"));
            menu.page = Page::Images;
            continue;
        }
        if menu.page == Page::Plan {
            let img = menu.current().unwrap();
            log.line(&format!(
                "launch selected: {} ({} bytes)",
                img.name, img.bytes
            ));
            msg = if img.family == Family::Windows {
                "Use --windows with extracted setup"
            } else {
                if let (Some(vol), Some(cat)) = (&mut volume, &data) {
                    linux::launch_data(img, vol, cat.files[menu.selected].1, &mut log)
                } else {
                    linux::launch(img, &mut log)
                }
            };
            log.line(&format!("launch result: {msg}"));
            menu.page = Page::Options;
        }
    }
}
