use crate::{Family, Menu};
use alloc::string::String;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Default, Debug, PartialEq, Copy, Clone)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Gui,
    Cli,
}

#[derive(Serialize, Deserialize, Default, Debug, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Linux {
    pub nomodeset: bool,
    pub verbose: bool,
    pub toram: bool,
}

#[derive(Serialize, Deserialize, Default, Debug, PartialEq, Copy, Clone)]
#[serde(rename_all = "lowercase")]
pub enum Scheme {
    #[default]
    Mbr,
    Gpt,
}

#[derive(Serialize, Deserialize, Default, Debug, PartialEq, Copy, Clone)]
#[serde(rename_all = "snake_case")]
pub enum TargetSystem {
    Bios,
    Uefi,
    #[default]
    Both,
    IntelMac,
}

#[derive(Serialize, Deserialize, Default, Debug, PartialEq, Copy, Clone)]
#[serde(rename_all = "lowercase")]
pub enum Filesystem {
    #[default]
    Fat32,
    Exfat,
}

fn default_label() -> String {
    String::from("ASARUS")
}
fn default_true() -> bool {
    true
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Format {
    pub scheme: Scheme,
    pub target: TargetSystem,
    pub filesystem: Filesystem,
    pub cluster_size: u32,
    #[serde(default = "default_label")]
    pub label: String,
    #[serde(default = "default_true")]
    pub quick_format: bool,
}

impl Default for Format {
    fn default() -> Self {
        Self {
            scheme: Scheme::Mbr,
            target: TargetSystem::Both,
            filesystem: Filesystem::Fat32,
            cluster_size: 0,
            label: default_label(),
            quick_format: true,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub theme: Theme,
    pub default_iso: String,
    pub show_sizes: bool,
    pub linux: Linux,
    pub format: Format,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: Theme::Gui,
            default_iso: String::new(),
            show_sizes: true,
            linux: Linux::default(),
            format: Format::default(),
        }
    }
}

impl Format {
    pub fn valid_label(label: &str) -> bool {
        !label.is_empty()
            && label.len() <= 11
            && label
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b' ' || b == b'_')
    }
    pub fn valid_cluster(size: u32) -> bool {
        matches!(size, 0 | 512 | 4096 | 32768)
    }
    pub fn compatible(&self) -> bool {
        !(matches!(self.target, TargetSystem::Bios) && self.scheme == Scheme::Gpt
            || matches!(self.target, TargetSystem::IntelMac) && self.scheme == Scheme::Mbr)
    }
    pub fn padded_label(&self) -> [u8; 11] {
        let mut out = [b' '; 11];
        for (slot, b) in out.iter_mut().zip(self.label.bytes()) {
            *slot = b;
        }
        out
    }
}

impl Config {
    pub fn parse(data: &[u8]) -> Option<Self> {
        if data.len() > 16384 {
            return None;
        }
        let cfg: Self =
            serde_json::from_slice(data.strip_prefix(&[239, 187, 191]).unwrap_or(data)).ok()?;
        (cfg.format.compatible()
            && Format::valid_label(&cfg.format.label)
            && Format::valid_cluster(cfg.format.cluster_size))
        .then_some(cfg)
    }
    pub fn apply(&self, m: &mut Menu) {
        for (i, img) in m.images.iter_mut().enumerate() {
            if !self.default_iso.is_empty()
                && img
                    .name
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .eq_ignore_ascii_case(&self.default_iso)
            {
                m.selected = i;
            }
            if img.family == Family::Linux {
                img.flags = [self.linux.nomodeset, self.linux.verbose, self.linux.toram];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_and_overrides() {
        let sample = Config::parse(include_bytes!("../../asarus.json")).unwrap();
        assert_eq!(sample.theme, Theme::Gui);
        assert_eq!(sample.format, Format::default());
        let cfg = Config::parse(
            br#"{"theme":"cli","default_iso":"testlinux.iso","linux":{"nomodeset":true},
                "format":{"scheme":"gpt","target":"intel_mac","cluster_size":4096,"label":"MY USB"}}"#,
        )
        .unwrap();
        assert_eq!(cfg.theme, Theme::Cli);
        assert_eq!(cfg.format.scheme, Scheme::Gpt);
        assert_eq!(cfg.format.target, TargetSystem::IntelMac);
        assert_eq!(&cfg.format.padded_label(), b"MY USB     ");
        let mut m = Menu::default();
        m.images.push(crate::Iso::new("win11.iso".into(), 1));
        m.images
            .push(crate::Iso::new("/ISO/TestLinux.iso".into(), 1));
        cfg.apply(&mut m);
        assert_eq!(m.selected, 1);
        assert!(m.images[1].flags[0]);
        assert!(!m.images[0].flags[0]);
        assert!(Config::parse(br#"{"theme":"typo"}"#).is_none());
        assert!(Config::parse(&[32; 16385]).is_none());
        assert!(Config::parse(br#"{"format":{"label":"lower"}}"#).is_none());
        assert!(Config::parse(br#"{"format":{"cluster_size":1024}}"#).is_none());
        assert!(Config::parse(br#"{"format":{"scheme":"gpt","target":"bios"}}"#).is_none());
        assert!(Config::parse(br#"{"format":{"scheme":"mbr","target":"intel_mac"}}"#).is_none());
        assert!(Config::parse(br#"{"format":{"filesystem":"ntfs"}}"#).is_none());
        let partial = Config::parse(br#"{"format":{"label":"TEST"}}"#).unwrap();
        assert_eq!(partial.format.label, "TEST");
        assert_eq!(partial.format.scheme, Scheme::Mbr);
        assert_eq!(partial.format.target, TargetSystem::Both);
        assert_eq!(partial.format.cluster_size, 0);
        assert!(partial.format.quick_format);
    }
}
