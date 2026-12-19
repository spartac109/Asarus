#![cfg_attr(windows, windows_subsystem = "windows")]

mod devices;
mod media;
mod terminal;
mod ui;
mod writer;

use eframe::egui;
use media::{Iso, State};
use std::sync::mpsc::{self, Receiver};

struct Target {
    disk: devices::Device,
    state: State,
    images: Result<Vec<Iso>, String>,
}

fn examples() -> Vec<Target> {
    [
        ("Aurora USB", 64, State::Fresh),
        ("Orbit Flash", 128, State::Found("0.0.9".into())),
        ("Nova Drive", 32, State::Broken),
    ]
    .into_iter()
    .map(|(name, gb, state)| Target {
        disk: devices::Device {
            id: "Демо".into(),
            name: name.into(),
            bytes: gb * 1_000_000_000,
            identity: String::new(),
            sector: 512,
            #[cfg(windows)]
            hidden: Vec::new(),
            #[cfg(windows)]
            split: None,
            #[cfg(windows)]
            read_only: false,
            #[cfg(windows)]
            complete: true,
            roots: vec![],
        },
        state,
        images: Ok(vec![
            Iso::new("Windows 11 24H2 x64.iso".into(), 5_740_000_000),
            Iso::new("ubuntu-24.04-desktop-amd64.iso".into(), 6_100_000_000),
            Iso::new("Fedora-Workstation-Live-x86_64.iso".into(), 2_300_000_000),
            Iso::new("Windows 10 22H2 x64.iso".into(), 5_620_000_000),
        ]),
    })
    .collect()
}

#[derive(Clone, Copy, PartialEq)]
enum JobKind {
    Write,
    Check,
    HideBoot,
}

type JobResult = Result<Option<&'static str>, String>;

struct WriteJob {
    kind: JobKind,
    rx: Receiver<JobResult>,
    progress: std::sync::Arc<std::sync::atomic::AtomicU64>,
    total: u64,
    target: String,
    done: Option<JobResult>,
}

#[derive(Default)]
struct App {
    demo: bool,
    targets: Vec<Target>,
    selected: usize,
    pending: Option<Receiver<Result<Vec<Target>, String>>>,
    error: Option<String>,
    boot: Option<terminal::Menu>,
    config: asarus_common::config::Config,
    settings_open: bool,
    settings_note: Option<&'static str>,
    image_path: Option<std::path::PathBuf>,
    image_error: Option<String>,
    install_status: Option<(String, bool)>,
    confirm_write: bool,
    create_usb: bool,
    write: Option<WriteJob>,
}

fn package_dir() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    if cfg!(target_os = "macos") && dir.ends_with("Asarus.app/Contents/MacOS") {
        Some(dir.ancestors().nth(3)?.to_owned())
    } else {
        Some(dir.to_owned())
    }
}

fn find_loader(trace: bool) -> Result<Vec<u8>, String> {
    let mut candidates = Vec::new();
    if let Some(base) = package_dir() {
        candidates.push(base.join(if trace {
            "ASARUS-TRACE.EFI"
        } else {
            "BOOTX64.EFI"
        }));
        candidates.push(base.join(if trace {
            "asarus-boot-trace.efi"
        } else {
            "asarus-boot.efi"
        }));
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join(if trace {
            "target/asarus-boot-trace.efi"
        } else {
            "target/x86_64-unknown-uefi/release/asarus-boot.efi"
        }));
    }
    let Some(path) = candidates.into_iter().find(|p| p.is_file()) else {
        return Err(if trace {
            "Рядом с asarus.exe нет ASARUS-TRACE.EFI".into()
        } else {
            "Рядом с asarus.exe нет BOOTX64.EFI".into()
        });
    };
    let data = std::fs::read(&path).map_err(|e| format!("Не удалось прочитать загрузчик: {e}"))?;
    if data.len() < 1024 || !data.starts_with(b"MZ") {
        return Err("Файл загрузчика повреждён".into());
    }
    Ok(data)
}

impl App {
    fn refresh(&mut self, ctx: &egui::Context) {
        self.create_usb = false;
        self.selected = 0;
        self.error = None;
        self.targets.clear();
        self.pending = None;
        if self.demo {
            self.targets = examples();
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = devices::find().map(|devices| {
                devices
                    .into_iter()
                    .map(|disk| {
                        let state = media::scan(&disk);
                        let images = media::images(&disk.roots).map_err(|e| e.to_string());
                        Target {
                            disk,
                            state,
                            images,
                        }
                    })
                    .collect()
            });
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    fn target_config(&self) -> asarus_common::config::Config {
        self.targets
            .get(self.selected)
            .into_iter()
            .flat_map(|target| target.disk.roots.iter())
            .map(|p| p.join("asarus.json"))
            .chain(self.demo.then(|| std::path::PathBuf::from("asarus.json")))
            .find_map(|path| {
                use std::io::Read;
                if path.is_symlink() || !path.is_file() {
                    return None;
                }
                let mut data = Vec::new();
                std::fs::File::open(path)
                    .ok()?
                    .take(16385)
                    .read_to_end(&mut data)
                    .ok()?;
                asarus_common::config::Config::parse(&data)
            })
            .unwrap_or_default()
    }

    fn preview(&mut self) {
        let config = self.target_config();
        let demo = self.demo;
        if let Some(target) = self.targets.get_mut(self.selected) {
            if demo {
                target.state = State::Found(media::VERSION.into());
            }
            let images = target.images.clone();
            self.boot = Some(terminal::Menu::new(&images, demo, config.clone()));
        }
        self.config = config;
    }

    fn load_settings(&mut self) {
        self.config = self.target_config();
        self.settings_note = None;
    }

    fn save_settings(&mut self) {
        use asarus_common::config::Format;
        if !Format::valid_label(&self.config.format.label) || !self.config.format.compatible() {
            self.settings_note = Some("Проверьте метку тома и совместимость схемы");
            return;
        }
        if !self.demo {
            let root = self.targets.get(self.selected).and_then(|target| {
                match target.disk.roots.as_slice() {
                    [root] => Some(root),
                    [a, b] if a.join("ASARUS.XF").is_file() => Some(b),
                    [a, b] if b.join("ASARUS.XF").is_file() => Some(a),
                    _ => None,
                }
            });
            let Some(root) = root else {
                self.settings_note = Some("Для сохранения нужен один доступный том");
                return;
            };
            self.settings_note = Some(match media::save_config(root, &self.config) {
                Ok(()) => "Файл asarus.json сохранён",
                Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                    "Существующий asarus.json повреждён и не заменён"
                }
                Err(_) => "Ошибка записи. Обновите список устройств.",
            });
        } else {
            self.settings_note = Some("Демо: изменения хранятся только в памяти");
        }
    }

    fn install_to_usb(&mut self) {
        self.install_status = None;
        let Some(target) = self.targets.get(self.selected) else {
            self.install_status = Some(("Накопитель не выбран".into(), true));
            return;
        };
        let roots = &target.disk.roots;
        let marked = roots
            .iter()
            .find(|r| r.join("ASARUS.XF").is_file())
            .map(|p| p.as_path());
        #[cfg(windows)]
        let marked = marked.or_else(|| media::hidden_boot(&target.disk));
        let Some(root) = marked
            .or_else(|| (roots.len() == 1).then(|| roots[0].as_path()))
            .map(std::path::Path::to_path_buf)
        else {
            self.install_status = Some((
                "Том не смонтирован. Назначьте букву флешке в системе.".into(),
                true,
            ));
            return;
        };
        if !matches!(
            self.config.format.target,
            asarus_common::config::TargetSystem::Uefi
                | asarus_common::config::TargetSystem::Both
                | asarus_common::config::TargetSystem::IntelMac
        ) {
            self.install_status = Some(("Для Legacy BIOS нужна запись готового .img".into(), true));
            return;
        }
        if marked.is_none()
            && self.config.format.filesystem == asarus_common::config::Filesystem::Exfat
        {
            self.install_status = Some(("Для Update смонтируйте ASARUS_BOOT (FAT32)".into(), true));
            return;
        }
        if devices::fat_status(&root) != Some(true) {
            self.install_status = Some((
                "Флешка должна быть FAT32. Отформатируйте её или запишите .img".into(),
                true,
            ));
            return;
        }
        let trace = matches!(
            self.config.format.target,
            asarus_common::config::TargetSystem::IntelMac
        );
        let loader = match find_loader(trace) {
            Ok(loader) => loader,
            Err(e) => {
                self.install_status = Some((e, true));
                return;
            }
        };
        if let Err(e) = writer::recheck(&target.disk) {
            self.install_status = Some((e.to_string(), true));
            return;
        }
        let is_split = marked.is_some();
        match media::install_uefi(&root, &loader, trace, &self.config) {
            Ok(()) => {
                if let Some(target) = self.targets.get_mut(self.selected) {
                    target.state = State::Found(media::VERSION.into());
                }
                self.install_status = Some((
                    if is_split {
                        "Готово. ISO храните на exFAT"
                    } else {
                        "Готово. Копируйте образы в папку ISO"
                    }
                    .into(),
                    false,
                ));
            }
            Err(e) => {
                self.install_status = Some((
                    if e.kind() == std::io::ErrorKind::InvalidData {
                        e.to_string()
                    } else {
                        format!("Ошибка установки загрузчика: {e}")
                    },
                    true,
                ));
            }
        }
    }

    fn request_write(&mut self) {
        self.image_error = None;
        let Some(target) = self.targets.get(self.selected) else {
            self.image_error = Some("Накопитель не выбран".into());
            return;
        };
        if matches!(target.state, State::Unknown) {
            self.image_error = Some("Том недоступен. Обновите список устройств.".into());
            return;
        }
        let Some(path) = self.image_path.clone() else {
            return;
        };
        let len = match writer::image_info(&path) {
            Ok(len) => len,
            Err(e) => {
                self.image_error = Some(e.to_string());
                return;
            }
        };
        if len > target.disk.bytes {
            self.image_error = Some("Образ больше выбранного накопителя".into());
            return;
        }
        if let Err(e) = writer::raw_target(&target.disk.id) {
            self.image_error = Some(e.to_string());
            return;
        }
        self.create_usb = false;
        self.confirm_write = true;
    }

    #[cfg(windows)]
    fn volume_job(&mut self, ctx: &egui::Context, kind: JobKind) {
        if self.demo
            || self.write.is_some()
            || !matches!(kind, JobKind::Check if self.confirm_write)
                && !matches!(kind, JobKind::HideBoot if self.settings_open && !self.confirm_write)
        {
            return;
        }
        let Some(target) = self.targets.get(self.selected) else {
            return;
        };
        let disk = target.disk.clone();
        let name = format!("{} · {}", disk.name, disk.id);
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = match kind {
                JobKind::Check => writer::check_access(&disk),
                JobKind::HideBoot => writer::hide_boot(&disk),
                JobKind::Write => unreachable!(),
            }
            .map(|_| None)
            .map_err(|e| e.to_string());
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        self.write = Some(WriteJob {
            kind,
            rx,
            progress: Default::default(),
            total: 0,
            target: name,
            done: None,
        });
        self.confirm_write = false;
    }

    fn start_write(&mut self, ctx: &egui::Context) {
        self.image_error = None;
        let Some(target) = self.targets.get(self.selected) else {
            self.confirm_write = false;
            return;
        };
        if self.demo || !self.confirm_write {
            return;
        }
        let disk = target.disk.clone();
        let cfg = self.config.clone();
        let path = if self.create_usb {
            None
        } else {
            let Some(path) = self.image_path.clone() else {
                self.confirm_write = false;
                return;
            };
            Some(path)
        };
        let total = path
            .as_ref()
            .map_or(1000, |p| writer::image_info(p).unwrap_or(0));
        let capacity = target.disk.bytes;
        let target_name = format!(
            "{}  ·  {:.1} ГБ  ·  {}",
            target.disk.name,
            capacity as f64 / 1e9,
            target.disk.id
        );
        let progress = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let shared = progress.clone();
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = match path {
                Some(path) => writer::write_usb_image(&path, &disk, shared).map(|_| None),
                None => writer::install_split(&disk, &cfg, shared).map(|_| {
                    #[cfg(windows)]
                    if !writer::hide_after_install(&disk) {
                        return Some("Если виден ASARUS_BOOT, скройте его в настройках.");
                    }
                    None
                }),
            }
            .map_err(|e| e.to_string());
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        self.settings_open = false;
        self.write = Some(WriteJob {
            kind: JobKind::Write,
            rx,
            progress,
            total,
            target: target_name,
            done: None,
        });
        self.confirm_write = false;
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if let Some(job) = &mut self.write
            && job.done.is_none()
        {
            match job.rx.try_recv() {
                Ok(result) => job.done = Some(result),
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    job.done = Some(Err("Операция прервана".into()));
                }
            }
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(r) => {
                    self.pending = None;
                    match r {
                        Ok(targets) => {
                            self.targets = targets;
                            self.config = self.target_config();
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.error = Some("Поиск прерван".into());
                }
                Err(mpsc::TryRecvError::Empty) => (),
            }
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::none())
            .show(ctx, |ui| {
                if let Some(menu) = &mut self.boot {
                    if menu.show(ui) {
                        self.boot = None;
                    }
                } else if self.confirm_write {
                    self.confirm_modal(ui);
                } else if self.write.is_some() {
                    self.write_modal(ui);
                } else if self.settings_open {
                    self.settings(ui);
                } else {
                    self.desktop(ui);
                }
            });
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([600., 480.])
            .with_resizable(false)
            .with_maximize_button(false),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "Asarus",
        options,
        Box::new(|cc| {
            ui::fonts(&cc.egui_ctx);
            let boot = std::env::args().any(|s| s == "--boot-demo");
            let mut app = App {
                demo: boot || std::env::args().any(|s| s == "--demo"),
                ..Default::default()
            };
            app.refresh(&cc.egui_ctx);
            if boot {
                app.preview();
            }
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn demo_actions_only_change_virtual_targets() {
        let mut app = App {
            demo: true,
            targets: examples(),
            ..Default::default()
        };
        for (i, action) in ["Install", "Update", "Repair"].iter().enumerate() {
            app.selected = i;
            assert_eq!(app.targets[i].state.action(), *action);
            app.preview();
            assert_eq!(app.targets[i].state, State::Found(media::VERSION.into()));
            assert!(app.boot.is_some());
        }
        let mut read_only = App {
            targets: examples(),
            ..Default::default()
        };
        read_only.preview();
        assert_eq!(read_only.targets[0].state, State::Fresh);
    }
}
