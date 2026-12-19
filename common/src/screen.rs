use crate::{Family, Menu, Page, config::Config};
use alloc::{format, string::String, vec, vec::Vec};
pub const W: usize = 600;
pub const H: usize = 480;
pub const BG: u32 = 0xf3f5fa;
const INK: u32 = 0x1c2130;
const MUTED: u32 = 0x626d83;
const BLUE: u32 = 0x0071ef;
const WHITE: u32 = 0xffffff;
const LINE: u32 = 0xdde2ee;

pub struct Screen(pub Vec<u32>);
fn blend(a: u32, b: u32, k: u32) -> u32 {
    let pair = 0xff00ff;
    ((((a & pair) * (256 - k) + (b & pair) * k) >> 8) & pair)
        | ((((a & 0xff00) * (256 - k) + (b & 0xff00) * k) >> 8) & 0xff00)
}
fn index(ch: char) -> usize {
    match ch {
        ' '..='~' => ch as usize - 32,
        'А'..='я' => 95 + ch as usize - 'А' as usize,
        _ => "Ёё↑↓…·"
            .chars()
            .position(|c| c == ch)
            .map_or(31, |i| 159 + i),
    }
}
fn glyph(ch: char, size: usize) -> &'static [u8] {
    let mut d = &include_bytes!(concat!(env!("OUT_DIR"), "/glyphs.bin"))[..];
    for _ in 0..size * 165 + index(ch) {
        d = &d[5 + usize::from(d[3]) * usize::from(d[4])..];
    }
    d
}
fn width(s: &str, size: usize) -> i32 {
    s.chars().map(|c| glyph(c, size)[0] as i32).sum()
}

impl Screen {
    fn pixel(&mut self, x: i32, y: i32, c: u32, k: u32) {
        if (0..W as i32).contains(&x) && (0..H as i32).contains(&y) {
            let slot = &mut self.0[y as usize * W + x as usize];
            *slot = blend(*slot, c, k);
        }
    }
    fn panel(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, color: u32) {
        for j in 0..h {
            for i in 0..w {
                let dx = (2 * r - (2 * i + 1).min(2 * (w - i) - 1)).max(0);
                let dy = (2 * r - (2 * j + 1).min(2 * (h - j) - 1)).max(0);
                let a = if r == 0 {
                    256
                } else {
                    ((4 * r * r - dx * dx - dy * dy) * 64 / r + 128).clamp(0, 256)
                };
                self.pixel(x + i, y + j, color, a as u32);
            }
        }
    }
    fn text(&mut self, mut x: i32, y: i32, msg: &str, size: usize, c: u32, right: i32) {
        let top = y - [9, 11, 16][size];
        for ch in msg.chars() {
            let g = glyph(ch, size);
            if x + g[0] as i32 > right {
                break;
            }
            for j in 0..g[4] as i32 {
                for i in 0..g[3] as i32 {
                    let k = g[5 + (j * g[3] as i32 + i) as usize] as u32;
                    let a = x + i + g[1] as i8 as i32;
                    let b = top + j + g[2] as i8 as i32;
                    self.pixel(a, b, c, k);
                    self.pixel(a + 1, b, c, k * if size == 0 { 2 } else { 4 } / 6);
                }
            }
            x += g[0] as i32;
        }
    }
    fn icon(&mut self, x: i32, y: i32, family: Family) {
        match family {
            Family::Windows => {
                for i in 0..2 {
                    for j in 0..2 {
                        self.panel(x + i * 10, y + j * 10, 9, 9, 1, BLUE);
                    }
                }
            }
            Family::Linux => {
                self.panel(x, y, 20, 20, 6, INK);
                self.text(x + 2, y + 9, ">", 0, WHITE, x + 18);
                self.panel(x + 10, y + 14, 6, 1, 0, WHITE);
            }
            Family::Other => {
                self.panel(x, y, 20, 20, 10, MUTED);
                self.panel(x + 7, y + 7, 6, 6, 3, WHITE);
            }
        }
    }
    fn logo(&mut self) {
        self.panel(32, 30, 56, 56, 15, 0xc6d6fa);
        self.panel(32, 27, 56, 56, 15, BLUE);
        for j in 0..56 {
            for i in 0..56 {
                let p = &mut self.0[(27 + j) * W + 32 + i];
                if *p == BLUE {
                    *p = blend(0x14adff, 0x3438ee, j as u32 * 4);
                }
            }
        }
        for y in 0..31 {
            for x in 0..38 {
                let d = ((2 * x - 37i32).abs() - y).abs();
                if d <= 6 {
                    self.pixel(41 + x, 39 + y, WHITE, if d == 6 { 135 } else { 256 });
                }
            }
        }
        self.panel(55, 59, 16, 5, 2, WHITE);
    }
}

pub fn draw(m: &Menu, config: &Config, platform: &str, status: &str, preview: bool) -> Screen {
    let mut s = Screen(vec![BG; W * H]);
    s.logo();
    s.text(103, 41, "Asarus", 2, INK, 450);
    s.text(104, 70, "Загрузочное меню", 0, MUTED, 450);
    let tag = if preview {
        "Просмотр"
    } else {
        platform
    };
    let tw = width(tag, 0) + 30;
    s.panel(568 - tw, 40, tw, 30, 15, 0xe2ecff);
    s.text(583 - tw, 55, tag, 0, 0x085ec4, 568);
    let images = m.page == Page::Images;
    let heading = if images {
        "Выберите образ"
    } else if m.page == Page::Plan {
        "Параметры запуска"
    } else {
        "Настройки образа"
    };
    s.text(33, 118, heading, 1, INK, 465);
    if images && !m.images.is_empty() {
        let indicator = format!("{} из {}", m.selected + 1, m.images.len());
        s.text(566 - width(&indicator, 0), 118, &indicator, 0, MUTED, 568);
    }
    s.panel(31, 143, 538, 232, 16, LINE);
    s.panel(32, 144, 536, 230, 15, WHITE);
    if images {
        if m.images.is_empty() {
            s.text(64, 224, "На носителе нет ISO", 1, INK, 550);
            s.text(
                64,
                260,
                if preview {
                    "Перетащите ISO сюда для просмотра параметров."
                } else {
                    "Добавьте файлы в корень или в папку ISO."
                },
                0,
                MUTED,
                552,
            );
        }
        for (i, img) in m.images.iter().enumerate().skip(m.selected / 4 * 4).take(4) {
            let y = 154 + (i % 4) as i32 * 53;
            let active = i == m.selected;
            if active {
                s.panel(41, y, 518, 51, 11, 0xe6f0ff);
            } else if i % 4 != 0 && i != m.selected + 1 {
                s.panel(55, y - 1, 489, 1, 0, LINE);
            }
            s.icon(57, y + 15, img.family);
            let name = img.name.rsplit('/').next().unwrap_or(&img.name);
            let size = if img.name == "Windows Setup" {
                "".into()
            } else if !config.show_sizes {
                String::new()
            } else if img.bytes < 1_000_000_000 {
                format!("{} МБ", img.bytes / 1_000_000)
            } else {
                format!(
                    "{}.{:01} ГБ",
                    img.bytes / 1_000_000_000,
                    img.bytes / 100_000_000 % 10
                )
            };
            let end = 542 - width(&size, 0);
            let mut clipped = String::new();
            let mut x = 94;
            for ch in name.chars() {
                x += i32::from(glyph(ch, 0)[0]);
                if x > end - 25 {
                    clipped.push('…');
                    break;
                }
                clipped.push(ch);
            }
            s.text(
                93,
                y + 25,
                &clipped,
                0,
                if active { 0x005fcf } else { INK },
                end - 4,
            );
            s.text(
                end,
                y + 25,
                &size,
                0,
                if active { 0x005fcf } else { MUTED },
                550,
            );
        }
    } else if let Some(iso) = m.current() {
        s.text(51, 172, &iso.name, 0, INK, 550);
        s.panel(50, 198, 498, 1, 0, LINE);
        if iso.options().is_empty() {
            s.text(55, 241, "Нет дополнительных параметров", 0, MUTED, 550);
        }
        for (i, label) in iso.options().iter().enumerate() {
            let y = 205 + i as i32 * 54;
            if m.cursor == i && m.page == Page::Options {
                s.panel(41, y, 518, 50, 11, 0xe6f0ff);
            }
            s.text(55, y + 24, label, 0, INK, 487);
            let on = iso.flags[i];
            s.panel(499, y + 12, 44, 25, 13, if on { BLUE } else { 0xc1c7d3 });
            s.panel(if on { 520 } else { 502 }, y + 15, 19, 19, 10, WHITE);
        }
    }
    let primary = match m.page {
        Page::Images if m.current().is_some_and(|i| i.name == "Windows Setup") => "Запустить",
        Page::Images => "Далее",
        Page::Options => {
            if preview {
                "OK"
            } else {
                "Загрузить"
            }
        }
        Page::Plan => "К списку",
    };
    if m.page == Page::Options
        && m.current()
            .is_some_and(|img| m.cursor == img.options().len())
    {
        s.panel(405, 399, 168, 58, 29, 0xb2d3ff);
    }
    s.panel(
        410,
        404,
        158,
        48,
        24,
        if m.images.is_empty() { MUTED } else { BLUE },
    );
    s.text(489 - width(primary, 1) / 2, 427, primary, 1, WHITE, 560);
    if status.is_empty() {
        s.text(
            33,
            415,
            if images {
                "Стрелки  Выбор      Enter  Далее"
            } else if m.page == Page::Plan {
                "Предпросмотр без запуска ОС"
            } else {
                "Пробел  Изменить      Enter  Выбрать"
            },
            0,
            INK,
            405,
        );
    } else {
        s.text(33, 415, status, 0, 0xa63a18, 405);
    }
    s.text(
        33,
        442,
        if images {
            "Esc  Выход      F2  Сменить тему"
        } else {
            "Esc  Назад"
        },
        0,
        MUTED,
        406,
    );
    s
}

/// Prefer whole pixels. On 1280x800 and similar modes a 3:2 resize
/// makes the text larger while keeping both edges of the menu visible.
pub fn uefi_scale(w: usize, h: usize) -> (usize, usize) {
    let scale = (w / W).min(h / H).clamp(1, 4);
    if scale == 1 && w >= W * 3 / 2 && h >= H * 3 / 2 {
        (3, 2)
    } else {
        (scale, 1)
    }
}

#[test]
fn fit_uefi_menu() {
    for (w, h, expected) in [
        (800, 600, (1, 1)),
        (1024, 768, (3, 2)),
        (1280, 800, (3, 2)),
        (1920, 1080, (2, 1)),
        (2560, 1600, (3, 1)),
        (3840, 2160, (4, 1)),
    ] {
        let (n, d) = uefi_scale(w, h);
        assert_eq!((n, d), expected);
        assert!(W * n / d <= w && H * n / d <= h);
    }
}
