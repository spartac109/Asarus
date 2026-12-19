#![no_std]

extern crate alloc;
pub mod config;
pub mod exfat;
pub mod iso9660;
pub mod screen;
use alloc::{string::String, vec::Vec};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Family {
    Windows,
    Linux,
    Other,
}

#[derive(Clone, Debug)]
pub struct Iso {
    pub name: String,
    pub bytes: u64,
    pub family: Family,
    pub flags: [bool; 3],
}

impl Iso {
    pub fn new(name: String, bytes: u64) -> Self {
        let lower = name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&name)
            .to_ascii_lowercase();
        let family = if ["windows", "win10", "win11", "win_10", "win_11"]
            .iter()
            .any(|s| lower.contains(s))
        {
            Family::Windows
        } else if [
            "corepure", "tinycore", "linux", "ubuntu", "fedora", "debian", "mint", "manjaro",
            "opensuse", "pop_os", "kali", "cachyos", "archlinux", "archiso",
        ]
        .iter()
        .any(|s| lower.contains(s))
        {
            Family::Linux
        } else {
            Family::Other
        };
        Self {
            name,
            bytes,
            family,
            flags: [false; 3],
        }
    }

    pub fn options(&self) -> &'static [&'static str] {
        match self.family {
            Family::Windows => &[
                "Пропустить проверки TPM и Secure Boot",
                "Разрешить локальную учётную запись",
                "Отключить сбор диагностических данных",
            ],
            Family::Linux => &[
                "Безопасная графика  (nomodeset)",
                "Показать журнал загрузки",
                "Загрузить в память  (toram)",
            ],
            Family::Other => &[],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Page {
    #[default]
    Images,
    Options,
    Plan,
}
#[derive(Clone, Copy)]
pub enum Input {
    Up,
    Down,
    Enter,
    Space,
    Esc,
}

#[derive(Default)]
pub struct Menu {
    pub images: Vec<Iso>,
    pub selected: usize,
    pub cursor: usize,
    pub page: Page,
}

impl Menu {
    pub fn current(&self) -> Option<&Iso> {
        self.images.get(self.selected)
    }

    /// Returns true when the caller should exit the menu.
    pub fn handle(&mut self, input: Input) -> bool {
        use Input::*;
        use Page::*;
        let len = self.images.len();
        let count = self.current().map_or(0, |i| i.options().len());
        match (self.page, input) {
            (Images, Esc) => return true,
            (Options, Esc) | (Plan, Enter) => self.page = Images,
            (Plan, Esc) => self.page = Options,
            (Images, Enter) if len > 0 => {
                self.cursor = 0;
                self.page = Options;
            }
            (Images, Up) if len > 0 => self.selected = (self.selected + len - 1) % len,
            (Images, Down) if len > 0 => self.selected = (self.selected + 1) % len,
            (Options, Up) => self.cursor = (self.cursor + count) % (count + 1),
            (Options, Down) => self.cursor = (self.cursor + 1) % (count + 1),
            (Options, Space | Enter) if self.cursor < count => {
                let flag = &mut self.images[self.selected].flags[self.cursor];
                *flag = !*flag;
            }
            (Options, Enter) => self.page = Plan,
            _ => {}
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Input::*;
    #[test]
    fn empty_menu_can_exit() {
        let mut m = Menu::default();
        for k in [Up, Down, Enter, Space] {
            assert!(!m.handle(k));
        }
        assert_eq!(m.page, Page::Images);
        assert!(m.handle(Esc));
    }
    #[test]
    fn options_are_per_image() {
        let mut m = Menu::default();
        m.images.push(Iso::new("win11.iso".into(), 1));
        m.images.push(Iso::new("ubuntu.iso".into(), 1));
        for k in [Enter, Space, Up, Enter] {
            m.handle(k);
        }
        assert_eq!(m.page, Page::Plan);
        for k in [Enter, Down, Enter, Down, Space, Esc] {
            m.handle(k);
        }
        assert_eq!(m.images[0].flags, [true, false, false]);
        assert_eq!(m.images[1].flags, [false, true, false]);
    }
}
