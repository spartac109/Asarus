use super::{App, JobKind, State, media::VERSION};
use eframe::egui::*;
const INK: Color32 = rgb(28, 33, 48);
const MUTED: Color32 = rgb(101, 110, 131);
const BLUE: Color32 = rgb(0, 113, 239);
const LINE: Color32 = rgb(222, 226, 236);
const WHITE: Color32 = Color32::WHITE;
pub const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub fn fonts(ctx: &Context) {
    let mut def = FontDefinitions::default();
    for (family, paths) in [
        (
            FontFamily::Proportional,
            [
                "C:/Windows/Fonts/segoeui.ttf",
                "/System/Library/Fonts/Supplemental/Arial.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            ],
        ),
        (
            FontFamily::Monospace,
            [
                "C:/Windows/Fonts/consola.ttf",
                "/System/Library/Fonts/Supplemental/Courier New.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            ],
        ),
        (
            FontFamily::Name("heading".into()),
            [
                "C:/Windows/Fonts/seguisb.ttf",
                "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            ],
        ),
    ] {
        let fallback = def.families[&FontFamily::Proportional].clone();
        let fonts = def.families.entry(family).or_insert(fallback);
        if let Some((name, data)) = paths
            .iter()
            .find_map(|s| std::fs::read(s).ok().map(|d| (*s, d)))
        {
            def.font_data
                .insert(name.into(), FontData::from_owned(data).into());
            fonts.insert(0, name.into());
        }
    }
    ctx.set_fonts(def);
    ctx.set_visuals(Visuals::light());
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
}

pub fn area(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
fn text(p: &Painter, x: f32, y: f32, s: impl ToString, size: f32, color: Color32) {
    p.text(
        pos2(x, y),
        Align2::LEFT_CENTER,
        s,
        FontId::proportional(size),
        color,
    );
}
fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("heading".into()))
}
fn heading(p: &Painter, x: f32, y: f32, s: &str, size: f32) {
    p.text(pos2(x, y), Align2::LEFT_CENTER, s, bold(size), INK);
}

pub fn click(ui: &mut Ui, r: Rect, id: impl std::hash::Hash) -> Response {
    ui.interact(r, ui.make_persistent_id(id), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
}

fn card(p: &Painter, r: Rect, hover: bool) {
    p.rect_filled(r.translate(vec2(0., 2.)), 15., Color32::from_black_alpha(7));
    p.rect(
        r,
        15.,
        WHITE,
        Stroke::new(1_f32, if hover { BLUE } else { LINE }),
    );
}

fn logo(p: &Painter) {
    let r = area(32., 28., 56., 56.);
    p.rect_filled(r.translate(vec2(0., 3.)), 15., rgb(193, 214, 255));
    p.rect_filled(r, 15., BLUE);
    for i in 0..56 {
        let y = i as f32;
        let dy = (14.5 - y.min(55. - y)).max(0.);
        let d = 15. - (225. - dy * dy).sqrt();
        p.line_segment(
            [pos2(32. + d, 28.5 + y), pos2(88. - d, 28.5 + y)],
            (1., rgb(24 + i / 3, 164 - i * 2, 255 - i / 4)),
        );
    }
    p.add(Shape::line(
        vec![pos2(44., 70.), pos2(59.8, 40.), pos2(76., 70.)],
        Stroke::new(6_f32, WHITE),
    ));
    p.line_segment([pos2(57., 62.), pos2(70., 62.)], (5., WHITE));
    p.circle_filled(pos2(56., 62.), 2.5, WHITE);
}

fn drive(p: &Painter, x: f32, y: f32) {
    p.rect(
        area(x + 2., y + 10., 42., 24.),
        5.,
        rgb(155, 165, 182),
        (1., rgb(134, 143, 155)),
    );
    p.rect(
        area(x + 2., y + 4., 42., 23.),
        5.,
        rgb(228, 233, 242),
        (1., rgb(176, 184, 200)),
    );
    p.line_segment([pos2(x + 6., y + 6.), pos2(x + 40., y + 6.)], (1., WHITE));
    p.line_segment([pos2(x + 9., y + 30.), pos2(x + 23., y + 30.)], (1.6, INK));
    p.circle_filled(pos2(x + 37., y + 30.), 1.6, rgb(68, 255, 164));
}

impl App {
    pub fn desktop(&mut self, ui: &mut Ui) {
        if !self.demo && self.write.is_none() {
            let dropped: Vec<std::path::PathBuf> = ui.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .filter_map(|f| f.path.clone())
                    .collect()
            });
            for path in dropped {
                if path
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("img"))
                {
                    match crate::writer::image_info(&path) {
                        Ok(_) => {
                            self.image_path = Some(path);
                            self.image_error = None;
                        }
                        Err(e) => self.image_error = Some(e.to_string()),
                    }
                }
            }
        }
        let p = ui.painter().clone();
        p.rect_filled(ui.max_rect(), 0., rgb(243, 245, 250));
        logo(&p);
        heading(&p, 103., 42., "Asarus", 26.);
        text(&p, 104., 71., "Мультизагрузочная флешка", 14., MUTED);
        let settings = click(ui, area(338., 34., 112., 44.), "settings");
        text(
            &p,
            350.,
            55.,
            "Настройки",
            14.,
            if settings.hovered() { INK } else { BLUE },
        );
        if settings.clicked() {
            self.load_settings();
            self.settings_open = true;
            ui.ctx().request_repaint();
            return;
        }
        let toggle = click(ui, area(462., 34., 106., 44.), "demo");
        text(&p, 469., 55., "Демо", 14., INK);
        p.rect_filled(
            area(523., 42., 45., 26.),
            13.,
            if self.demo { BLUE } else { rgb(193, 199, 211) },
        );
        p.circle_filled(pos2(if self.demo { 555. } else { 536. }, 55.), 10., WHITE);
        if toggle.clicked() {
            self.demo = !self.demo;
            self.refresh(ui.ctx());
        }
        heading(&p, 33., 121., "USB-накопитель", 15.);
        let reload =
            click(ui, area(530., 103., 38., 34.), "refresh").on_hover_text("Обновить список");
        let reload_color = if reload.hovered() { INK } else { BLUE };
        let center = pos2(550., 120.);
        let points = (0..30)
            .map(|i| center + Vec2::angled(i as f32 * 0.174 - 0.35) * 7.)
            .collect();
        p.add(Shape::line(points, (1.8, reload_color)));
        p.add(Shape::line(
            vec![
                center + vec2(-3., -11.),
                center + vec2(1., -7.),
                center + vec2(-3., -3.),
            ],
            (1.7, reload_color),
        ));
        if reload.clicked() && self.pending.is_none() {
            self.refresh(ui.ctx());
        }
        let select_rect = area(32., 144., 536., 76.);
        let picker = click(ui, select_rect, "usb-picker");
        card(&p, select_rect, picker.hovered());
        drive(&p, 48., 163.);
        let target = self.targets.get(self.selected);
        let title = if let Some(t) = target {
            &t.disk.name
        } else if self.pending.is_some() {
            "Поиск устройств…"
        } else if self.error.is_some() {
            "Поиск недоступен"
        } else {
            "Нет USB-накопителей"
        };
        let sub = if let Some(t) = target {
            let root = if self.demo {
                "Виртуальный накопитель".into()
            } else {
                format!(
                    "{}   {}",
                    t.disk.id,
                    t.disk
                        .roots
                        .first()
                        .map_or(String::new(), |p| p.display().to_string())
                )
            };
            format!("{:.1} ГБ    ·    {}", t.disk.bytes as f64 / 1e9, root)
        } else if let Some(e) = &self.error {
            e.lines().next().unwrap_or("Ошибка доступа").to_string()
        } else {
            "Подключите флешку или включите деморежим".into()
        };
        let clipped = p.with_clip_rect(area(103., 146., 408., 70.));
        heading(&clipped, 108., 169., title, 17.);
        text(&clipped, 108., 194., sub, 14., MUTED);
        for (y, s) in [(177., -1.), (187., 1.)] {
            p.add(Shape::line(
                vec![
                    pos2(523., y - 3. * s),
                    pos2(528., y + 2. * s),
                    pos2(533., y - 3. * s),
                ],
                (1.7, MUTED),
            ));
        }
        let details = area(32., 237., 536., 128.);
        card(&p, details, false);
        let status = match target.map(|t| &t.state) {
            Some(State::Fresh) => "Метка не найдена".into(),
            Some(State::Broken) => "Требуется восстановление".into(),
            Some(State::Found(v)) => format!("Asarus {v}"),
            Some(State::Unknown) => "Не удалось определить".into(),
            None => "—".into(),
        };
        for (i, (k, v)) in [
            ("На носителе", status),
            ("Версия приложения", format!("Asarus {VERSION}")),
            (
                "Целевая система",
                match self.config.format.target {
                    asarus_common::config::TargetSystem::Bios => "Legacy BIOS",
                    asarus_common::config::TargetSystem::Uefi => "UEFI x64",
                    asarus_common::config::TargetSystem::Both => "UEFI x64 и Legacy BIOS",
                    asarus_common::config::TargetSystem::IntelMac => "Intel Mac · UEFI x64",
                }
                .into(),
            ),
        ]
        .iter()
        .enumerate()
        {
            let y = 259. + i as f32 * 42.;
            text(&p, 51., y, k, 15., MUTED);
            p.text(pos2(549., y), Align2::RIGHT_CENTER, v, bold(15.), INK);
            if i < 2 {
                p.line_segment([pos2(51., y + 21.), pos2(549., y + 21.)], (1., LINE));
            }
        }
        let label = if self.demo {
            target.map_or("Install", |t| t.state.action())
        } else if self.image_path.is_some() && target.is_some() {
            "Записать"
        } else {
            target.map_or("Просмотр", |t| match t.state {
                State::Unknown => "Просмотр",
                _ => t.state.action(),
            })
        };
        let run_rect = area(411., 397., 157., 48.);
        let run = click(ui, run_rect, "preview");
        let enabled = target.is_some();
        p.rect_filled(
            run_rect,
            24.,
            if !enabled {
                rgb(180, 191, 211)
            } else if run.hovered() {
                rgb(0, 93, 208)
            } else {
                BLUE
            },
        );
        p.text(
            run_rect.center(),
            Align2::CENTER_CENTER,
            label,
            bold(17.),
            WHITE,
        );
        if self.demo {
            heading(&p, 33., 409., "Демонстрация", 15.);
            text(
                &p,
                33.,
                433.,
                "Данные изменятся только в памяти.",
                14.,
                MUTED,
            );
        } else if let Some(t) = target {
            let action = match t.state {
                State::Fresh => "Install",
                State::Found(_) => "Update",
                State::Broken => "Repair",
                State::Unknown => "Том недоступен",
            };
            let mode = if self.image_path.is_some() || self.install_status.is_some() {
                if self.image_path.is_some() {
                    "запись образа"
                } else {
                    "установка UEFI"
                }
            } else {
                "установка UEFI"
            };
            heading(&p, 33., 409., &format!("{action}   ·   {mode}"), 15.);
            let clipped = p.with_clip_rect(area(31., 422., 372., 24.));
            if let Some((msg, is_error)) = &self.install_status {
                let status_click = click(ui, area(31., 422., 372., 24.), "install-status");
                text(
                    &clipped,
                    33.,
                    433.,
                    msg,
                    14.,
                    if *is_error {
                        rgb(166, 58, 24)
                    } else if status_click.hovered() {
                        INK
                    } else {
                        BLUE
                    },
                );
                if status_click.on_hover_text(msg).clicked() {
                    self.install_status = None;
                }
            } else {
                let pick = click(ui, area(31., 422., 372., 24.), "pick-image");
                let chosen = self
                    .image_path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|s| s.to_string_lossy().into_owned());
                let link_label = if let Some(err) = &self.image_error {
                    err.clone()
                } else if let Some(name) = chosen {
                    format!("Заменить: {name}")
                } else {
                    "или записать готовый .img…".into()
                };
                text(
                    &clipped,
                    33.,
                    433.,
                    link_label,
                    14.,
                    if self.image_error.is_some() {
                        rgb(166, 58, 24)
                    } else if pick.hovered() {
                        INK
                    } else {
                        BLUE
                    },
                );
                if pick.clicked() && self.write.is_none() {
                    match crate::writer::pick_image() {
                        Ok(Some(path)) => match crate::writer::image_info(&path) {
                            Ok(_) => {
                                self.image_path = Some(path);
                                self.image_error = None;
                                self.install_status = None;
                            }
                            Err(e) => self.image_error = Some(e.to_string()),
                        },
                        Ok(None) => (),
                        Err(e) => self.image_error = Some(e),
                    }
                }
            }
        } else {
            text(&p, 33., 423., "Предпросмотр без записи на USB", 14., MUTED);
        }
        let previous = self.selected;
        let popup_id = picker.id.with("list");
        if picker.clicked() && enabled {
            ui.memory_mut(|m| m.toggle_popup(popup_id));
        }
        popup::popup_below_widget(
            ui,
            popup_id,
            &picker,
            PopupCloseBehavior::CloseOnClick,
            |ui| {
                ui.set_width(521.);
                ScrollArea::vertical().max_height(182.).show(ui, |ui| {
                    for (i, t) in self.targets.iter().enumerate() {
                        let s = format!(
                            "{}    ·    {:.1} ГБ    ·    {}    ·    {}",
                            t.disk.name,
                            t.disk.bytes as f64 / 1e9,
                            t.disk.id,
                            t.state.action()
                        );
                        if ui
                            .add_sized(
                                [515., 38.],
                                SelectableLabel::new(
                                    self.selected == i,
                                    RichText::new(s).size(15.),
                                ),
                            )
                            .clicked()
                        {
                            self.selected = i;
                            self.install_status = None;
                            self.image_error = None;
                        }
                    }
                });
            },
        );
        if previous != self.selected {
            self.config = self.target_config();
            return;
        }
        if enabled && run.clicked() {
            if self.demo {
                self.preview();
            } else if self.image_path.is_some() {
                self.request_write();
            } else if self
                .targets
                .get(self.selected)
                .is_some_and(|t| matches!(t.state, State::Unknown))
            {
                self.preview();
            } else {
                self.install_to_usb();
            }
        }
    }

    pub fn confirm_modal(&mut self, ui: &mut Ui) {
        let p = ui.painter().clone();
        p.rect_filled(ui.max_rect(), 0., rgb(243, 245, 250));
        card(
            &p,
            area(68., 96., 464., if cfg!(windows) { 346. } else { 292. }),
            true,
        );
        #[cfg(windows)]
        if ui
            .put(
                area(96., 389., 408., 35.),
                Button::new("Проверить доступ без записи"),
            )
            .on_hover_text(
                "Открыть диск и кратко проверить блокировку томов. Разметка и файлы сохранятся.",
            )
            .clicked()
        {
            self.volume_job(ui.ctx(), JobKind::Check);
            return;
        }
        heading(
            &p,
            96.,
            130.,
            if self.create_usb {
                "Переразметить USB?"
            } else {
                "Записать образ на USB?"
            },
            18.,
        );
        let target = self.targets.get(self.selected);
        let target_name = target.map_or("—", |t| t.disk.name.as_str());
        let target_info = target.map_or(String::new(), |t| {
            format!("{:.1} ГБ  ·  {}", t.disk.bytes as f64 / 1e9, t.disk.id)
        });
        text(
            &p,
            96.,
            168.,
            format!("Накопитель: {target_name}"),
            14.,
            INK,
        );
        text(&p, 96., 192., target_info, 14., MUTED);
        let file = self
            .image_path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let len = self
            .image_path
            .as_ref()
            .and_then(|p| crate::writer::image_info(p).ok())
            .unwrap_or(0);
        let clip = p.with_clip_rect(area(96., 214., 408., 52.));
        text(
            &clip,
            96.,
            228.,
            if self.create_usb {
                format!("{:?} · FAT32 (512 МиБ) + exFAT", self.config.format.scheme)
            } else {
                format!("Образ: {file}")
            },
            14.,
            INK,
        );
        text(
            &clip,
            96.,
            250.,
            if self.create_usb {
                format!(
                    "{} · для ISO — всё оставшееся место",
                    self.config.format.label
                )
            } else {
                format!("{:.2} ГБ", len as f64 / 1e9)
            },
            14.,
            MUTED,
        );
        text(
            &p,
            96.,
            286.,
            "Все данные и разделы будут уничтожены.",
            14.,
            rgb(166, 58, 24),
        );
        text(
            &p,
            96.,
            308.,
            "Проверьте, что выбрана именно запасная USB-флешка.",
            13.,
            MUTED,
        );
        let cancel = click(ui, area(96., 330., 150., 44.), "write-cancel");
        p.rect_filled(
            area(96., 330., 150., 44.),
            22.,
            if cancel.hovered() {
                rgb(222, 230, 244)
            } else {
                rgb(235, 239, 247)
            },
        );
        p.text(
            pos2(171., 352.),
            Align2::CENTER_CENTER,
            "Отмена",
            bold(15.),
            INK,
        );
        let confirm = click(ui, area(354., 330., 150., 44.), "write-confirm");
        p.rect_filled(
            area(354., 330., 150., 44.),
            22.,
            if confirm.hovered() {
                rgb(0, 93, 208)
            } else {
                BLUE
            },
        );
        p.text(
            pos2(429., 352.),
            Align2::CENTER_CENTER,
            "Записать",
            bold(15.),
            WHITE,
        );
        if cancel.clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
            self.confirm_write = false;
        }
        if confirm.clicked() && self.confirm_write {
            self.start_write(ui.ctx());
        }
    }

    pub fn write_modal(&mut self, ui: &mut Ui) {
        let Some(job) = self.write.as_ref() else {
            return;
        };
        let target = job.target.clone();
        let total = job.total;
        let done_bytes = job
            .progress
            .load(std::sync::atomic::Ordering::Relaxed)
            .min(total);
        let done = job.done.clone();
        let p = ui.painter().clone();
        p.rect_filled(ui.max_rect(), 0., rgb(243, 245, 250));
        let failed = matches!(done, Some(Err(_)));
        let bottom = if failed { 440. } else { 368. };
        card(&p, area(68., 112., 464., bottom - 112.), false);
        let title = match &done {
            None if job.kind == JobKind::HideBoot => "Скрываю ASARUS_BOOT…",
            Some(Ok(_)) if job.kind == JobKind::HideBoot => "ASARUS_BOOT скрыт",
            Some(Err(_)) if job.kind == JobKind::HideBoot => "Не удалось скрыть ASARUS_BOOT",
            None if job.kind == JobKind::Check => "Проверка доступа…",
            Some(Ok(_)) if job.kind == JobKind::Check => "Доступ есть",
            Some(Err(_)) if job.kind == JobKind::Check => "Не удалось получить доступ",
            None if self.create_usb => "Создание разделов…",
            None => "Запись образа…",
            Some(Ok(_)) if self.create_usb => "Флешка подготовлена",
            Some(Ok(_)) => "Образ записан",
            Some(Err(_)) => "Ошибка записи",
        };
        heading(&p, 96., 144., title, 18.);
        let clip = p.with_clip_rect(area(96., 166., 408., 50.));
        text(&clip, 96., 180., target, 14., INK);
        text(
            &clip,
            96.,
            204.,
            if job.kind == JobKind::HideBoot {
                "Снятие буквы в Проводнике без форматирования".into()
            } else if job.kind == JobKind::Check {
                "Проверка без записи и переразметки".into()
            } else if self.create_usb {
                "FAT32 + exFAT".into()
            } else {
                format!(
                    "{:.1} / {:.1} МБ",
                    done_bytes as f64 / 1e6,
                    total as f64 / 1e6
                )
            },
            14.,
            MUTED,
        );
        if job.kind == JobKind::Write {
            let bar = area(96., 228., 408., 14.);
            p.rect_filled(bar, 7., rgb(222, 226, 236));
            let fraction = if total == 0 {
                0.
            } else {
                (done_bytes as f64 / total as f64).clamp(0., 1.)
            };
            if fraction > 0. {
                p.rect_filled(
                    area(96., 228., (408. * fraction as f32).max(14.), 14.),
                    7.,
                    BLUE,
                );
            }
            p.text(
                pos2(489., 262.),
                Align2::CENTER_CENTER,
                format!("{:.0}%", fraction * 100.),
                bold(15.),
                INK,
            );
        } else {
            p.line_segment([pos2(96., 235.), pos2(504., 235.)], (1., LINE));
        }
        match &done {
            None => {
                text(
                    &p,
                    96.,
                    292.,
                    if job.kind == JobKind::HideBoot {
                        "Проверяю загрузочный раздел и том с ISO…"
                    } else if job.kind == JobKind::Check {
                        "Проверяю диск и блокировку томов…"
                    } else {
                        "Не отключайте накопитель до завершения записи."
                    },
                    14.,
                    rgb(166, 58, 24),
                );
            }
            Some(Ok(note)) => {
                text(
                    &p,
                    96.,
                    292.,
                    if let Some(message) = note {
                        message
                    } else if job.kind == JobKind::HideBoot {
                        "Буква снята. Том с ISO остался доступен."
                    } else if job.kind == JobKind::Check {
                        "Диск и тома доступны. Запись не выполнялась."
                    } else if self.create_usb {
                        "Подключите USB заново и скопируйте ISO на exFAT."
                    } else {
                        "Можно извлечь накопитель и проверить загрузку."
                    },
                    14.,
                    MUTED,
                );
            }
            Some(Err(msg)) => {
                ui.allocate_new_ui(
                    UiBuilder::new().max_rect(area(96., 257., 408., 119.)),
                    |ui| {
                        ScrollArea::vertical().max_height(119.).show(ui, |ui| {
                            ui.add(
                                Label::new(RichText::new(msg).size(14.).color(rgb(166, 58, 24)))
                                    .wrap()
                                    .selectable(true),
                            );
                        });
                    },
                );
                if ui
                    .put(
                        area(96., 390., 195., 35.),
                        Button::new("Скопировать ошибку"),
                    )
                    .clicked()
                {
                    ui.ctx().copy_text(msg.clone());
                }
            }
        }
        if done.is_some() {
            let close = click(ui, area(327., bottom - 50., 150., 44.), "write-close");
            p.rect_filled(
                area(327., bottom - 50., 150., 44.),
                22.,
                if close.hovered() {
                    rgb(0, 93, 208)
                } else {
                    BLUE
                },
            );
            p.text(
                pos2(402., bottom - 28.),
                Align2::CENTER_CENTER,
                "Закрыть",
                bold(15.),
                WHITE,
            );
            if close.clicked() {
                if job.kind == JobKind::Check {
                    self.write = None;
                    return;
                }
                if job.kind == JobKind::HideBoot {
                    self.write = None;
                    if done.is_some_and(|r| r.is_ok()) {
                        self.settings_open = false;
                        self.refresh(ui.ctx());
                    }
                    return;
                }
                let ok = matches!(done, Some(Ok(_)));
                self.write = None;
                self.image_error = None;
                if ok {
                    self.image_path = None;
                }
                self.refresh(ui.ctx());
            }
        }
    }

    pub fn settings(&mut self, ui: &mut Ui) {
        use asarus_common::config::{Filesystem, Format, Scheme, TargetSystem};
        let p = ui.painter().clone();
        p.rect_filled(ui.max_rect(), 0., rgb(243, 245, 250));
        logo(&p);
        heading(&p, 103., 42., "Asarus", 26.);
        text(&p, 104., 71., "Параметры записи", 14., MUTED);
        let back = click(ui, area(484., 34., 84., 42.), "settings-back");
        text(
            &p,
            508.,
            55.,
            "Назад",
            14.,
            if back.hovered() { INK } else { BLUE },
        );
        if back.clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
            self.settings_open = false;
            ui.ctx().request_repaint();
            return;
        }
        let card_rect = area(32., 102., 536., 306.);
        card(&p, card_rect, false);

        let mut changed = false;
        let row_y = |row: usize| 127. + row as f32 * 44.;
        for (i, (key, value)) in [
            ("Схема разделов", ""),
            ("Целевая система", ""),
            ("Файловая система", ""),
            ("Метка тома", ""),
            ("Размер кластера", ""),
            (
                if self.config.format.filesystem == Filesystem::Exfat {
                    "Новая разметка USB"
                } else {
                    "Быстрое форматирование"
                },
                "",
            ),
        ]
        .iter()
        .enumerate()
        {
            let y = row_y(i);
            text(&p, 51., y, key, 14., MUTED);
            let _ = value;
            if i < 5 {
                p.line_segment([pos2(51., y + 22.), pos2(549., y + 22.)], (1., LINE));
            }
        }

        let scheme_index = match self.config.format.scheme {
            Scheme::Mbr => 0,
            Scheme::Gpt => 1,
        };
        if let Some(i) = segments(
            ui,
            &p,
            "scheme",
            549.,
            row_y(0),
            &["MBR", "GPT"],
            Some(scheme_index),
            168.,
        ) {
            let next = if i == 0 { Scheme::Mbr } else { Scheme::Gpt };
            if next != self.config.format.scheme {
                self.config.format.scheme = next;
                if next == Scheme::Mbr && self.config.format.target == TargetSystem::IntelMac {
                    self.config.format.target = TargetSystem::Both;
                }
                if next == Scheme::Gpt
                    && matches!(
                        self.config.format.target,
                        TargetSystem::Bios | TargetSystem::Both
                    )
                {
                    self.config.format.target = TargetSystem::Uefi;
                }
                changed = true;
            }
        }

        let target_index = match self.config.format.target {
            TargetSystem::Bios => 0,
            TargetSystem::Uefi => 1,
            TargetSystem::Both => 2,
            TargetSystem::IntelMac => 3,
        };
        if let Some(i) = segments(
            ui,
            &p,
            "target",
            549.,
            row_y(1),
            &["BIOS", "UEFI", "Обе", "Intel Mac"],
            Some(target_index),
            260.,
        ) {
            let (next, scheme) = match i {
                0 => (TargetSystem::Bios, Some(Scheme::Mbr)),
                1 => (TargetSystem::Uefi, None),
                2 => (TargetSystem::Both, Some(Scheme::Mbr)),
                _ => (TargetSystem::IntelMac, Some(Scheme::Gpt)),
            };
            if next != self.config.format.target {
                self.config.format.target = next;
                if let Some(scheme) = scheme {
                    self.config.format.scheme = scheme;
                }
                changed = true;
            }
        }

        if let Some(i) = segments(
            ui,
            &p,
            "filesystem",
            549.,
            row_y(2),
            &["FAT32", "FAT32 + exFAT"],
            Some(usize::from(
                self.config.format.filesystem == Filesystem::Exfat,
            )),
            260.,
        ) {
            self.config.format.filesystem = if i == 0 {
                Filesystem::Fat32
            } else {
                Filesystem::Exfat
            };
            self.config.format.cluster_size = 0;
            self.config.format.quick_format = true;
            changed = true;
        }
        let split = self.config.format.filesystem == Filesystem::Exfat;
        let input_rect = area(421., row_y(3) - 14., 128., 28.);
        p.rect(
            input_rect,
            7.,
            WHITE,
            Stroke::new(1_f32, rgb(206, 213, 226)),
        );
        let edit = ui.put(
            area(429., row_y(3) - 11., 112., 22.),
            TextEdit::singleline(&mut self.config.format.label)
                .frame(false)
                .char_limit(11)
                .text_color(INK)
                .desired_width(108.),
        );
        if edit.changed() {
            self.config.format.label = self
                .config
                .format
                .label
                .to_ascii_uppercase()
                .chars()
                .filter(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == ' ' || *c == '_')
                .take(11)
                .collect();
            changed = true;
        }

        if split {
            text(
                &p,
                330.,
                row_y(4),
                "Авто · FAT32 4 КБ, exFAT 128 КБ",
                14.,
                INK,
            );
            let rect = area(365., row_y(5) - 15., 184., 30.);
            let create = click(ui, rect, "create-usb");
            p.rect_filled(
                rect,
                15.,
                if create.hovered() {
                    rgb(255, 215, 209)
                } else {
                    rgb(255, 235, 230)
                },
            );
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Создать разделы…",
                bold(14.),
                rgb(166, 58, 24),
            );
            if create.clicked() {
                self.settings_note = if self.demo {
                    Some("В деморежиме запись отключена")
                } else if self.targets.get(self.selected).is_none() {
                    Some("Сначала выберите USB")
                } else if !Format::valid_label(&self.config.format.label) {
                    Some("Проверьте метку тома")
                } else {
                    self.create_usb = true;
                    self.confirm_write = true;
                    None
                };
            }
        } else {
            let cluster_values = [0u32, 512, 4096, 32768];
            let cluster_index = cluster_values
                .iter()
                .position(|v| *v == self.config.format.cluster_size)
                .unwrap_or(0);
            if let Some(i) = segments(
                ui,
                &p,
                "cluster",
                549.,
                row_y(4),
                &["Авто", "512 Б", "4 КБ", "32 КБ"],
                Some(cluster_index),
                260.,
            ) {
                if cluster_values[i] != self.config.format.cluster_size {
                    self.config.format.cluster_size = cluster_values[i];
                    changed = true;
                }
            }

            let quick = click(ui, area(499., row_y(5) - 14., 50., 28.), "quick");
            p.rect_filled(
                area(501., row_y(5) - 13., 46., 26.),
                13.,
                if self.config.format.quick_format {
                    BLUE
                } else {
                    rgb(193, 199, 211)
                },
            );
            p.circle_filled(
                pos2(
                    if self.config.format.quick_format {
                        534.
                    } else {
                        514.
                    },
                    row_y(5),
                ),
                10.,
                WHITE,
            );
            if quick.clicked() {
                self.config.format.quick_format = !self.config.format.quick_format;
                changed = true;
            }
        }
        if changed {
            self.settings_note = None;
        }

        #[cfg(windows)]
        if !self.demo
            && let Some(target) = self.targets.get(self.selected)
            && let Some(root) = target.disk.visible_boot()
            && matches!(target.state, State::Found(_))
        {
            let button = click(ui, area(45., 366., 500., 35.), "hide-boot");
            text(
                &p,
                51.,
                384.,
                format!("Скрыть ASARUS_BOOT ({}) в Проводнике", root.display()),
                14.,
                if button.hovered() { INK } else { BLUE },
            );
            if button
                .on_hover_text("Снять только букву загрузочного тома. Файлы останутся на месте.")
                .clicked()
            {
                self.volume_job(ui.ctx(), JobKind::HideBoot);
            }
        }

        let save_rect = area(411., 404., 158., 48.);
        let save = click(ui, save_rect, "settings-save");
        p.rect_filled(
            save_rect,
            24.,
            if save.hovered() {
                rgb(0, 93, 208)
            } else {
                BLUE
            },
        );
        p.text(
            save_rect.center(),
            Align2::CENTER_CENTER,
            "Сохранить",
            bold(17.),
            WHITE,
        );
        let note = self.settings_note.unwrap_or(if self.demo {
            "Демо: изменения хранятся только в памяти"
        } else if split {
            "Создание разделов удалит все данные"
        } else {
            "Схема, метка и кластер сохраняются в asarus.json"
        });
        let note_p = p.with_clip_rect(area(33., 415., 368., 36.));
        let color = if self.settings_note.is_some() {
            INK
        } else {
            MUTED
        };
        text(&note_p, 33., 433., note, 14., color);
        if save.clicked() {
            if !Format::valid_label(&self.config.format.label) {
                self.settings_note = Some("Метка: 1–11 символов A–Z, 0–9, пробел или _");
            } else {
                if !self.demo
                    && self.target_config().format.filesystem != self.config.format.filesystem
                {
                    self.settings_note = Some("Сохранение не меняет разметку USB");
                } else {
                    self.save_settings();
                }
            }
            ui.ctx().request_repaint();
        }

        if !self.config.format.compatible() {
            let warn = p.with_clip_rect(area(33., 98., 536., 20.));
            text(
                &warn,
                33.,
                104.,
                "Схема несовместима с целевой системой",
                13.,
                rgb(166, 58, 24),
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn segments(
    ui: &mut Ui,
    p: &Painter,
    id: &'static str,
    right: f32,
    y: f32,
    labels: &[&str],
    selected: Option<usize>,
    width: f32,
) -> Option<usize> {
    let left = right - width;
    let width_each = width / labels.len() as f32;
    p.rect_filled(area(left, y - 14., width, 28.), 14., rgb(235, 239, 247));
    let mut result = None;
    for (i, label) in labels.iter().enumerate() {
        let seg = area(
            left + i as f32 * width_each + 2.,
            y - 12.,
            width_each - 4.,
            24.,
        );
        let r = click(ui, seg, (id, i));
        let on = selected == Some(i);
        if on {
            p.rect_filled(seg, 12., BLUE);
        } else if r.hovered() {
            p.rect_filled(seg, 12., rgb(222, 230, 244));
        }
        p.text(
            pos2(left + (i as f32 + 0.5) * width_each, y),
            Align2::CENTER_CENTER,
            *label,
            if on {
                bold(13.)
            } else {
                FontId::proportional(13.)
            },
            if on { WHITE } else { INK },
        );
        if r.clicked() {
            result = Some(i);
        }
    }
    result
}
