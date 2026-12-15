//! Saving a message's file, from its menu, the picked message's keys or the
//! viewer: to the downloads folder, or where the desktop's chooser says. It's
//! fetched from WhatsApp first when it isn't here yet, and copied off the UI
//! thread.

use crate::app::App;
use crate::bridge::Msg;
use crate::ui::local;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};

/// Where a save goes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum To {
    Downloads,
    /// The downloads folder, opened after.
    Reveal,
    /// Wherever the file chooser says.
    Ask,
}

/// A save asked for and not finished.
pub struct Pending {
    chat: String,
    id: String,
    ask: bool,
    reveal: bool,
    /// The file is here: it's being copied, or the chooser is open.
    started: bool,
}

pub struct Saves {
    dir: PathBuf,
    pending: Vec<Pending>,
    /// Where each message's file went in the downloads folder, by (chat, id).
    done: HashMap<(String, String), PathBuf>,
}

impl Default for Saves {
    fn default() -> Saves {
        Saves { dir: downloads_dir(), pending: Vec::new(), done: HashMap::new() }
    }
}

/// A save over: where it went, None when the chooser was cancelled.
pub struct Saved {
    chat: String,
    id: String,
    ask: bool,
    res: Result<Option<PathBuf>, String>,
}

/// Whether the message has a file to save; yours, once it's sent.
pub fn savable(m: &Msg) -> bool {
    m.media.is_some() && m.place.is_none() && !m.unavailable && !(m.from_me && m.status == 0)
}

impl App {
    /// Saves the message's file, downloaded first if it has to be. The
    /// downloads folder gets it once: asked again, it only says where it is.
    pub(crate) fn save_media(&mut self, chat: &str, id: &str, to: To) {
        let (ask, reveal) = (to == To::Ask, to == To::Reveal);
        if !ask {
            let key = (chat.to_string(), id.to_string());
            if let Some(path) = self.saves.done.get(&key).filter(|p| p.exists()).cloned() {
                return self.tell_saved(&path, reveal);
            }
        }
        match self.saves.pending.iter_mut().find(|p| p.chat == chat && p.id == id && p.ask == ask) {
            Some(p) => {
                p.reveal |= reveal;
                if p.started {
                    return;
                }
            }
            None => self.saves.pending.push(Pending { chat: chat.into(), id: id.into(), ask, reveal, started: false }),
        }
        if self.media_file(chat, id).is_some() {
            return self.start_saves(chat, id);
        }
        self.cmd(serde_json::json!({"c": "download", "chat": chat, "id": id}));
        self.note(tr!("Downloading…"));
    }

    /// The message's file downloaded (or not): the saves waiting for it go on.
    pub(crate) fn save_arrived(&mut self, chat: &str, id: &str, error: &str) {
        if error.is_empty() {
            return self.start_saves(chat, id);
        }
        let before = self.saves.pending.len();
        self.saves.pending.retain(|p| p.started || p.chat != chat || p.id != id);
        if self.saves.pending.len() < before {
            self.note(error);
        }
    }

    fn start_saves(&mut self, chat: &str, id: &str) {
        let file = self.media_file(chat, id);
        let m = self.msgs.get(chat).and_then(|l| l.iter().find(|m| m.id == id));
        let (Some(file), Some(m)) = (file, m) else {
            // Deleted meanwhile.
            return self.saves.pending.retain(|p| p.started || p.chat != chat || p.id != id);
        };
        let (file, name) = (PathBuf::from(&file), file_name(m, &file));
        for p in self.saves.pending.iter_mut().filter(|p| p.chat == chat && p.id == id && !p.started) {
            p.started = true;
            let (tx, ask) = (self.tx.clone(), p.ask);
            let (chat, id, dir, file, name) = (p.chat.clone(), p.id.clone(), self.saves.dir.clone(), file.clone(), name.clone());
            std::thread::spawn(move || {
                let failed = |e: Error| tr!("couldn't save: {e}", e = e);
                let res = if ask {
                    crate::attach::choose_save(&dir.join(name)).and_then(|to| match to {
                        Some(to) => copy_to(&file, &to).map(|()| Some(to)).map_err(failed),
                        None => Ok(None),
                    })
                } else {
                    copy_into(&file, &dir, &name).map(Some).map_err(failed)
                };
                let _ = tx.send(crate::Ev::Saved(Saved { chat, id, ask, res }));
            });
        }
    }

    pub(crate) fn on_saved(&mut self, s: Saved) {
        let at = self.saves.pending.iter().position(|p| p.chat == s.chat && p.id == s.id && p.ask == s.ask);
        // Signed out meanwhile: it was the last account's.
        let Some(at) = at else { return };
        let reveal = self.saves.pending.remove(at).reveal;
        match s.res {
            Ok(Some(path)) => {
                self.tell_saved(&path, reveal);
                if !s.ask {
                    self.saves.done.insert((s.chat, s.id), path);
                }
            }
            Ok(None) => {}
            Err(e) => self.note(e),
        }
    }

    fn tell_saved(&mut self, path: &Path, reveal: bool) {
        if let Some(dir) = path.parent().filter(|_| reveal) {
            crate::links::open(&dir.to_string_lossy());
        }
        self.note(tr!("Saved to {path}", path = pretty(path)));
    }
}

/// What the file is saved as: a document by its own name, the rest as
/// WhatsApp Web names them. `file` is where it's cached.
fn file_name(m: &Msg, file: &str) -> String {
    let ext = Path::new(file).extension().and_then(|e| e.to_str()).unwrap_or("bin");
    let md = m.media.as_ref();
    if let Some(name) = md.and_then(|md| clean(&md.name)) {
        // "bin" is only the cache's word for a type it doesn't know.
        return if Path::new(&name).extension().is_some() || ext == "bin" { name } else { format!("{name}.{ext}") };
    }
    let kind = match md.map(|md| md.kind.as_str()) {
        Some("video") => tr!("Video"),
        Some("sticker") => tr!("Sticker"),
        Some("audio") => tr!("Audio"),
        Some("document") => tr!("Document"),
        _ => tr!("Image"),
    };
    format!("WhatsApp {kind} {}.{ext}", local(m.ts).format(tr!("filename.datetime")))
}

/// The most of a name that's kept, in bytes: file systems take 255, and a
/// " (1)" may follow.
const NAME_MAX: usize = 200;

/// A name its sender gave, made safe for a file of ours: no folders, not
/// hidden, no control characters nor the ones that turn the writing around
/// (they can hide what the extension is). None when nothing's left.
fn clean(name: &str) -> Option<String> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let turns = |c: char| matches!(c, '\u{200e}' | '\u{200f}' | '\u{061c}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let base: String = base.chars().filter(|&c| !c.is_control() && !turns(c)).collect();
    let base = base.trim_start_matches(|c: char| c == '.' || c.is_whitespace()).trim_end();
    if base.len() <= NAME_MAX {
        return (!base.is_empty()).then(|| base.to_string());
    }
    let (stem, ext) = split(base);
    let ext = if ext.len() <= 20 { ext } else { "" };
    let mut end = (NAME_MAX - ext.len()).min(stem.len());
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    Some(format!("{}{ext}", &stem[..end]))
}

/// A name and its extension, the dot with it.
fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    }
}

/// Into `dir` as `name`, else `name (1)`…: never over another file.
fn copy_into(from: &Path, dir: &Path, name: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let (stem, ext) = split(name);
    let mut n = 0;
    loop {
        let path = dir.join(if n == 0 { name.to_string() } else { format!("{stem} ({n}){ext}") });
        match copy_new(from, &path) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => n += 1,
            res => return res.map(|()| path),
        }
    }
}

/// To `to`, over what's there (the chooser asked). Whole or not at all, and
/// safe when `to` is the cached file itself.
fn copy_to(from: &Path, to: &Path) -> std::io::Result<()> {
    let dir = to.parent().ok_or(ErrorKind::InvalidInput)?;
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let part = dir.join(format!(".whatstui-{}-{nanos}.part", std::process::id()));
    copy_new(from, &part)?;
    std::fs::rename(&part, to).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })
}

/// To a file that isn't there yet; AlreadyExists when it is. A copy and not
/// a link: what's edited there mustn't change the chat's own.
fn copy_new(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut input = File::open(from)?;
    let mut out = OpenOptions::new().write(true).create_new(true).open(to)?;
    std::io::copy(&mut input, &mut out).map(drop).inspect_err(|_| {
        let _ = std::fs::remove_file(to);
    })
}

/// `$XDG_DOWNLOAD_DIR`, as `xdg-user-dirs` records it, else `~/Downloads`,
/// as slick finds it.
fn downloads_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    let config = std::env::var("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|_| Path::new(&home).join(".config"));
    let from_file = std::fs::read_to_string(config.join("user-dirs.dirs")).ok().and_then(|text| {
        text.lines().find_map(|l| {
            let v = l.trim().strip_prefix("XDG_DOWNLOAD_DIR=")?.trim_matches('"');
            Some(v.replace("$HOME", &home))
        })
    });
    std::env::var("XDG_DOWNLOAD_DIR")
        .ok()
        .or(from_file)
        .filter(|d| !d.is_empty() && d.trim_end_matches('/') != home.trim_end_matches('/'))
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(&home).join("Downloads"))
}

/// `~/Downloads/a.jpg`, for the note.
fn pretty(p: &Path) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    match p.strip_prefix(&home) {
        Ok(rest) if !home.is_empty() => format!("~/{}", rest.display()),
        _ => p.display().to_string(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    /// A folder of the test's own, gone with it.
    pub(crate) struct Dir(pub PathBuf);

    impl Dir {
        pub(crate) fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("whatstui-test-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }

        pub(crate) fn file(&self, name: &str, body: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, body).unwrap();
            path
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl Saves {
        pub(crate) fn into_dir(dir: &Path) -> Saves {
            Saves { dir: dir.to_path_buf(), pending: Vec::new(), done: HashMap::new() }
        }

        /// Each pending save's message and whether it asks where to.
        pub(crate) fn waiting(&self) -> Vec<(&str, bool)> {
            self.pending.iter().map(|p| (p.id.as_str(), p.ask)).collect()
        }
    }

    fn msg(kind: &str, name: &str) -> Msg {
        serde_json::from_value(json!({
            "chat": "a", "id": "1", "sender": "x@s.whatsapp.net", "sender_name": "X", "from_me": false, "ts": 1, "text": "", "status": 0,
            "media": {"kind": kind, "name": name},
        }))
        .unwrap()
    }

    #[test]
    fn a_document_keeps_its_name() {
        assert_eq!(file_name(&msg("document", "Contrato nº 3.pdf"), "/c/x.pdf"), "Contrato nº 3.pdf");
        // The sender's extension, whatever the cache's is.
        assert_eq!(file_name(&msg("document", "notes.md"), "/c/x.bin"), "notes.md");
        assert_eq!(file_name(&msg("document", "invoice"), "/c/x.pdf"), "invoice.pdf");
        assert_eq!(file_name(&msg("document", "LICENSE"), "/c/x.bin"), "LICENSE");
    }

    #[test]
    fn the_rest_get_a_dated_name() {
        for (kind, ext) in [("image", "jpg"), ("audio", "ogg"), ("document", "pdf")] {
            let name = file_name(&msg(kind, ""), &format!("/c/x.{ext}"));
            assert!(name.starts_with("WhatsApp ") && name.ends_with(&format!(".{ext}")), "{name}");
            assert!(!name.contains('/'), "{name}");
        }
    }

    #[test]
    fn a_senders_name_stays_in_the_folder() {
        assert_eq!(clean("../../.bashrc").as_deref(), Some("bashrc"));
        assert_eq!(clean("/etc/passwd").as_deref(), Some("passwd"));
        assert_eq!(clean("C:\\temp\\a.txt").as_deref(), Some("a.txt"));
        assert_eq!(clean("a\n\u{1b}[2Jb\0.txt").as_deref(), Some("a[2Jb.txt"));
        assert_eq!(clean("photo\u{202e}gpj.exe").as_deref(), Some("photogpj.exe"));
        assert_eq!(clean(". .bashrc").as_deref(), Some("bashrc"));
        for nothing in ["", "..", "a/", " . ", ". .", ". ..", "\u{202e}"] {
            assert_eq!(clean(nothing), None, "{nothing:?}");
        }
        let long = clean(&format!("{}.pdf", "ã".repeat(300))).unwrap();
        assert!(long.len() <= NAME_MAX && long.ends_with("ã.pdf"), "{long}");
    }

    #[test]
    fn what_can_be_saved() {
        let mut m = msg("image", "");
        assert!(savable(&m));
        m.from_me = true;
        assert!(!savable(&m), "still being sent");
        m.status = 1;
        assert!(savable(&m));
        m.unavailable = true;
        assert!(!savable(&m));
        m.unavailable = false;
        m.media = None;
        assert!(!savable(&m));
    }

    #[test]
    fn never_over_another_file() {
        let dir = Dir::new("never-over");
        let from = dir.file("cached", "new");
        let there = dir.file("a.pdf", "old");
        std::os::unix::fs::symlink(dir.0.join("nowhere"), dir.0.join("a (1).pdf")).unwrap();
        let path = copy_into(&from, &dir.0, "a.pdf").unwrap();
        assert_eq!(path, dir.0.join("a (2).pdf"));
        assert_eq!(std::fs::read_to_string(there).unwrap(), "old");
        assert!(!dir.0.join("nowhere").exists());
        // Its own file: edited, the cached one stays.
        std::fs::write(&path, "edited").unwrap();
        assert_eq!(std::fs::read_to_string(from).unwrap(), "new");
    }

    #[test]
    fn a_chosen_file_is_replaced_whole() {
        let dir = Dir::new("replaced");
        let from = dir.file("cached", "new");
        let to = dir.file("a.pdf", "something longer");
        copy_to(&from, &to).unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "new");
        // The cached file itself, or another name of it.
        copy_to(&from, &from).unwrap();
        assert_eq!(std::fs::read_to_string(&from).unwrap(), "new");
        assert!(copy_to(&dir.0.join("gone"), &to).is_err());
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "new");
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 2, "nothing left behind");
    }
}
