use super::ui::{area, click, rgb};
use asarus_common::{Input, Iso, Menu as Model, Page};
use asarus_common::{
    config::{Config, Theme},
    screen,
};
use eframe::egui::*;
const BG: Color32 = rgb(15, 20, 28);
const ACTIVE: Color32 = rgb(128, 239, 183);
const FG: Color32 = rgb(227, 232, 241);
const DIM: Color32 = rgb(150, 166, 188);

pub struct Menu {
    model: Model,
    cfg: Config,
    texture: Option<TextureHandle>,
    error: bool,
    demo: bool,
}

fn line(p: &Painter, x: f32, y: f32, s: impl ToString, c: Color32, size: f32) {
    p.text(
        pos2(x, y),
        Align2::LEFT_CENTER,
        s,
        FontId::monospace(size),
        c,
    );
}

fn row(ui: &mut Ui, n: usize, active: bool, label: &str, detail: &str) -> bool {
    let y = 148. + n as f32 * 44.;
    let r = area(23., y - 19., 554., 38.);
    let response = click(ui, r, ("row", n));
    let p = ui.painter();
    if active || response.hovered() {
        p.rect_filled(r, 4., if active { ACTIVE } else { rgb(39, 50, 64) });
    }
    let c = if active { BG } else { FG };
    if active {
        line(p, 34., y, ">", BG, 17.);
    }
    let clip = p.with_clip_rect(area(
        53.,
        y - 19.,
        if detail.is_empty() { 510. } else { 420. },
        38.,
    ));
    line(&clip, 56., y, label, c, 16.);
    p.text(
        pos2(562., y),
        Align2::RIGHT_CENTER,
        detail,
        FontId::monospace(14.),
        if active { BG } else { DIM },
    );
    response.clicked()
}

impl Menu {
    pub fn new(images: &Result<Vec<Iso>, String>, demo: bool, cfg: Config) -> Self {
        let mut model = Model {
            images: images.clone().unwrap_or_default(),
            ..Default::default()
        };
        cfg.apply(&mut model);
        Self {
            model,
            cfg,
            texture: None,
            error: images.is_err(),
            demo,
        }
    }

    pub fn show(&mut self, ui: &mut Ui) -> bool {
        if ui.input(|i| i.key_pressed(Key::F2)) {
            self.cfg.theme = if self.cfg.theme == Theme::Gui {
                Theme::Cli
            } else {
                Theme::Gui
            };
            self.texture = None;
        }
        if self.cfg.theme == Theme::Cli {
            return self.cli(ui);
        }
        let m = &mut self.model;
        let mut input = ui.input(|i| {
            [
                (Key::ArrowUp, Input::Up),
                (Key::ArrowDown, Input::Down),
                (Key::Escape, Input::Esc),
                (Key::Enter, Input::Enter),
                (Key::Space, Input::Space),
            ]
            .into_iter()
            .find_map(|(key, v)| i.key_pressed(key).then_some(v))
        });

        if m.page == Page::Images {
            let count = m.images.len();
            ui.input(|i| {
                for f in &i.raw.dropped_files {
                    if let Some(path) = &f.path
                        && path
                            .extension()
                            .is_some_and(|s| s.eq_ignore_ascii_case("iso"))
                        && let Ok(meta) = path.metadata()
                        && meta.is_file()
                    {
                        m.selected = m.images.len();
                        m.images.push(Iso::new(
                            path.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned(),
                            meta.len(),
                        ));
                    }
                }
            });

            if count != m.images.len() {
                self.texture = None;
            }
            let start = m.selected / 4 * 4;
            for i in start..(start + 4).min(m.images.len()) {
                if click(
                    ui,
                    area(41., 154. + (i - start) as f32 * 53., 518., 51.),
                    ("iso", i),
                )
                .clicked()
                {
                    m.selected = i;
                    input = Some(Input::Enter);
                }
            }
        } else if m.page == Page::Options {
            for i in 0..m.current().unwrap().options().len() {
                if click(
                    ui,
                    area(41., 205. + i as f32 * 54., 518., 50.),
                    ("option", i),
                )
                .clicked()
                {
                    m.cursor = i;
                    input = Some(Input::Space);
                }
            }
        }
        if click(ui, area(410., 404., 158., 48.), "next").clicked() {
            if m.page == Page::Options {
                m.cursor = m.current().unwrap().options().len();
            }
            input = Some(Input::Enter);
        }
        if click(ui, area(26., 428., 100., 36.), "exit").clicked() {
            input = Some(Input::Esc);
        }
        if let Some(k) = input {
            self.texture = None;
            if m.handle(k) {
                return true;
            }
        }
        let tex = self.texture.get_or_insert_with(|| {
            let status = if self.error {
                "Не удалось прочитать каталог"
            } else {
                ""
            };
            let pixels = screen::draw(m, &self.cfg, "", status, true);
            let mut img = ColorImage::new([600, 480], Color32::WHITE);
            for (slot, p) in img.pixels.iter_mut().zip(pixels.0) {
                *slot = rgb((p >> 16) as u8, (p >> 8) as u8, p as u8);
            }
            ui.ctx().load_texture("boot", img, TextureOptions::LINEAR)
        });
        ui.painter().image(
            tex.id(),
            area(0., 0., 600., 480.),
            area(0., 0., 1., 1.),
            Color32::WHITE,
        );
        false
    }

    fn cli(&mut self, ui: &mut Ui) -> bool {
        let p = ui.painter().clone();
        p.rect_filled(ui.max_rect(), 0., BG);
        line(&p, 29., 34., "asarus", ACTIVE, 21.);
        line(&p, 111., 34., "/ uefi-x64", DIM, 16.);
        line(
            &p,
            453.,
            34.,
            if self.demo { "[ DEMO ]" } else { "[ PREVIEW ]" },
            ACTIVE,
            15.,
        );
        for y in [67., 401.] {
            p.line_segment([pos2(29., y), pos2(571., y)], (1., rgb(49, 61, 78)));
        }
        let m = &mut self.model;
        let mut input = ui.input(|i| {
            [
                (Key::ArrowUp, Input::Up),
                (Key::ArrowDown, Input::Down),
                (Key::Escape, Input::Esc),
                (Key::Enter, Input::Enter),
                (Key::Space, Input::Space),
            ]
            .into_iter()
            .find_map(|(key, v)| i.key_pressed(key).then_some(v))
        });
        let back = click(ui, area(461., 414., 120., 45.), "back");
        if back.clicked() {
            input = Some(Input::Esc);
        }
        line(
            &p,
            475.,
            437.,
            "Esc Назад",
            if back.hovered() { ACTIVE } else { DIM },
            16.,
        );
        if m.page == Page::Images {
            line(&p, 29., 98., "$ Выберите ISO", FG, 18.);
            if m.images.is_empty() {
                line(
                    &p,
                    29.,
                    162.,
                    if self.error {
                        "Не удалось прочитать каталог."
                    } else {
                        "Образы ISO не найдены."
                    },
                    DIM,
                    16.,
                );
                line(
                    &p,
                    29.,
                    204.,
                    "Перетащите ISO в окно для проверки меню.",
                    DIM,
                    16.,
                );
            } else {
                line(
                    &p,
                    470.,
                    98.,
                    format!("{:02} / {:02}", m.selected + 1, m.images.len()),
                    DIM,
                    15.,
                );
                let start = m.selected / 5 * 5;
                for (i, img) in m.images.iter().enumerate().skip(start).take(5) {
                    if row(
                        ui,
                        i - start,
                        i == m.selected,
                        &img.name,
                        &if self.cfg.show_sizes {
                            format!("{:.2} ГБ", img.bytes as f64 / 1e9)
                        } else {
                            String::new()
                        },
                    ) {
                        m.selected = i;
                        input = Some(Input::Enter);
                    }
                }
                line(&p, 29., 437., "↑↓ Выбор    Enter Параметры", DIM, 16.);
            }
            line(&p, 29., 370., "Предпросмотр  /  без запуска ОС", DIM, 14.);
            ui.input(|i| {
                for f in &i.raw.dropped_files {
                    if let Some(path) = &f.path
                        && path
                            .extension()
                            .is_some_and(|s| s.eq_ignore_ascii_case("iso"))
                        && let Ok(meta) = path.metadata()
                        && meta.is_file()
                    {
                        m.selected = m.images.len();
                        m.images.push(Iso::new(
                            path.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned(),
                            meta.len(),
                        ));
                    }
                }
            });
        } else if let Some(img) = m.images.get(m.selected) {
            line(
                &p.with_clip_rect(area(26., 74., 545., 48.)),
                29.,
                98.,
                format!("$ {}", img.name),
                FG,
                17.,
            );
            let options = img.options();
            for (i, label) in options.iter().enumerate() {
                let s = format!("[{}]  {}", if img.flags[i] { "x" } else { " " }, label);
                if m.page == Page::Options {
                    if row(ui, i, m.cursor == i, &s, "") {
                        m.cursor = i;
                        input = Some(Input::Space);
                    }
                } else {
                    line(
                        &p,
                        30.,
                        149. + i as f32 * 38.,
                        s,
                        if img.flags[i] { ACTIVE } else { DIM },
                        16.,
                    );
                }
            }
            if m.page == Page::Options {
                if row(ui, options.len(), m.cursor == options.len(), "[ OK ]", "") {
                    m.cursor = options.len();
                    input = Some(Input::Enter);
                }
                line(
                    &p,
                    29.,
                    370.,
                    if options.is_empty() {
                        "Тип образа неизвестен. Параметров нет."
                    } else {
                        "Профиль определён по имени файла."
                    },
                    DIM,
                    14.,
                );
                line(&p, 29., 437., "↑↓ Выбор    Пробел / Enter", DIM, 16.);
            } else {
                line(&p, 29., 290., "План загрузки готов.", ACTIVE, 17.);
                line(&p, 29., 326., "Запуск ISO пока не реализован.", FG, 16.);
                line(&p, 29., 353., "Настройки не применены к системе.", DIM, 15.);
                line(&p, 29., 437., "Enter К списку ISO", DIM, 16.);
                if click(ui, area(23., 415., 238., 44.), "list").clicked() {
                    input = Some(Input::Enter);
                }
            }
        }
        if let Some(key) = input {
            ui.ctx().request_repaint();
            return m.handle(key);
        }
        false
    }
}
