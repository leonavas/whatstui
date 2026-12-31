//! A message's menu, WhatsApp Web's chevron in the corner of the hovered
//! bubble (or a right-click on it): reply, copy, edit yours, react, forward,
//! download, delete. A reply waits over the message box, one per chat, until sent.
//! Delete goes into selecting messages, a checkbox by each, and asks whether
//! for you or for everyone, the latter only where WhatsApp allows it: your
//! own messages, recent enough, not in the chat with yourself. Forward
//! selects the same way, then asks where to (`forward`).

use crate::app::{App, Focus, Phase};
use crate::bridge::Msg;
use crate::chatmenu::{boxed, separator};
use crate::react::SMILEY;
use crate::save::To;
use crate::ui::{box_corners, display_name, draw_deco, green, name_color, truncate, wrap, BL, CAP_L, CAP_R, TL};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use ratatui::Frame;
use serde_json::json;
use std::collections::HashMap;
use std::io::Write;
use unicode_width::UnicodeWidthStr;

// Nerd Font icons.
const CHEVRON: &str = "\u{f107}";
const REPLY: &str = "\u{f112}";
const COPY: &str = "\u{f0c5}";
const EDIT: &str = "\u{f040}";
const TRASH: &str = "\u{f1f8}";
const CLOSE: &str = "\u{f00d}";
const DOWNLOAD: &str = "\u{f019}";
const SAVE_AS: &str = "\u{f0c7}";
const MAP_PIN: &str = "\u{f041}";
const INFO: &str = "\u{f05a}";
pub(crate) const BOX_OFF: &str = "\u{f0131}";
pub(crate) const BOX_ON: &str = "\u{f0135}";

/// The column the checkboxes take while selecting.
pub const CHECK_W: u16 = 6;

/// WhatsApp takes edits for 15 minutes, and deletes for everyone for
/// about two and a half days.
const EDIT_SECS: i64 = 15 * 60;
const REVOKE_SECS: i64 = 60 * 3600;

/// What the bridge writes for a deleted or edited message.
const REVOKED: &str = "🚫 ";
/// The edited mark, as the bridge writes it in Portuguese; `EDITED_EN` in
/// English. Messages kept from either language carry either one.
pub(crate) const EDITED: &str = " (editada)";
pub(crate) const EDITED_EN: &str = " (edited)";

/// The text without its edited mark, in either language.
pub(crate) fn unedited(t: &str) -> &str {
    let mut text = t;
    for mark in [EDITED, EDITED_EN] {
        if let Some(rest) = text.strip_suffix(mark) {
            text = rest;
        }
    }
    for mark in crate::i18n::translations(" (edited)") {
        if let Some(rest) = text.strip_suffix(mark) {
            text = rest;
        }
    }
    text
}

/// The edited mark in the language in use.
pub(crate) fn edited_mark() -> &'static str {
    tr!(" (edited)")
}

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Reply,
    Copy,
    Edit,
    React,
    Forward,
    /// Its file to the downloads folder, or where the chooser says.
    Download,
    SaveAs,
    /// A shared place, in Google Maps.
    Maps,
    /// A poll's votes, and voting with the keys.
    Votes,
    /// "Dados da mensagem": who got and read one of yours.
    Info,
    Sep,
    Delete,
}

#[derive(Clone, Copy, PartialEq)]
enum Choice {
    Cancel,
    Me,
    Everyone,
}

struct Popup {
    chat: String,
    id: String,
    sel: Act,
    /// The cell it hangs under, and whether its right edge lines up there
    /// (the chevron) or its left (the pointer).
    at: Position,
    right: bool,
}

/// Messages picked to delete, in the open chat.
pub struct Select {
    pub chat: String,
    pub ids: Vec<String>,
    /// To forward, not to delete: only what can go is picked.
    pub forward: bool,
    /// The message Space picks, moved by ↑↓.
    pub at: Option<String>,
}

/// The message picked with the keyboard (↑ in an empty message box), as
/// slick picks one: letters act on it. By id, so it stays on its message
/// as others come in, older or newer.
pub struct Pick {
    pub chat: String,
    pub id: String,
}

/// What a key does to the picked message.
#[derive(Clone, Copy, Debug, PartialEq)]
enum PickKey {
    Move(isize),
    /// To the oldest (false) or newest (true) loaded message.
    Edge(bool),
    Open,
    Reply,
    Copy,
    Info,
    Edit,
    React,
    Forward,
    Download,
    SaveAs,
    Delete,
    Menu,
    Leave,
    ToList,
    /// Vim mode's: into the message box.
    Insert,
    Search,
    Help,
}

/// ↑/k or ↓/j: a step back or on. A k or j held with Ctrl or Alt isn't one:
/// Ctrl+K is the search's, from anywhere.
pub(crate) fn nav_delta(k: KeyEvent) -> Option<isize> {
    let plain = !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    match k.code {
        KeyCode::Up => Some(-1),
        KeyCode::Down => Some(1),
        KeyCode::Char('k') if plain => Some(-1),
        KeyCode::Char('j') if plain => Some(1),
        _ => None,
    }
}

/// Vim mode's own keys on a message; the rest are everyone's.
fn vim_key_of(k: KeyEvent) -> Option<PickKey> {
    Some(match k.code {
        KeyCode::Char('i' | 'a' | 'A') => PickKey::Insert,
        KeyCode::Char('R') => PickKey::Reply,
        KeyCode::Char('y' | 'Y') => PickKey::Copy,
        KeyCode::Char('d') => PickKey::Delete,
        KeyCode::Esc | KeyCode::Tab | KeyCode::Left | KeyCode::Char('h') => PickKey::ToList,
        KeyCode::Char('/') => PickKey::Search,
        KeyCode::Char('?') => PickKey::Help,
        _ => return None,
    })
}

fn pick_key_of(k: KeyEvent, vim: bool) -> Option<PickKey> {
    if let Some(d) = nav_delta(k) {
        return Some(PickKey::Move(d));
    }
    if k.modifiers.contains(KeyModifiers::ALT) && matches!(k.code, KeyCode::Char('r' | 'R')) {
        return Some(PickKey::Reply);
    }
    if k.modifiers.contains(KeyModifiers::CONTROL) && matches!(k.code, KeyCode::Char('c')) {
        return Some(PickKey::Copy);
    }
    if k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
        return None;
    }
    if let Some(key) = vim.then(|| vim_key_of(k)).flatten() {
        return Some(key);
    }
    Some(match k.code {
        KeyCode::Enter => PickKey::Open,
        KeyCode::Home | KeyCode::Char('g') => PickKey::Edge(false),
        KeyCode::End | KeyCode::Char('G') => PickKey::Edge(true),
        KeyCode::Char('i' | 'I') => PickKey::Info,
        KeyCode::Char('e' | 'E') => PickKey::Edit,
        KeyCode::Char('r' | 'R') => PickKey::React,
        KeyCode::Char('f' | 'F') => PickKey::Forward,
        // `b` as in the viewer.
        KeyCode::Char('b' | 'B') => PickKey::Download,
        KeyCode::Char('s' | 'S') => PickKey::SaveAs,
        KeyCode::Delete => PickKey::Delete,
        KeyCode::Char('m' | 'M') => PickKey::Menu,
        KeyCode::Esc => PickKey::Leave,
        KeyCode::Tab => PickKey::ToList,
        _ => return None,
    })
}

/// `delta` on from `cur` of `len`, held at the ends; the last when there's
/// no `cur`. None when there's nothing.
fn step_index(len: usize, cur: Option<usize>, delta: isize) -> Option<usize> {
    let last = len.checked_sub(1)?;
    Some(match cur {
        Some(i) => (i as isize + delta).clamp(0, last as isize) as usize,
        None => last,
    })
}

/// Where a cursor on `cur` goes when the `gone` leave `ids`: the next one
/// left, else the one before; None when none is left.
fn survivor(ids: &[String], cur: &str, gone: &[String]) -> Option<String> {
    let i = ids.iter().position(|x| x == cur)?;
    let left = |x: &&String| !gone.contains(x);
    ids[i + 1..].iter().find(left).or_else(|| ids[..i].iter().rev().find(left)).cloned()
}

/// One of your messages being edited in the message box; what was typed
/// there before comes back after.
pub struct Editing {
    pub chat: String,
    pub id: String,
    pub original: String,
    saved: (String, usize),
}

#[derive(Default)]
pub struct MsgMenu {
    popup: Option<Popup>,
    pub select: Option<Select>,
    /// The message picked with the keyboard.
    pub pick: Option<Pick>,
    /// The delete dialog over the selection, with its highlighted button.
    confirm: Option<Choice>,
    pub editing: Option<Editing>,
    /// "Encaminhar": the dialog of chats to forward the selection to.
    pub fwd: crate::forward::Forward,
    /// The message each chat's next message replies to.
    pub replies: HashMap<String, String>,
    // Where the last draw put things, for the mouse.
    chevron: Option<(Rect, String)>,
    rows: Vec<(Rect, Act)>,
    area: Rect,
    close_btn: Rect,
    trash_btn: Rect,
    copy_btn: Rect,
    edit_close: Rect,
    reply_close: Rect,
    dialog: Rect,
    buttons: Vec<(Rect, Choice)>,
}

impl MsgMenu {
    pub fn selecting(&self, chat: &str) -> bool {
        self.select.as_ref().is_some_and(|s| s.chat == chat)
    }

    pub fn editing(&self, chat: &str) -> bool {
        self.editing.as_ref().is_some_and(|e| e.chat == chat)
    }

    /// Out of picking messages, its dialog with it.
    pub fn end_select(&mut self) {
        self.select = None;
        self.confirm = None;
    }
}

fn revoked(m: &Msg) -> bool {
    m.media.is_none() && m.text.starts_with(REVOKED)
}

/// Deleted by another, its content still here: shown under a notice.
pub(crate) fn kept(m: &Msg) -> bool {
    m.deleted == "other" && !revoked(m)
}

/// Whether the server still has it to refer to: a reply, a reaction, an
/// edit or a vote on a deleted one goes nowhere.
pub(crate) fn answerable(m: &Msg) -> bool {
    m.deleted.is_empty() && !revoked(m)
}

/// What the bridge writes for a message whose content it didn't keep (a
/// contact, a place, a poll, media from before the keys were kept), in
/// any language; the icon-only ones read the same everywhere.
const LABELS: [&str; 6] = ["📷 Photo", "🎥 Video", "🎤 Audio", "💟 Sticker", "📍 Location", "📍 Live location"];

fn is_label(text: &str) -> bool {
    ["📄 ", "👤 ", "📊 "].iter().any(|prefix| text.starts_with(prefix))
        || LABELS.iter().any(|key| crate::i18n::strip(key, text).is_some())
}

/// Whether it can be forwarded: not deleted nor a business's card, its
/// media with keys (ours once uploaded), its content kept.
pub(crate) fn forwardable(m: &Msg) -> bool {
    if m.card.is_some() || m.call.is_some() || revoked(m) {
        return false;
    }
    match &m.media {
        Some(_) => !m.unavailable && !(m.from_me && m.status == 0),
        None => !m.text.trim().is_empty() && !is_label(&m.text),
    }
}

/// The text a copy takes: a photo's or a file's caption, not its label.
pub(crate) fn plain(m: &Msg) -> String {
    let t = unedited(&m.text);
    match &m.media {
        Some(_) => t.split_once(" · ").map(|(_, c)| c.to_string()).unwrap_or_default(),
        None if revoked(m) => String::new(),
        None if m.poll.is_some() => m.poll.as_ref().map(|p| p.name.clone()).unwrap_or_default(),
        None => t.to_string(),
    }
}

fn label(a: Act) -> (&'static str, &'static str) {
    match a {
        Act::Reply => (REPLY, tr!("Reply")),
        Act::Copy => (COPY, tr!("Copy")),
        Act::Edit => (EDIT, tr!("Edit")),
        Act::React => (SMILEY, tr!("React")),
        Act::Forward => (crate::forward::ICON, tr!("Forward")),
        Act::Download => (DOWNLOAD, tr!("Download")),
        Act::SaveAs => (SAVE_AS, tr!("Save as…")),
        Act::Maps => (MAP_PIN, tr!("Open in Maps")),
        Act::Votes => (crate::poll::ICON, tr!("View votes")),
        Act::Info => (INFO, tr!("Message info")),
        Act::Delete => (TRASH, tr!("Delete")),
        Act::Sep => ("", ""),
    }
}

fn choice_label(c: Choice) -> &'static str {
    match c {
        Choice::Cancel => tr!("Cancel"),
        Choice::Me => tr!("Delete for me"),
        Choice::Everyone => tr!("Delete for everyone"),
    }
}

fn step(items: &[Act], cur: Act, delta: isize) -> Act {
    let n = items.len() as isize;
    let mut i = items.iter().position(|x| *x == cur).unwrap_or(0) as isize;
    for _ in 0..n {
        i = (i + delta).rem_euclid(n);
        if items[i as usize] != Act::Sep {
            break;
        }
    }
    items[i as usize]
}

impl App {
    fn find_msg(&self, chat: &str, id: &str) -> Option<&Msg> {
        self.msgs.get(chat).and_then(|l| l.iter().find(|m| m.id == id))
    }

    /// The chat with yourself: what's deleted there is only ever for you.
    fn self_chat(&self, chat: &str) -> bool {
        !self.me.is_empty() && chat.strip_suffix("@s.whatsapp.net") == Some(self.me.as_str())
    }

    fn writable(&self, chat: &str) -> bool {
        self.chat(chat).is_none_or(|c| c.read_only.is_empty())
    }

    fn editable(&self, chat: &str, m: &Msg) -> bool {
        m.from_me
            && m.media.is_none()
            && m.card.is_none()
            && m.call.is_none()
            && m.poll.is_none()
            && answerable(m)
            && chrono::Utc::now().timestamp() - m.ts < EDIT_SECS
            && self.writable(chat)
    }

    fn acts(&self, chat: &str, id: &str) -> Vec<Act> {
        let Some(m) = self.find_msg(chat, id) else { return Vec::new() };
        let mut v = Vec::new();
        if answerable(m) && self.writable(chat) {
            v.push(Act::Reply);
        }
        if !plain(m).is_empty() {
            v.push(Act::Copy);
        }
        if self.editable(chat, m) {
            v.push(Act::Edit);
        }
        if answerable(m) && self.writable(chat) {
            v.push(Act::React);
        }
        if forwardable(m) {
            v.push(Act::Forward);
        }
        if crate::save::savable(m) {
            v.extend([Act::Download, Act::SaveAs]);
        }
        if m.place.as_ref().is_some_and(|p| !p.url.is_empty()) {
            v.push(Act::Maps);
        }
        if m.poll.is_some() {
            v.push(Act::Votes);
        }
        if m.from_me && m.status > 0 && m.call.is_none() && !revoked(m) && !self.self_chat(chat) {
            v.push(Act::Info);
        }
        if !v.is_empty() {
            v.push(Act::Sep);
        }
        v.push(Act::Delete);
        v
    }

    /// The dialog's buttons: for everyone only when each picked message
    /// can still be deleted for everyone.
    fn choices(&self) -> Vec<Choice> {
        let Some(s) = self.msg_menu.select.as_ref() else { return Vec::new() };
        let now = chrono::Utc::now().timestamp();
        let everyone = !self.self_chat(&s.chat)
            && self.writable(&s.chat)
            && s.ids.iter().all(|id| self.find_msg(&s.chat, id).is_some_and(|m| m.from_me && answerable(m) && now - m.ts < REVOKE_SECS));
        let mut v = vec![Choice::Cancel, Choice::Me];
        if everyone {
            v.push(Choice::Everyone);
        }
        v
    }

    fn open_msg_menu(&mut self, id: String, at: Position, right: bool) {
        let Some(chat) = self.open.clone() else { return };
        self.react_bar = None;
        self.chat_menu.popup = None;
        self.account.menu = None;
        self.attach.menu = None;
        self.emoji_panel.open = false;
        let sel = self.acts(&chat, &id).first().copied().unwrap_or(Act::Delete);
        self.msg_menu.popup = Some(Popup { chat, id, sel, at, right });
    }

    fn choose_msg_act(&mut self, a: Act) {
        let Some(p) = self.msg_menu.popup.take() else { return };
        if a == Act::Sep {
            self.msg_menu.popup = Some(p);
            return;
        }
        self.msg_act(p, a);
    }

    /// What the menu's item does, also from a letter on the picked message.
    fn msg_act(&mut self, p: Popup, a: Act) {
        match a {
            Act::Sep => {}
            Act::Reply => self.start_reply(&p.chat, &p.id),
            Act::Copy => {
                let text = self.find_msg(&p.chat, &p.id).map(plain).unwrap_or_default();
                copy(&text);
                self.note(tr!("Message copied"));
            }
            Act::Edit => self.start_edit(&p.chat, &p.id),
            Act::Maps => {
                if let Some(url) = self.find_msg(&p.chat, &p.id).and_then(|m| m.place.as_ref()).map(|pl| pl.url.clone()) {
                    crate::links::open(&url);
                }
            }
            Act::Votes => self.open_poll(p.chat, p.id),
            Act::Info => self.open_msg_info(p.chat, p.id),
            Act::React => {
                let anchor = self.bubbles.iter().find(|h| h.id == p.id).map(|h| Rect { height: 1, ..h.rect });
                self.open_react_bar(p.id, anchor.unwrap_or(Rect::new(p.at.x, p.at.y, 1, 1)));
            }
            Act::Forward => {
                self.cancel_edit();
                self.msg_menu.select = Some(Select { chat: p.chat, ids: vec![p.id.clone()], forward: true, at: Some(p.id) });
                self.msg_menu.confirm = None;
            }
            Act::Download => self.save_media(&p.chat, &p.id, To::Downloads),
            Act::SaveAs => self.save_media(&p.chat, &p.id, To::Ask),
            Act::Delete => {
                self.cancel_edit();
                self.msg_menu.select = Some(Select { chat: p.chat, ids: vec![p.id.clone()], forward: false, at: Some(p.id) });
                self.msg_menu.confirm = None;
            }
        }
    }

    /// The message the open chat's reply quotes, while it's there to quote.
    fn reply_msg(&self) -> Option<&Msg> {
        let chat = self.open.as_ref()?;
        let id = self.msg_menu.replies.get(chat)?;
        self.find_msg(chat, id).filter(|m| answerable(m))
    }

    pub fn replying(&self) -> bool {
        self.reply_msg().is_some()
    }

    /// "Responder": the message waits over the box, which takes the keys.
    fn start_reply(&mut self, chat: &str, id: &str) {
        self.cancel_edit();
        self.msg_menu.pick = None;
        self.msg_menu.replies.insert(chat.into(), id.into());
        self.focus_input();
    }

    pub fn cancel_reply(&mut self) {
        if let Some(chat) = self.open.clone() {
            self.msg_menu.replies.remove(&chat);
        }
    }

    /// Sending: the message the chat's reply quotes, if it's still there.
    pub fn take_reply(&mut self, chat: &str) -> Option<String> {
        let id = self.msg_menu.replies.remove(chat)?;
        self.find_msg(chat, &id).filter(|m| answerable(m)).map(|m| m.id.clone())
    }

    /// Alt+R: a reply to the last message; again, to the one before.
    fn reply_step(&mut self) {
        let Some(chat) = self.open.clone() else { return };
        if !self.writable(&chat) {
            return;
        }
        let list: Vec<&Msg> = self.msgs.get(&chat).map(|l| l.iter().filter(|m| answerable(m) && m.call.is_none()).collect()).unwrap_or_default();
        let cur = self.reply_msg().map(|m| m.id.clone());
        let at = cur.and_then(|id| list.iter().position(|m| m.id == id)).unwrap_or(list.len());
        let Some(id) = at.checked_sub(1).map(|i| list[i].id.clone()) else { return };
        self.start_reply(&chat, &id);
    }

    fn start_edit(&mut self, chat: &str, id: &str) {
        let Some(m) = self.find_msg(chat, id).cloned() else { return };
        if !self.editable(chat, &m) {
            return self.note(tr!("This message can no longer be edited"));
        }
        self.cancel_edit();
        self.msg_menu.pick = None;
        let text = plain(&m);
        let saved = (std::mem::replace(&mut self.input, text.clone()), self.caret);
        self.caret = text.chars().count();
        self.msg_menu.editing = Some(Editing { chat: chat.into(), id: id.into(), original: text, saved });
        self.scroll = 0;
        self.focus_input();
    }

    /// Out of the edit: what was typed before comes back.
    pub fn cancel_edit(&mut self) {
        if let Some(e) = self.msg_menu.editing.take() {
            (self.input, self.caret) = e.saved;
        }
    }

    /// Enter while editing: the new text goes, unless it's the same or empty.
    pub fn send_edit(&mut self) {
        let Some(e) = self.msg_menu.editing.as_ref() else { return };
        let (chat, id) = (e.chat.clone(), e.id.clone());
        let text = self.input.trim().to_string();
        if text.is_empty() || text == e.original.trim() {
            return self.cancel_edit();
        }
        if self.phase != Phase::Ready {
            return self.note(tr!("Still connecting; try again in a moment."));
        }
        let ok = self.find_msg(&chat, &id).cloned().is_some_and(|m| self.editable(&chat, &m));
        if !ok {
            self.cancel_edit();
            return self.note(tr!("This message can no longer be edited"));
        }
        if let Some(m) = self.msgs.get_mut(&chat).and_then(|l| l.iter_mut().find(|m| m.id == id)) {
            m.text = format!("{text}{}", edited_mark());
        }
        self.cmd(json!({"c": "edit", "chat": chat, "id": id, "text": text}));
        self.cancel_edit();
    }

    fn toggle_pick(&mut self, id: &str) {
        let ok = self.msg_menu.select.as_ref().is_some_and(|s| !s.forward || self.find_msg(&s.chat, id).is_some_and(forwardable));
        if let Some(s) = self.msg_menu.select.as_mut().filter(|_| ok) {
            s.at = Some(id.to_string());
            match s.ids.iter().position(|x| x == id) {
                Some(i) => {
                    s.ids.remove(i);
                }
                None => s.ids.push(id.to_string()),
            }
        }
    }

    /// ↑↓ while selecting: the message Space picks, the ones it can pick
    /// only; off screen, it's brought to the middle.
    fn pick_step(&mut self, delta: isize) {
        let Some(s) = self.msg_menu.select.as_ref() else { return };
        let ids = self.pickable(&s.chat, s.forward);
        let cur = s.at.as_ref().and_then(|a| ids.iter().position(|x| x == a));
        let Some(i) = step_index(ids.len(), cur, delta) else { return };
        let id = ids[i].clone();
        self.show_msg(&id);
        if let Some(s) = self.msg_menu.select.as_mut() {
            s.at = Some(id);
        }
    }

    /// The chat's messages a cursor stops on, in order: calls aside, and
    /// forwarding, only what can go.
    fn pickable(&self, chat: &str, forward: bool) -> Vec<String> {
        self.msgs.get(chat).map(|l| l.iter().filter(|m| m.call.is_none() && (!forward || forwardable(m))).map(|m| m.id.clone()).collect()).unwrap_or_default()
    }

    /// Off screen, or only partly on it, the message is brought to the middle.
    fn show_msg(&mut self, id: &str) {
        let area = self.msgs_area;
        let whole = self.bubbles.iter().find(|h| h.id == id).is_some_and(|h| h.rect.y > area.y && h.rect.bottom() < area.bottom());
        if !whole {
            self.jump = Some(id.to_string());
        }
    }

    /// The picked message, while it's there to act on: in the open chat,
    /// the message box focused; in vim mode, in normal mode.
    pub(crate) fn picked(&self) -> Option<(String, String)> {
        let p = self.msg_menu.pick.as_ref()?;
        let ok = self.focus == Focus::Input && (!self.vim() || self.normal()) && self.open.as_ref() == Some(&p.chat) && self.find_msg(&p.chat, &p.id).is_some();
        ok.then(|| (p.chat.clone(), p.id.clone()))
    }

    /// Up in an empty message box: into picking messages, from the newest.
    pub fn start_pick(&mut self) -> bool {
        let Some(chat) = self.open.clone() else { return false };
        let Some(id) = self.pickable(&chat, false).pop() else { return false };
        self.insert = false;
        self.show_msg(&id);
        self.msg_menu.pick = Some(Pick { chat, id });
        true
    }

    /// Normal mode always has a message picked, on screen: the last one there
    /// to begin with, so the view stays where it is (at the first unread,
    /// say), then the nearest to the one scrolled away. Called as the
    /// conversation is drawn.
    pub(crate) fn ensure_pick(&mut self) {
        if !self.normal() || self.jump.is_some() {
            return;
        }
        let Some(chat) = self.open.clone() else { return };
        let ids = self.pickable(&chat, false);
        let area = self.msgs_area;
        let on_screen = self.bubbles.iter().filter(|h| h.rect.bottom() > area.y && h.rect.y < area.bottom()).filter_map(|h| ids.iter().position(|id| *id == h.id));
        let ends = on_screen.fold(None, |e: Option<(usize, usize)>, i| Some(e.map_or((i, i), |(a, b)| (a.min(i), b.max(i)))));
        let cur = self.picked().and_then(|(_, id)| ids.iter().position(|x| *x == id));
        let to = match (cur, ends) {
            (Some(i), Some((first, last))) => i.clamp(first, last),
            (Some(i), None) => i,
            (None, Some((_, last))) => last,
            (None, None) if ids.is_empty() => return,
            (None, None) => ids.len() - 1,
        };
        self.msg_menu.pick = Some(Pick { chat, id: ids[to].clone() });
    }

    /// `i` or `a` over the messages: into the message box.
    fn enter_insert(&mut self) {
        if self.read_only_open() {
            return self.note(tr!("This chat doesn't take messages"));
        }
        self.msg_menu.pick = None;
        self.focus_input();
    }

    /// The keys of normal mode: the message box has none, the messages do.
    pub(crate) fn normal_key(&mut self, k: KeyEvent) {
        match pick_key_of(k, true) {
            Some(PickKey::Insert) => return self.enter_insert(),
            Some(PickKey::ToList) => {
                self.msg_menu.pick = None;
                self.focus = Focus::Sidebar;
                return;
            }
            Some(PickKey::Search) => {
                self.msg_menu.pick = None;
                self.focus = Focus::Search;
                return;
            }
            Some(PickKey::Help) => return self.open_shortcuts(),
            _ => {}
        }
        self.ensure_pick();
        if self.picked().is_some() {
            self.pick_key(k);
        }
    }

    /// ↑↓ on the picked message; down past the newest, back to the box. In
    /// vim mode it's held there.
    fn pick_move(&mut self, delta: isize) {
        let Some((chat, id)) = self.picked() else { return };
        let ids = self.pickable(&chat, false);
        let cur = ids.iter().position(|x| *x == id);
        if delta > 0 && !self.vim() && cur.is_some_and(|i| i + 1 == ids.len()) {
            self.msg_menu.pick = None;
            self.scroll = 0;
            return;
        }
        let Some(i) = step_index(ids.len(), cur, delta) else { return };
        let id = ids[i].clone();
        self.show_msg(&id);
        self.msg_menu.pick = Some(Pick { chat, id });
    }

    fn pick_edge(&mut self, chat: &str, last: bool) {
        let ids = self.pickable(chat, false);
        let Some(id) = (if last { ids.last() } else { ids.first() }).cloned() else { return };
        self.show_msg(&id);
        self.msg_menu.pick = Some(Pick { chat: chat.to_string(), id });
    }

    /// Messages leaving the chat: the picked one, if among them, gives way
    /// to its neighbor.
    fn repick(&mut self, chat: &str, gone: &[String]) {
        let Some(p) = self.msg_menu.pick.as_ref().filter(|p| p.chat == chat && gone.contains(&p.id)) else { return };
        let next = survivor(&self.pickable(chat, false), &p.id, gone);
        self.msg_menu.pick = next.map(|id| Pick { chat: chat.to_string(), id });
    }

    /// The keys on the picked message, as slick's: letters act on it.
    pub(crate) fn pick_key(&mut self, k: KeyEvent) {
        let Some((chat, id)) = self.picked() else { return };
        let Some(key) = pick_key_of(k, self.vim()) else { return };
        let acts = self.acts(&chat, &id);
        let bubble = self.bubbles.iter().find(|h| h.id == id).map(|h| h.rect);
        let at = bubble.map_or(Position::new(self.msgs_area.x + self.msgs_area.width / 2, self.msgs_area.y + 1), |r| Position::new(r.right(), r.y + 1));
        let popup = |sel| Popup { chat: chat.clone(), id: id.clone(), sel, at, right: true };
        match key {
            PickKey::Move(d) => self.pick_move(d),
            PickKey::Edge(last) => self.pick_edge(&chat, last),
            PickKey::Open if acts.contains(&Act::Maps) => self.msg_act(popup(Act::Maps), Act::Maps),
            PickKey::Open if acts.contains(&Act::Votes) => self.msg_act(popup(Act::Votes), Act::Votes),
            PickKey::Leave => self.msg_menu.pick = None,
            PickKey::ToList => {
                self.msg_menu.pick = None;
                self.focus = Focus::Sidebar;
            }
            // Handled by `normal_key`, before a message is needed.
            PickKey::Insert | PickKey::Search | PickKey::Help => {}
            PickKey::Open => {
                let Some(m) = self.find_msg(&chat, &id) else { return };
                if let Some(a) = crate::app::audio_of(m).filter(|a| a.playable) {
                    return self.play(&chat, &id, a.secs, None);
                }
                if m.media.as_ref().is_some_and(|md| md.kind == "document") {
                    return self.open_document(&chat, &id);
                }
                let md = m.media.as_ref().filter(|md| md.kind == "image" || md.kind == "video");
                if let Some(md) = md {
                    let (video, gif) = (md.kind == "video", md.gif);
                    self.open_media(crate::app::MediaHit { rect: bubble.unwrap_or_default(), chat, id, video, gif });
                }
            }
            PickKey::Reply if acts.contains(&Act::Reply) => self.msg_act(popup(Act::Reply), Act::Reply),
            PickKey::Reply => self.note(tr!("Can't reply to this message")),
            PickKey::Copy if acts.contains(&Act::Copy) => self.msg_act(popup(Act::Copy), Act::Copy),
            PickKey::Copy => self.note(tr!("This message has no text to copy")),
            PickKey::Info if acts.contains(&Act::Info) => self.msg_act(popup(Act::Info), Act::Info),
            PickKey::Info => self.note(tr!("Info only for your own sent messages")),
            PickKey::Edit if !self.find_msg(&chat, &id).is_some_and(|m| m.from_me) => {
                self.note(tr!("Only your own messages can be edited"));
            }
            PickKey::Edit => self.start_edit(&chat, &id),
            PickKey::React if acts.contains(&Act::React) => self.msg_act(popup(Act::React), Act::React),
            PickKey::React => self.note(tr!("Can't react to this message")),
            PickKey::Forward if acts.contains(&Act::Forward) => {
                self.msg_act(popup(Act::Forward), Act::Forward);
                self.open_forward();
            }
            PickKey::Forward => self.note(tr!("This message can't be forwarded")),
            PickKey::Download if acts.contains(&Act::Download) => self.msg_act(popup(Act::Download), Act::Download),
            PickKey::SaveAs if acts.contains(&Act::SaveAs) => self.msg_act(popup(Act::SaveAs), Act::SaveAs),
            PickKey::Download | PickKey::SaveAs => self.note(tr!("This message has no file to save")),
            PickKey::Delete => {
                self.msg_act(popup(Act::Delete), Act::Delete);
                self.ask_delete();
            }
            PickKey::Menu => {
                self.open_msg_menu(id.clone(), at, true);
            }
        }
    }

    fn ask_delete(&mut self) {
        if self.msg_menu.select.as_ref().is_some_and(|s| !s.ids.is_empty()) {
            // Letters typed by habit in normal mode must not end in a delete.
            self.msg_menu.confirm = Some(if self.vim() { Choice::Cancel } else { Choice::Me });
        }
    }

    fn decide(&mut self, c: Choice) {
        self.msg_menu.confirm = None;
        let everyone = match c {
            Choice::Cancel => return,
            Choice::Me => false,
            Choice::Everyone => true,
        };
        if everyone && self.phase != Phase::Ready {
            return self.note(tr!("Still connecting; try again in a moment."));
        }
        let Some(s) = self.msg_menu.select.take() else { return };
        if self.msg_menu.editing.as_ref().is_some_and(|e| s.ids.contains(&e.id)) {
            self.cancel_edit();
        }
        // For everyone, it goes once the bridge says it was deleted.
        if !everyone {
            // Gone for you: the picked message, if among them, gives way.
            self.repick(&s.chat, &s.ids);
            if let Some(list) = self.msgs.get_mut(&s.chat) {
                list.retain(|m| !s.ids.contains(&m.id));
            }
        }
        self.cmd(json!({"c": "delete_msgs", "chat": s.chat, "ids": s.ids, "everyone": everyone}));
    }

    /// Messages deleted for you, here or on another device.
    pub fn removed(&mut self, chat: &str, ids: &[String]) {
        self.repick(chat, ids);
        if let Some(list) = self.msgs.get_mut(chat) {
            list.retain(|m| !ids.contains(&m.id));
        }
        if let Some(s) = self.msg_menu.select.as_mut().filter(|s| s.chat == chat) {
            s.ids.retain(|id| !ids.contains(id));
        }
        if self.msg_menu.popup.as_ref().is_some_and(|p| p.chat == chat && ids.contains(&p.id)) {
            self.msg_menu.popup = None;
        }
        if self.msg_menu.editing.as_ref().is_some_and(|e| e.chat == chat && ids.contains(&e.id)) {
            self.cancel_edit();
        }
    }

    /// The menu's, the dialog's and the selection's keys. True when taken.
    pub fn msg_menu_key(&mut self, k: KeyEvent) -> bool {
        if self.msg_menu.fwd.picker.is_some() {
            return self.forward_key(k);
        }
        // Ctrl+K is the search's, from anywhere: the menu and the selection
        // give way to it.
        if k.modifiers.contains(KeyModifiers::CONTROL) && matches!(k.code, KeyCode::Char('k' | 'K')) {
            self.msg_menu.popup = None;
            self.msg_menu.end_select();
            return false;
        }
        let go = matches!(k.code, KeyCode::Enter | KeyCode::Char(' '));
        if let Some(p) = self.msg_menu.popup.as_ref() {
            let items = self.acts(&p.chat, &p.id);
            let Some(p) = self.msg_menu.popup.as_mut() else { return false };
            match (k.code, nav_delta(k)) {
                (_, Some(d)) => p.sel = step(&items, p.sel, d),
                (KeyCode::BackTab, _) => p.sel = step(&items, p.sel, -1),
                (KeyCode::Tab, _) => p.sel = step(&items, p.sel, 1),
                (KeyCode::Esc | KeyCode::Char('q'), _) => self.msg_menu.popup = None,
                _ if go => {
                    let sel = p.sel;
                    self.choose_msg_act(sel);
                }
                _ => {}
            }
            return true;
        }
        if let Some(cur) = self.msg_menu.confirm {
            let items = self.choices();
            let i = items.iter().position(|c| *c == cur).unwrap_or(0);
            let n = items.len();
            match k.code {
                KeyCode::Char('h' | 'l') if self.vim() => {}
                KeyCode::Left | KeyCode::BackTab | KeyCode::Char('h') => self.msg_menu.confirm = Some(items[(i + n - 1) % n]),
                KeyCode::Right | KeyCode::Tab | KeyCode::Char('l') => self.msg_menu.confirm = Some(items[(i + 1) % n]),
                KeyCode::Esc => self.msg_menu.confirm = None,
                KeyCode::Enter => self.decide(cur),
                _ => {}
            }
            return true;
        }
        if self.msg_menu.select.is_none() && self.picked().is_none() && k.modifiers.contains(KeyModifiers::ALT) && matches!(k.code, KeyCode::Char('r' | 'R')) {
            self.reply_step();
            return true;
        }
        if let Some(s) = self.msg_menu.select.as_ref() {
            let forward = s.forward;
            if let Some(d) = nav_delta(k) {
                self.pick_step(d);
                return true;
            }
            match k.code {
                KeyCode::Esc => self.msg_menu.select = None,
                KeyCode::Char(' ') => {
                    if let Some(id) = s.at.clone() {
                        self.toggle_pick(&id);
                    }
                }
                KeyCode::Enter if forward => self.open_forward(),
                KeyCode::Enter | KeyCode::Delete | KeyCode::Backspace if !forward => self.ask_delete(),
                // The conversation still scrolls.
                KeyCode::PageUp | KeyCode::PageDown => return false,
                _ => {}
            }
            return true;
        }
        false
    }

    /// The chevron, a right-click on a bubble, the menu, the dialog and the
    /// selection's clicks. True when the event was theirs.
    pub fn msg_menu_mouse(&mut self, m: MouseEvent) -> bool {
        if self.msg_menu.fwd.picker.is_some() {
            return self.forward_mouse(m);
        }
        let at = Position::new(m.column, m.row);
        let down = matches!(m.kind, MouseEventKind::Down(_));
        let left = m.kind == MouseEventKind::Down(MouseButton::Left);
        let menu = &self.msg_menu;
        if let Some(p) = menu.popup.as_ref() {
            let hit = menu.rows.iter().find(|(r, _)| r.contains(at)).map(|(_, a)| *a);
            let inside = menu.area.contains(at);
            let sel = p.sel;
            match m.kind {
                MouseEventKind::Moved | MouseEventKind::Drag(_) => {
                    if let (Some(a), Some(p)) = (hit.filter(|a| *a != Act::Sep && *a != sel), self.msg_menu.popup.as_mut()) {
                        p.sel = a;
                    }
                }
                MouseEventKind::Down(MouseButton::Left) if hit.is_some() => self.choose_msg_act(hit.unwrap_or(Act::Sep)),
                MouseEventKind::Down(b) if !inside => {
                    self.msg_menu.popup = None;
                    // A right-click on another bubble opens its menu instead.
                    if b == MouseButton::Right {
                        return self.msg_menu_mouse(m);
                    }
                }
                _ => {}
            }
            return true;
        }
        if let Some(cur) = menu.confirm {
            let hit = menu.buttons.iter().find(|(r, _)| r.contains(at)).map(|(_, c)| *c);
            match m.kind {
                MouseEventKind::Moved => {
                    if let Some(c) = hit.filter(|c| *c != cur) {
                        self.msg_menu.confirm = Some(c);
                    }
                }
                MouseEventKind::Down(MouseButton::Left) if hit.is_some() => self.decide(hit.unwrap_or(Choice::Cancel)),
                MouseEventKind::Down(_) if !menu.dialog.contains(at) => self.msg_menu.confirm = None,
                _ => {}
            }
            return true;
        }
        if menu.select.is_some() {
            if !down {
                return false;
            }
            if left && menu.close_btn.contains(at) {
                self.msg_menu.select = None;
            } else if left && menu.trash_btn.contains(at) {
                if menu.select.as_ref().is_some_and(|s| s.forward) {
                    self.open_forward();
                } else {
                    self.ask_delete();
                }
            } else if left && menu.copy_btn.contains(at) {
                self.copy_picked();
            } else if self.newest_btn.contains(at) || !(self.msgs_area.contains(at) || self.input_area.contains(at)) {
                return false;
            } else if left {
                let id = self.bubbles.iter().find(|h| at.y >= h.rect.y && at.y < h.rect.bottom()).map(|h| h.id.clone());
                if let Some(id) = id.filter(|_| self.msgs_area.contains(at)) {
                    self.toggle_pick(&id);
                }
            }
            return true;
        }
        if left {
            if let Some((r, id)) = menu.chevron.clone().filter(|(r, _)| r.contains(at)) {
                self.open_msg_menu(id, Position::new(r.right(), r.bottom()), true);
                return true;
            }
            if self.msg_menu.editing.is_some() && self.msg_menu.edit_close.contains(at) {
                self.cancel_edit();
                return true;
            }
            if self.replying() && self.msg_menu.reply_close.contains(at) {
                self.cancel_reply();
                return true;
            }
        }
        if m.kind == MouseEventKind::Down(MouseButton::Right) && self.msgs_area.contains(at) {
            let Some(id) = self.bubbles.iter().find(|h| h.rect.contains(at)).map(|h| h.id.clone()) else { return false };
            self.open_msg_menu(id, Position::new(at.x, at.y + 1), false);
            return true;
        }
        false
    }
}

/// Copies to the clipboard: wl-copy or xclip, else the terminal's OSC 52.
pub(crate) fn copy(text: &str) {
    use std::process::{Command, Stdio};
    let mut cmd = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        Command::new("wl-copy")
    } else {
        let mut c = Command::new("xclip");
        c.args(["-selection", "clipboard"]);
        c
    };
    if let Ok(mut child) = cmd.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        // They stay to serve the clipboard: reaped off the UI thread.
        std::thread::spawn(move || child.wait());
        return;
    }
    let mut out = std::io::stdout();
    let _ = write!(out, "\x1b]52;c;{}\x07", base64(text.as_bytes()));
    let _ = out.flush();
}

fn base64(data: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                s.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

/// The chevron in the top right corner of the hovered bubble (or the one
/// whose menu is open), on its color.
pub fn draw_chevron(f: &mut Frame, app: &mut App) {
    app.msg_menu.chevron = None;
    if app.msg_menu.select.is_some() || app.react_who.is_some() {
        return;
    }
    let id = app.msg_menu.popup.as_ref().map(|p| p.id.clone()).or_else(|| app.hover_msg.clone());
    let Some(h) = id.and_then(|id| app.bubbles.iter().find(|h| h.id == id)) else { return };
    if h.rect.width < 6 {
        return;
    }
    let (x, y) = (h.rect.right() - 2, h.rect.y);
    let bg = f.buffer_mut()[(x - 1, y)].bg;
    f.buffer_mut()[(x, y)].set_symbol(CHEVRON).set_fg(crate::theme::meta_in()).set_bg(bg);
    app.msg_menu.chevron = Some((Rect::new(x - 1, y, 2, 1), h.id.clone()));
}

/// While selecting: a checkbox by each bubble, the picked ones' rows lit.
pub fn draw_checks(f: &mut Frame, app: &mut App, area: Rect) {
    let Some(s) = app.msg_menu.select.as_ref() else { return };
    for h in &app.bubbles {
        // Forwarding, what can't go has no checkbox.
        if s.forward && !app.find_msg(&s.chat, &h.id).is_some_and(forwardable) {
            continue;
        }
        let on = s.ids.contains(&h.id);
        if on {
            for y in crate::ui::lit_rows(h.rect, area, app.picker.is_some()) {
                for x in area.left()..area.right() {
                    let cell = &mut f.buffer_mut()[(x, y)];
                    if cell.bg == Color::Reset {
                        cell.set_bg(crate::theme::picked());
                    }
                }
            }
        }
        let (glyph, fg) = if on { (BOX_ON, green()) } else { (BOX_OFF, crate::theme::meta_in()) };
        let y = h.rect.y + h.rect.height.saturating_sub(1) / 2;
        f.buffer_mut()[(area.x + 2, y)].set_symbol(glyph).set_fg(fg);
        // The one Space picks.
        if s.at.as_ref() == Some(&h.id) {
            f.buffer_mut()[(area.x, y)].set_symbol("▸").set_fg(green());
        }
    }
}

/// The message picked with the keyboard: its rows lit, a ▸ in the margin.
pub fn draw_pick(f: &mut Frame, app: &mut App, area: Rect) {
    if app.msg_menu.select.is_some() {
        return;
    }
    let Some((_, id)) = app.picked() else { return };
    let Some(r) = app.bubbles.iter().find(|h| h.id == id).map(|h| h.rect) else { return };
    for y in crate::ui::lit_rows(r, area, app.picker.is_some()) {
        for x in area.left()..area.right() {
            let cell = &mut f.buffer_mut()[(x, y)];
            if cell.bg == Color::Reset {
                cell.set_bg(crate::theme::picked());
            }
        }
    }
    let y = r.y + r.height.saturating_sub(1) / 2;
    f.buffer_mut()[(area.x, y)].set_symbol("▸").set_fg(green());
}

/// Instead of the message box while selecting: ✕, how many, the trash (or
/// forwarding, the forward button).
pub fn draw_select_bar(f: &mut Frame, app: &mut App, area: Rect) {
    let n = app.msg_menu.select.as_ref().map_or(0, |s| s.ids.len());
    let forward = app.msg_menu.select.as_ref().is_some_and(|s| s.forward);
    let bg = Style::new().bg(crate::theme::day_pill());
    let count = match n {
        1 => tr!("1 selected").to_string(),
        0 if forward => tr!("Select messages").to_string(),
        _ if forward => tr!("{n} items selected", n = n),
        _ => tr!("{n} selected", n = n),
    };
    let trash = if n > 0 { bg.fg(crate::theme::text()) } else { bg.fg(crate::theme::meta_in()) };
    let w = area.width as usize;
    let used = 8 + count.width();
    let mut mid = vec![Span::styled("   ", bg), Span::styled(CLOSE, bg.fg(crate::theme::text())), Span::styled("    ", bg), Span::styled(count, bg.fg(crate::theme::text()))];
    mid.push(Span::styled(" ".repeat(w.saturating_sub(used + 8)), bg));
    // Copy, beside it, as WhatsApp's bar has.
    mid.push(Span::styled(COPY, trash));
    mid.push(Span::styled("   ", bg));
    mid.push(Span::styled(if forward { crate::forward::ICON } else { TRASH }, trash));
    mid.push(Span::styled("   ", bg));
    let blank = Line::from(Span::styled(" ".repeat(w), bg));
    let mut lines = vec![blank.clone(); area.height as usize];
    if let Some(l) = lines.get_mut(area.height as usize / 2) {
        *l = Line::from(mid);
    }
    f.render_widget(Paragraph::new(lines), area);
    let y = area.y + area.height / 2;
    app.msg_menu.close_btn = Rect::new(area.x + 2, y, 3, 1);
    app.msg_menu.trash_btn = Rect::new(area.right().saturating_sub(5), y, 3, 1);
    app.msg_menu.copy_btn = Rect::new(area.right().saturating_sub(9), y, 3, 1);
}

/// Over the message box while editing: what's edited, and ✕ to stop.
pub fn draw_edit_strip(f: &mut Frame, app: &mut App, area: Rect) {
    let Some(e) = app.msg_menu.editing.as_ref() else { return };
    let w = area.width as usize;
    let title = tr!("   {EDIT}  Edit message", EDIT = EDIT);
    let first = e.original.lines().next().unwrap_or("").to_string();
    let lines = vec![
        Line::from(vec![
            Span::styled(title.clone(), Style::new().fg(green()).add_modifier(Modifier::BOLD)),
            Span::raw(" ".repeat(w.saturating_sub(title.width() + 4))),
            Span::styled(CLOSE, Style::new().fg(crate::theme::meta_in())),
        ]),
        Line::from(Span::styled(format!("      {}", truncate(&first, w.saturating_sub(10))), Style::new().fg(crate::theme::meta_in()))),
    ];
    f.render_widget(Paragraph::new(lines), area);
    app.msg_menu.edit_close = Rect::new(area.right().saturating_sub(5), area.y, 3, 1);
}

/// What a reply shows over the message box, its text `width` wide: who
/// wrote the message, in their color, and up to two lines of it. None
/// while editing, which has the box.
fn reply_view(app: &App, width: usize) -> Option<(String, Color, Vec<String>)> {
    if app.open.as_ref().is_some_and(|c| app.msg_menu.editing(c)) {
        return None;
    }
    let m = app.reply_msg()?;
    let who = if m.from_me { tr!("You").to_string() } else { display_name(&m.sender_name, &m.sender) };
    let text = unedited(&m.text);
    let (text, _) = crate::markup::mentions(text, &m.mentions);
    let mut lines = wrap(&text, width.max(1));
    if lines.len() > 2 {
        lines[1] = truncate(&format!("{}…", lines[1].trim_end()), width);
    }
    lines.truncate(2);
    Some((who, name_color(&m.sender), lines))
}

/// Inside the message box, over the text: the reply's rows and a blank one
/// under them; `width` is the box's area's.
pub fn reply_rows(app: &App, width: u16) -> u16 {
    reply_view(app, width.saturating_sub(14) as usize).map_or(0, |(_, _, l)| l.len() as u16 + 2)
}

/// The reply over the message box, as WhatsApp Web's: a bar in the author's
/// color, their name and the message on a darker box, ✕ to stop replying.
pub fn draw_reply(f: &mut Frame, app: &mut App, area: Rect) {
    app.msg_menu.reply_close = Rect::default();
    let w = area.width as usize;
    let Some((who, color, text)) = reply_view(app, w.saturating_sub(8)) else { return };
    let bg = Style::new().bg(crate::theme::day_pill());
    let close_row = text.len() / 2;
    let rows = std::iter::once((who, bg.fg(color).add_modifier(Modifier::BOLD))).chain(text.into_iter().map(|l| (l, bg.fg(crate::theme::meta_in()))));
    let lines: Vec<Line> = rows
        .enumerate()
        .map(|(i, (s, st))| {
            let s = truncate(&s, w.saturating_sub(8));
            let close = if i == close_row { CLOSE } else { " " };
            Line::from(vec![
                Span::styled("▎ ", bg.fg(color)),
                Span::styled(s.clone(), st),
                Span::styled(" ".repeat(w.saturating_sub(5 + s.width())), bg),
                Span::styled(close, bg.fg(crate::theme::meta_in())),
                Span::styled("  ", bg),
            ])
        })
        .collect();
    let h = lines.len();
    f.render_widget(Paragraph::new(lines), area);
    if app.picker.is_some() && w > 2 {
        for (row, col, d) in box_corners(0, h, 0, w, crate::theme::day_pill(), TL | BL) {
            draw_deco(f, app, d, area.x + col as u16, area.y + row as u16);
        }
    }
    app.msg_menu.reply_close = Rect::new(area.right().saturating_sub(4), area.y + close_row as u16, 3, 1);
}

/// The menu, and the delete dialog over the selection.
pub fn draw(f: &mut Frame, app: &mut App) {
    // Gone from the screen: a selection or edit of another chat ends.
    if app.msg_menu.select.as_ref().is_some_and(|s| app.open.as_ref() != Some(&s.chat)) {
        app.msg_menu.select = None;
        app.msg_menu.confirm = None;
    }
    if app.msg_menu.editing.as_ref().is_some_and(|e| app.open.as_ref() != Some(&e.chat)) {
        app.msg_menu.editing = None;
    }
    if app.msg_menu.select.is_none() {
        app.msg_menu.confirm = None;
    }
    // Its chat closed, the box left or the message gone: out of picking.
    if app.msg_menu.pick.is_some() && app.picked().is_none() {
        app.msg_menu.pick = None;
    }
    draw_popup(f, app);
    draw_dialog(f, app);
    crate::forward::draw(f, app);
}

fn draw_popup(f: &mut Frame, app: &mut App) {
    app.msg_menu.rows.clear();
    app.msg_menu.area = Rect::default();
    let Some(p) = app.msg_menu.popup.as_ref() else { return };
    let (chat, id, sel, at, right) = (p.chat.clone(), p.id.clone(), p.sel, p.at, p.right);
    if app.open.as_ref() != Some(&chat) || app.find_msg(&chat, &id).is_none() {
        app.msg_menu.popup = None;
        return;
    }
    let items = app.acts(&chat, &id);
    let screen = f.area();
    let lw = items.iter().map(|a| label(*a).1.width()).max().unwrap_or(0) as u16;
    let w = (lw + 14).min(screen.width);
    let h = (items.len() as u16 + 2).min(screen.height);
    let x = if right { at.x.saturating_sub(w) } else { at.x };
    let x = x.clamp(screen.x, screen.right().saturating_sub(w));
    let y = if at.y + h <= screen.bottom() { at.y } else { at.y.saturating_sub(h + 1).max(screen.y) };
    let area = Rect::new(x, y, w, h);
    let lines: Vec<Line<'static>> = items
        .iter()
        .map(|&a| {
            if a == Act::Sep {
                return separator(w);
            }
            let row = if a == sel { Style::new().bg(crate::theme::menu_hover()) } else { Style::new().bg(crate::theme::menu_bg()) };
            let (icon, text) = label(a);
            let fg = if a == Act::Delete { crate::theme::closed() } else { crate::theme::text() };
            let pad = (w as usize).saturating_sub(7 + text.width());
            Line::from(vec![
                Span::styled(" ", Style::new().bg(crate::theme::menu_bg())),
                Span::styled("  ", row),
                Span::styled(icon, row.fg(crate::theme::meta_in())),
                Span::styled("  ", row),
                Span::styled(text, row.fg(fg)),
                Span::styled(" ".repeat(pad), row),
                Span::styled(" ", Style::new().bg(crate::theme::menu_bg())),
            ])
        })
        .collect();
    for (n, a) in items.iter().enumerate() {
        if *a != Act::Sep {
            app.msg_menu.rows.push((Rect::new(x, y + 1 + n as u16, w, 1), *a));
        }
    }
    app.msg_menu.area = area;
    boxed(f, app, area, lines);
}

/// "Deseja apagar a mensagem?", at the top of the conversation, as WhatsApp
/// Web asks it.
fn draw_dialog(f: &mut Frame, app: &mut App) {
    app.msg_menu.buttons.clear();
    app.msg_menu.dialog = Rect::default();
    let Some(cur) = app.msg_menu.confirm else { return };
    let n = app.msg_menu.select.as_ref().map_or(0, |s| s.ids.len());
    let choices = app.choices();
    let title = match n {
        1 => tr!("Delete message?").to_string(),
        _ => tr!("Delete {n} messages?", n = n),
    };
    let btn_w = |c: Choice| choice_label(c).width() + 4;
    let row_w: usize = choices.iter().map(|c| btn_w(*c) + 2).sum::<usize>();
    let area = app.msgs_area;
    let w = (row_w.max(title.width()) + 8).min(area.width as usize) as u16;
    let h = 6u16.min(area.height);
    let x = area.x + area.width.saturating_sub(w) / 2;
    let rect = Rect::new(x, area.y + 1, w, h);
    let bg = Style::new().bg(crate::theme::menu_bg());
    let blank = || Line::from(Span::styled(" ".repeat(w as usize), bg));
    let mut spans = vec![Span::styled(" ".repeat((w as usize).saturating_sub(row_w + 3)), bg)];
    let mut bx = rect.x + (w as u16).saturating_sub(row_w as u16 + 3);
    let y = rect.y + 4;
    for c in &choices {
        let lit = *c == cur;
        let (fg, fill) = if lit { (crate::theme::on_accent(Color::Rgb(0x11, 0x1B, 0x21)), green()) } else { (green(), crate::theme::menu_hover()) };
        let text = Style::new().fg(fg).bg(fill).add_modifier(Modifier::BOLD);
        spans.extend([
            Span::styled(CAP_L, Style::new().fg(fill).bg(crate::theme::menu_bg())),
            Span::styled(format!(" {} ", choice_label(*c)), text),
            Span::styled(CAP_R, Style::new().fg(fill).bg(crate::theme::menu_bg())),
            Span::styled("  ", bg),
        ]);
        app.msg_menu.buttons.push((Rect::new(bx, y, btn_w(*c) as u16, 1), *c));
        bx += btn_w(*c) as u16 + 2;
    }
    spans.push(Span::styled("   ", bg));
    let title_pad = (w as usize).saturating_sub(3 + title.width());
    let lines = vec![
        Line::from(vec![
            Span::styled("   ", bg),
            Span::styled(title, bg.fg(crate::theme::text()).add_modifier(Modifier::BOLD)),
            Span::styled(" ".repeat(title_pad), bg),
        ]),
        blank(),
        blank(),
        Line::from(spans),
    ];
    f.render_widget(Clear, rect);
    app.msg_menu.dialog = rect;
    boxed(f, app, rect, lines);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn nav_keys_step() {
        assert_eq!(nav_delta(key(KeyCode::Up, KeyModifiers::NONE)), Some(-1));
        assert_eq!(nav_delta(key(KeyCode::Down, KeyModifiers::NONE)), Some(1));
        assert_eq!(nav_delta(key(KeyCode::Char('k'), KeyModifiers::NONE)), Some(-1));
        assert_eq!(nav_delta(key(KeyCode::Char('j'), KeyModifiers::NONE)), Some(1));
        assert_eq!(nav_delta(key(KeyCode::Char('x'), KeyModifiers::NONE)), None);
    }

    #[test]
    fn ctrl_k_and_j_are_not_steps() {
        // Ctrl+K is the search's: the menu, the selection and the picked
        // message leave it alone.
        assert_eq!(nav_delta(key(KeyCode::Char('k'), KeyModifiers::CONTROL)), None);
        assert_eq!(nav_delta(key(KeyCode::Char('j'), KeyModifiers::CONTROL)), None);
        assert_eq!(nav_delta(key(KeyCode::Char('k'), KeyModifiers::ALT)), None);
        assert_eq!(pick_key_of(key(KeyCode::Char('k'), KeyModifiers::CONTROL), false), None);
        assert_eq!(pick_key_of(key(KeyCode::Char('K'), KeyModifiers::CONTROL | KeyModifiers::SHIFT), false), None);
    }

    #[test]
    fn pick_letters() {
        let none = KeyModifiers::NONE;
        let shift = KeyModifiers::SHIFT;
        assert_eq!(pick_key_of(key(KeyCode::Up, none), false), Some(PickKey::Move(-1)));
        assert_eq!(pick_key_of(key(KeyCode::Char('j'), none), false), Some(PickKey::Move(1)));
        assert_eq!(pick_key_of(key(KeyCode::Enter, none), false), Some(PickKey::Open));
        assert_eq!(pick_key_of(key(KeyCode::Char('e'), none), false), Some(PickKey::Edit));
        assert_eq!(pick_key_of(key(KeyCode::Char('E'), shift), false), Some(PickKey::Edit));
        assert_eq!(pick_key_of(key(KeyCode::Char('R'), shift), false), Some(PickKey::React));
        assert_eq!(pick_key_of(key(KeyCode::Char('F'), shift), false), Some(PickKey::Forward));
        assert_eq!(pick_key_of(key(KeyCode::Char('b'), none), false), Some(PickKey::Download));
        assert_eq!(pick_key_of(key(KeyCode::Char('s'), none), false), Some(PickKey::SaveAs));
        assert_eq!(pick_key_of(key(KeyCode::Char('s'), KeyModifiers::ALT), false), None);
        assert_eq!(pick_key_of(key(KeyCode::Delete, none), false), Some(PickKey::Delete));
        assert_eq!(pick_key_of(key(KeyCode::Char('m'), none), false), Some(PickKey::Menu));
        assert_eq!(pick_key_of(key(KeyCode::Esc, none), false), Some(PickKey::Leave));
        assert_eq!(pick_key_of(key(KeyCode::Tab, none), false), Some(PickKey::ToList));
        assert_eq!(pick_key_of(key(KeyCode::Char('r'), KeyModifiers::ALT), false), Some(PickKey::Reply));
        assert_eq!(pick_key_of(key(KeyCode::Char('c'), KeyModifiers::CONTROL), false), Some(PickKey::Copy));
        assert_eq!(pick_key_of(key(KeyCode::Char('i'), none), false), Some(PickKey::Info));
        assert_eq!(pick_key_of(key(KeyCode::Char('g'), none), false), Some(PickKey::Edge(false)));
        assert_eq!(pick_key_of(key(KeyCode::Char('G'), shift), false), Some(PickKey::Edge(true)));
        assert_eq!(pick_key_of(key(KeyCode::End, none), false), Some(PickKey::Edge(true)));
        assert_eq!(pick_key_of(key(KeyCode::Char('x'), none), false), None);
    }

    #[test]
    fn vim_letters() {
        let (none, shift) = (KeyModifiers::NONE, KeyModifiers::SHIFT);
        for (code, mods, want) in [
            (KeyCode::Char('i'), none, PickKey::Insert),
            (KeyCode::Char('a'), none, PickKey::Insert),
            (KeyCode::Char('I'), shift, PickKey::Info),
            (KeyCode::Char('r'), none, PickKey::React),
            (KeyCode::Char('R'), shift, PickKey::Reply),
            (KeyCode::Char('y'), none, PickKey::Copy),
            (KeyCode::Char('d'), none, PickKey::Delete),
            (KeyCode::Delete, none, PickKey::Delete),
            (KeyCode::Char('h'), none, PickKey::ToList),
            (KeyCode::Left, none, PickKey::ToList),
            (KeyCode::Esc, none, PickKey::ToList),
            (KeyCode::Tab, none, PickKey::ToList),
            (KeyCode::Char('/'), none, PickKey::Search),
            (KeyCode::Char('e'), none, PickKey::Edit),
            (KeyCode::Char('j'), none, PickKey::Move(1)),
        ] {
            assert_eq!(pick_key_of(key(code, mods), true), Some(want), "{code:?}");
        }
        assert_eq!(pick_key_of(key(KeyCode::Char('x'), none), true), None);
        assert_eq!(pick_key_of(key(KeyCode::Char('y'), none), false), None);
        assert_eq!(pick_key_of(key(KeyCode::Char('d'), none), false), None);
    }

    #[test]
    fn steps_hold_at_the_ends() {
        assert_eq!(step_index(0, None, -1), None);
        assert_eq!(step_index(3, None, -1), Some(2));
        assert_eq!(step_index(3, Some(2), -1), Some(1));
        assert_eq!(step_index(3, Some(0), -1), Some(0));
        assert_eq!(step_index(3, Some(2), 1), Some(2));
    }

    #[test]
    fn a_removed_pick_goes_to_a_neighbor() {
        let list = ids(&["a", "b", "c", "d"]);
        assert_eq!(survivor(&list, "b", &ids(&["b"])), Some("c".into()));
        assert_eq!(survivor(&list, "b", &ids(&["b", "c"])), Some("d".into()));
        assert_eq!(survivor(&list, "d", &ids(&["d"])), Some("c".into()));
        assert_eq!(survivor(&list, "c", &ids(&["c", "d"])), Some("b".into()));
        assert_eq!(survivor(&list, "a", &list), None);
        assert_eq!(survivor(&list, "z", &ids(&["z"])), None);
    }
}
