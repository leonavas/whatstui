//! `~/.config/whatstui/config`, `key = value` lines as slick keeps its
//! own, and the switches the settings dialog flips there.
use std::collections::HashMap;
use std::path::PathBuf;

pub fn path() -> PathBuf {
    crate::bridge::config_dir().join("config")
}

/// A `key = value` line of the config.
pub fn value(key: &str) -> Option<String> {
    let text = std::fs::read_to_string(path()).ok()?;
    text.lines().find_map(|line| {
        let (k, v) = line.split_once('=')?;
        (k.trim() == key).then(|| v.trim().trim_matches('"').to_string()).filter(|v| !v.is_empty())
    })
}

/// Rewrites these keys, keeping every other line as it was; written beside
/// and renamed over.
pub fn set(values: &[(&str, String)]) -> std::io::Result<()> {
    let p = path();
    std::fs::create_dir_all(crate::bridge::config_dir())?;
    let old = std::fs::read_to_string(&p).unwrap_or_default();
    let mut text: String = old
        .lines()
        .filter(|l| !l.split_once('=').is_some_and(|(k, _)| values.iter().any(|(key, _)| k.trim() == *key)))
        .map(|l| format!("{l}\n"))
        .collect();
    for (k, v) in values {
        if !v.is_empty() {
            text.push_str(&format!("{k} = {v}\n"));
        }
    }
    let tmp = p.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, p)
}

/// An on/off setting: its key in the config, its words in the dialog, and
/// what it is when the config doesn't say.
#[derive(Clone, Copy, PartialEq)]
pub struct Opt {
    pub key: &'static str,
    /// The key in the dictionary (`locales/ui/*.tsv`).
    pub label: &'static str,
    pub default: bool,
    pub kind: Kind,
}

/// Whether a setting is an on/off switch or the language picker.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Toggle,
    Language,
}

impl Opt {
    pub fn label(&self) -> &'static str {
        tr!(self.label)
    }
}

pub const PHOTOS: Opt = Opt { key: "sidebar_avatars", label: "Show pictures in the list", default: true, kind: Kind::Toggle };
pub const RECEIPTS: Opt = Opt { key: "read_receipts", label: "Read receipts", default: true, kind: Kind::Toggle };
pub const ENTER_SENDS: Opt = Opt { key: "enter_sends", label: "Enter sends the message", default: true, kind: Kind::Toggle };
pub const TRAY: Opt = Opt { key: "tray", label: "Show the tray icon", default: true, kind: Kind::Toggle };
pub const VIM_MODE: Opt = Opt { key: "vim_mode", label: "Vim mode", default: false, kind: Kind::Toggle };
pub const VIDEO_INLINE: Opt = Opt { key: "video_inline", label: "Play videos in the app", default: true, kind: Kind::Toggle };
/// The interface's language, kept as `language = pt-BR` (or `en`, `es`)
/// rather than true/false; English when the config doesn't say.
pub const LANGUAGE: Opt = Opt { key: crate::i18n::KEY, label: "Interface language", default: true, kind: Kind::Language };
pub const AUTO_UPDATE: Opt = Opt { key: "auto_update", label: "Check for updates automatically", default: true, kind: Kind::Toggle };

/// The settings dialog, top to bottom: a heading over each group's switches.
/// A new setting is a const above and its place here.
pub const SECTIONS: &[(&str, &[Opt])] = &[
    ("Language", &[LANGUAGE]),
    ("Sidebar", &[PHOTOS]),
    ("Chats", &[RECEIPTS]),
    ("Messages", &[ENTER_SENDS, VIM_MODE, VIDEO_INLINE]),
    ("System tray", &[TRAY]),
    ("Updates", &[AUTO_UPDATE]),
];

/// Looking for new versions at start-up and every 6h (`update`); read fresh
/// each time, so the settings switch counts without a restart.
pub fn auto_update() -> bool {
    value(AUTO_UPDATE.key).is_none_or(|v| v != "false")
}

/// The chat list's width as last dragged (`divider`), as slick keeps its own.
pub fn sidebar_width() -> Option<u16> {
    value("sidebar_width")?.parse().ok()
}

/// The chat list dragged down to its pictures.
pub fn sidebar_compact() -> bool {
    value("sidebar_compact").is_some_and(|v| v == "true")
}

/// Every switch, in the dialog's order.
pub fn opts() -> Vec<Opt> {
    SECTIONS.iter().flat_map(|(_, o)| o.iter().copied()).collect()
}

/// The switches as the config had them at start, then as flipped here.
pub struct Settings(HashMap<&'static str, bool>);

impl Settings {
    pub fn load() -> Settings {
        Settings(opts().into_iter().map(|o| (o.key, value(o.key).map_or(o.default, |v| read(o, &v)))).collect())
    }

    pub fn on(&self, o: Opt) -> bool {
        self.0.get(o.key).copied().unwrap_or(o.default)
    }

    /// A switch for a test, the config left alone.
    #[cfg(test)]
    pub fn put(&mut self, o: Opt, on: bool) {
        self.0.insert(o.key, on);
    }

    /// Flips a switch (or cycles the language) here and in the config;
    /// here it stays changed either way.
    pub fn flip(&mut self, o: Opt) -> std::io::Result<()> {
        if o.kind == Kind::Language {
            let code = crate::i18n::next();
            crate::i18n::set_code(code);
            return set(&[(o.key, code.to_string())]);
        }
        let on = !self.on(o);
        self.0.insert(o.key, on);
        set(&[(o.key, on.to_string())])
    }
}

/// A switch's value as the config has it.
fn read(o: Opt, v: &str) -> bool {
    if o.kind == Kind::Language { crate::i18n::known(v) } else { v != "false" }
}
