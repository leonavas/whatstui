//! State and input: what the bridge says, what the keys and mouse do.

use crate::bridge::{Bridge, Chat, Contact, Event, Msg, Number, Profile};
use crate::Ev;
use crossterm::event::{Event as TermEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use image::DynamicImage;
use ratatui::layout::{Position, Rect};
use ratatui_image::picker::Picker;
use ratatui_image::protocol::Protocol;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

/// How far a wheel notch goes: lines of messages, rows of chats.
const WHEEL_LINES: usize = 6;
const WHEEL_CHATS: usize = 3;
/// How long "typing…" shows without another word of it.
const TYPING: Duration = Duration::from_secs(15);

#[derive(PartialEq)]
pub enum Phase {
    Starting,
    Qr(String),
    Connecting,
    Ready,
    LoggedOut,
    Dead(String),
}

/// The chips over the chat list.
#[derive(PartialEq, Clone, Copy)]
pub enum Filter {
    All,
    Unread,
    Favorites,
    Groups,
}

pub enum Avatar {
    Requested,
    Ready(DynamicImage),
    None,
}

/// A row of the sidebar: the chats, or while searching, what the search found.
#[derive(Clone)]
pub enum Item {
    /// "Arquivadas" at the top of the list, into the archived chats.
    Archived,
    /// "← Arquivadas" over the archived chats, back out.
    Back,
    Header(String),
    Info(String),
    Chat(Chat),
    Contact(Contact),
    Message(Msg),
    Number(Number),
}

impl Item {
    /// What the cursor holds on to; None for the rows it skips.
    pub fn key(&self) -> Option<String> {
        match self {
            Item::Header(_) | Item::Info(_) => None,
            Item::Archived => Some("a:".into()),
            Item::Back => Some("b:".into()),
            Item::Chat(c) => Some(format!("c:{}", c.jid)),
            Item::Contact(c) => Some(format!("p:{}", c.jid)),
            Item::Message(m) => Some(format!("m:{}:{}", m.chat, m.id)),
            Item::Number(n) => Some(format!("n:{}", n.jid)),
        }
    }

    pub fn height(&self) -> u16 {
        match self {
            Item::Info(_) => 1,
            // A line and a row of air: under a header, the air the chat below
            // pads its highlight with, as in the list.
            Item::Header(_) | Item::Archived | Item::Back => 2,
            // Two lines and a row of air, as WhatsApp Web spaces them.
            _ => 3,
        }
    }

    /// Where the cursor lands by itself: not on the rows that only lead in or out.
    fn lands(&self) -> bool {
        self.key().is_some() && !matches!(self, Item::Archived | Item::Back)
    }
}

/// The messages that came unread into a chat as it was opened.
pub struct UnreadMark {
    pub chat: String,
    pub count: usize,
    /// The first of them, found once the chat's messages are in.
    pub id: Option<String>,
}

/// An audio message as its bubble shows it.
pub struct Audio {
    pub secs: u32,
    /// A voice note: the sender's picture beside it, not a headphone.
    pub ptt: bool,
    /// Not yet found to be gone: a click downloads it (or asks the phone for it).
    pub playable: bool,
}

pub fn audio_of(m: &Msg) -> Option<Audio> {
    match &m.media {
        Some(md) if md.kind == "audio" => Some(Audio { secs: md.seconds, ptt: md.ptt, playable: !m.unavailable }),
        Some(_) => None,
        // Stored before the keys were kept: the text says what it was, and a
        // click asks the phone for the rest. Its text can't tell a voice note
        // from a file: the headphone until it's known.
        None => {
            // The helper words it in the language it ran in: any of them.
            let rest = crate::i18n::strip("🎤 Audio", &m.text)?.strip_prefix(' ')?;
            let (mm, ss) = rest.split_once(':')?;
            Some(Audio { secs: mm.parse::<u32>().ok()? * 60 + ss.parse::<u32>().ok()?, ptt: false, playable: !m.unavailable })
        }
    }
}

/// A playable audio bubble on screen: its button and its track.
#[derive(Clone)]
pub struct AudioHit {
    pub play: Rect,
    pub track: Rect,
    pub chat: String,
    pub id: String,
    pub secs: u32,
}

/// A photo or a video's picture, read from disk off the UI thread.
pub enum Picture {
    Loading,
    Ready(DynamicImage),
    Failed,
}

/// A photo or video in a bubble on screen: a click opens it in the viewer.
#[derive(Clone)]
pub struct MediaHit {
    pub rect: Rect,
    pub chat: String,
    pub id: String,
    pub video: bool,
    pub gif: bool,
}

/// The search's answer from the bridge, for the text it was asked about.
pub struct Found {
    pub query: String,
    pub contacts: Vec<Contact>,
    pub messages: Vec<Msg>,
    pub number: Option<Number>,
}

/// The contact (or group) info panel: loading until `data` comes.
pub struct ProfileView {
    pub chat: String,
    pub data: Option<Profile>,
    pub photo: Option<DynamicImage>,
    /// The full-size picture's file: None until the bridge says, empty when
    /// there's none to show.
    pub pic: Option<String>,
    /// The picture open big, over everything.
    pub big: Option<crate::photo::View>,
    /// Where the picture was on the last draw, for a click.
    pub pic_area: Rect,
    pub scroll: usize,
    /// A business's whole week shown, not just today.
    pub week: bool,
}

#[derive(PartialEq, Clone, Copy)]
pub enum Focus {
    Sidebar,
    Search,
    Input,
}

pub struct App {
    pub phase: Phase,
    pub chats: Vec<Chat>,
    /// The sidebar's highlighted row (an `Item::key`); `open` is the chat on the right.
    pub cursor: Option<String>,
    pub open: Option<String>,
    pub msgs: HashMap<String, Vec<Msg>>,
    pub input: String,
    /// In chars.
    pub caret: usize,
    pub focus: Focus,
    /// In vim mode, with `Focus::Input`: typing in the message box (insert),
    /// or moving over the messages (normal).
    pub insert: bool,
    /// When the chat under the list's cursor shows (vim mode).
    preview_due: Option<Instant>,
    pub search: String,
    pub filter: Filter,
    /// The sidebar shows the archived chats.
    pub archived: bool,
    /// The chat menu (archive, pin, mute…).
    pub chat_menu: crate::chatmenu::ChatMenu,
    /// A message's menu, the messages picked to delete, the one being edited.
    pub msg_menu: crate::msgmenu::MsgMenu,
    pub found: Option<Found>,
    /// When to ask the bridge about the search text (after a pause in typing).
    search_due: Option<Instant>,
    /// Names for chats opened from the search that have no messages yet.
    pub names: HashMap<String, String>,
    /// A message to scroll to once its chat is on screen.
    pub jump: Option<String>,
    /// The open chat's unread when it was opened: a divider over the first.
    pub unread_mark: Option<UnreadMark>,
    pub profile: Option<ProfileView>,
    /// Lines up from the newest message.
    pub scroll: usize,
    pub side_offset: usize,
    /// Keep the cursor on screen (off while the wheel scrolls the sidebar).
    pub follow: bool,
    /// Who's typing in each chat, as (JID, name, since), the last to start last.
    pub typing: HashMap<String, Vec<(String, String, Instant)>>,
    pub sync: Option<u32>,
    pub notice: Option<(String, Instant)>,
    pub quit: bool,
    // Where things were on the last draw, for the mouse.
    pub side_list: Rect,
    pub msgs_area: Rect,
    pub input_area: Rect,
    /// The message box's text width on the last draw, for Up and Down.
    pub input_width: usize,
    /// The clip and smiley at the start of the message box.
    pub attach_btn: Rect,
    pub emoji_btn: Rect,
    pub chips: Vec<(Rect, Filter)>,
    pub search_area: Rect,
    /// The sidebar's rows on screen, by key.
    pub side_hits: Vec<(Rect, String)>,
    pub header_area: Rect,
    /// The round button down to the newest message, while scrolled up.
    pub newest_btn: Rect,
    /// A message just gone to from its quote, lit behind for a moment.
    pub flash: Option<(String, Instant)>,
    /// The bubbles on screen, from the last draw.
    pub bubbles: Vec<crate::react::Hit>,
    /// The message the pointer's over: its quick reactions show.
    pub hover_msg: Option<String>,
    /// Those quick reactions, from the last draw.
    pub react_btn: Option<crate::react::Quick>,
    /// The reactions' bar, open over a message.
    pub react_bar: Option<crate::react::Bar>,
    /// Who reacted to a message, over its reactions.
    pub react_who: Option<crate::react::Who>,
    pub panel_area: Rect,
    pub panel_close: Rect,
    /// Group members in the panel, to open a chat with.
    pub panel_hits: Vec<(Rect, String)>,
    /// In a group, the senders' names and pictures by their bubbles: a click opens their info.
    pub sender_hits: Vec<(Rect, String)>,
    /// A business's hours row, a click shows the week.
    pub panel_week: Rect,
    /// A business's address and its Google Maps link, a click opens it.
    pub panel_maps: Rect,
    /// Links in the messages on screen, a piece per row; a click opens it.
    pub msg_links: Vec<(Rect, String)>,
    /// Long messages opened past their "Ler mais", by (chat, id).
    pub expanded: HashSet<(String, String)>,
    /// The "Ler mais" on screen: where, its message and how many rows it grows by.
    pub more_hits: Vec<(Rect, String, usize)>,
    /// Text selected in the conversation with the mouse.
    pub text_sel: crate::select::TextSel,
    pub audio_hits: Vec<AudioHit>,
    pub player: crate::player::Player,
    /// Photos and videos on screen.
    pub media_hits: Vec<MediaHit>,
    pub video: crate::video::Video,
    /// The photo or video open big, over everything.
    pub viewer: Option<crate::viewer::View>,
    /// A video played inside the terminal is gone: everything is drawn again.
    pub repaint: bool,
    /// Photos and videos' pictures by path, read once.
    pub pictures: HashMap<String, Picture>,
    /// Photos asked of the bridge as they showed, once each.
    fetched: HashSet<(String, String)>,
    /// A photo or video opened outside the app once it's downloaded.
    pub(crate) open_when_ready: Option<(String, String)>,
    /// Messages' files being saved, and where they went.
    pub(crate) saves: crate::save::Saves,
    /// Real pictures (kitty, sixel, iTerm2); None in terminals without them.
    pub picker: Option<Picker>,
    pub avatars: HashMap<String, Avatar>,
    /// Encoded for the terminal, per chat and size in cells.
    pub protocols: HashMap<(String, u16, u16), Protocol>,
    /// A resize or the window coming back: the cell's pixels may have changed (zoom).
    pub recheck_cell: bool,
    /// The `:` emoji autocomplete over the message box.
    pub emoji: crate::emoji::Popup,
    /// The @ list in a group's message box.
    pub mention: crate::mention::Picker,
    /// "Dados da mensagem": who got and read one of yours.
    pub msg_info: Option<crate::msginfo::Info>,
    /// A poll's votes, open over the conversation.
    pub poll_view: Option<crate::poll::View>,
    /// The emoji panel the smiley opens.
    pub emoji_panel: crate::emoji_panel::Panel,
    /// Files attached to the message box, and the clip's menu.
    pub attach: crate::attach::Attach,
    /// What's typed in the chats not open.
    pub drafts: crate::drafts::Drafts,
    /// The snapshot and events for other programs (`events`).
    pub events: crate::events::State,
    /// The terminal has the keyboard: only then does the open chat count as read.
    pub focused: bool,
    /// Your WhatsApp name.
    pub me_name: String,
    /// Your number, the user part of your JID; empty until the bridge says.
    pub me: String,
    /// The account button's menu and dialogs.
    pub account: crate::account::Account,
    /// The settings dialog's switches.
    pub settings: crate::config::Settings,
    /// The column between the list and the conversation, dragged to resize the list.
    pub divider: crate::divider::Divider,
    bridge: Option<Bridge>,
    /// Events queued by a previous helper must not enter the next account.
    bridge_generation: u64,
    pub(crate) tx: Sender<Ev>,
}

impl App {
    pub fn new(tx: Sender<Ev>, picker: Option<Picker>, owner: bool) -> App {
        let mut app = App::without_bridge(tx, picker, owner);
        app.start();
        app.load_drafts();
        app
    }

    fn without_bridge(tx: Sender<Ev>, picker: Option<Picker>, owner: bool) -> App {
        App {
            phase: Phase::Starting,
            chats: Vec::new(),
            cursor: None,
            open: None,
            msgs: HashMap::new(),
            input: String::new(),
            caret: 0,
            focus: Focus::Sidebar,
            insert: false,
            preview_due: None,
            search: String::new(),
            filter: Filter::All,
            archived: false,
            chat_menu: Default::default(),
            msg_menu: Default::default(),
            found: None,
            search_due: None,
            names: HashMap::new(),
            jump: None,
            unread_mark: None,
            profile: None,
            scroll: 0,
            side_offset: 0,
            follow: true,
            typing: HashMap::new(),
            sync: None,
            notice: None,
            quit: false,
            side_list: Rect::default(),
            msgs_area: Rect::default(),
            input_area: Rect::default(),
            input_width: 40,
            attach_btn: Rect::default(),
            emoji_btn: Rect::default(),
            chips: Vec::new(),
            search_area: Rect::default(),
            side_hits: Vec::new(),
            header_area: Rect::default(),
            panel_area: Rect::default(),
            panel_close: Rect::default(),
            panel_hits: Vec::new(),
            sender_hits: Vec::new(),
            panel_week: Rect::default(),
            panel_maps: Rect::default(),
            msg_links: Vec::new(),
            expanded: HashSet::new(),
            more_hits: Vec::new(),
            text_sel: Default::default(),
            newest_btn: Rect::default(),
            flash: None,
            bubbles: Vec::new(),
            hover_msg: None,
            react_btn: None,
            react_bar: None,
            react_who: None,
            audio_hits: Vec::new(),
            player: crate::player::Player::new(tx.clone()),
            media_hits: Vec::new(),
            video: crate::video::Video::new(tx.clone()),
            viewer: None,
            repaint: false,
            pictures: HashMap::new(),
            fetched: HashSet::new(),
            open_when_ready: None,
            saves: Default::default(),
            picker,
            avatars: HashMap::new(),
            protocols: HashMap::new(),
            recheck_cell: false,
            emoji: Default::default(),
            mention: Default::default(),
            msg_info: None,
            poll_view: None,
            emoji_panel: crate::emoji_panel::Panel::load(),
            attach: Default::default(),
            drafts: Default::default(),
            events: crate::events::State::new(owner),
            focused: false,
            me_name: String::new(),
            me: String::new(),
            account: Default::default(),
            settings: crate::config::Settings::load(),
            divider: crate::divider::Divider::load(),
            bridge: None,
            bridge_generation: 0,
            tx,
        }
    }

    fn start(&mut self) {
        self.bridge_generation = self.bridge_generation.wrapping_add(1);
        self.bridge = None;
        match Bridge::spawn(self.tx.clone(), self.bridge_generation) {
            Ok(b) => {
                self.bridge = Some(b);
                self.phase = Phase::Starting;
            }
            Err(e) => self.phase = Phase::Dead(e),
        }
    }

    pub(crate) fn cmd(&mut self, v: Value) {
        if let Some(b) = &mut self.bridge {
            b.send(v);
        }
    }

    pub(crate) fn note(&mut self, s: impl Into<String>) {
        self.notice = Some((s.into(), Instant::now()));
    }

    /// The terminal's cell size changed (zoom): a new picker for it, and
    /// what was encoded for the old size is dropped, to be encoded again as
    /// it's drawn.
    pub fn set_font_size(&mut self, w: u16, h: u16) {
        let Some(old) = self.picker.as_ref() else { return };
        // No setter in ratatui-image: a new picker, same protocol.
        #[allow(deprecated)]
        let mut p = Picker::from_fontsize(ratatui_image::FontSize::new(w, h));
        p.set_protocol_type(old.protocol_type());
        self.picker = Some(p);
        self.protocols.clear();
    }

    pub fn tick(&mut self) {
        self.select_tick();
        // WhatsApp doesn't always say they stopped.
        self.typing.retain(|_, who| {
            who.retain(|(_, _, at)| at.elapsed() < TYPING);
            !who.is_empty()
        });
        if self.notice.as_ref().is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(6)) {
            self.notice = None;
        }
        if self.preview_due.is_some_and(|t| Instant::now() >= t) {
            self.preview();
        }
        if self.search_due.is_some_and(|t| Instant::now() >= t) {
            self.search_due = None;
            let q = self.search.trim().to_string();
            if !q.is_empty() {
                self.cmd(json!({"c": "search", "text": q}));
            }
        }
        self.drafts_tick();
        self.video.tick();
    }

    /// The name to show for a chat, also one opened from the search.
    pub fn name_of(&self, jid: &str) -> Option<String> {
        self.chat(jid).map(|c| c.name.clone()).or_else(|| self.names.get(jid).cloned())
    }

    /// Asks the bridge for a chat's picture, once.
    pub fn want_avatar(&mut self, jid: &str) {
        if !self.avatars.contains_key(jid) {
            self.avatars.insert(jid.to_string(), Avatar::Requested);
            self.cmd(json!({"c": "avatar", "chat": jid}));
        }
    }

    pub fn chat(&self, jid: &str) -> Option<&Chat> {
        self.chats.iter().find(|c| c.jid == jid)
    }

    /// The chats the sidebar shows: the chip's and the search's matches.
    /// Archived ones only in their own list, or last in a search, as on
    /// WhatsApp Web. The open chat stays while it's read.
    pub fn visible(&self) -> Vec<&Chat> {
        let words: Vec<String> = self.search.to_lowercase().split_whitespace().map(String::from).collect();
        let mut v: Vec<&Chat> = self
            .chats
            .iter()
            .filter(|c| if self.archived { c.archived } else { !c.archived || !words.is_empty() })
            .filter(|c| match self.filter {
                Filter::All => true,
                Filter::Unread => c.unread > 0 || self.open.as_ref() == Some(&c.jid),
                Filter::Favorites => c.favorite,
                Filter::Groups => c.group,
            })
            .filter(|c| {
                let n = c.name.to_lowercase();
                words.iter().all(|w| n.contains(w.as_str()))
            })
            .collect();
        v.sort_by_key(|c| c.archived);
        v
    }

    /// The sidebar's rows: the chats, or while searching, the chats that
    /// match, the contacts and the messages the bridge found, and a number
    /// to start a chat with.
    pub fn items(&self) -> Vec<Item> {
        let chats = self.visible().into_iter().cloned().map(Item::Chat);
        let mut v = Vec::new();
        if self.archived {
            v.push(Item::Back);
        }
        if self.search.trim().is_empty() {
            if !self.archived && self.filter == Filter::All && self.chats.iter().any(|c| c.archived) {
                v.push(Item::Archived);
            }
            v.extend(chats);
            if self.archived && v.len() == 1 {
                v.push(Item::Info(tr!("No archived chats").into()));
            }
            return v;
        }
        let found = self.found.as_ref().filter(|f| f.query == self.search.trim());
        if let Some(n) = found.and_then(|f| f.number.clone()) {
            v.push(Item::Number(n));
        }
        let chats: Vec<Item> = chats.collect();
        if !chats.is_empty() {
            v.push(Item::Header(tr!("Chats").into()));
            v.extend(chats);
        }
        match found {
            Some(f) => {
                if !f.contacts.is_empty() {
                    v.push(Item::Header(tr!("Contacts").into()));
                    v.extend(f.contacts.iter().cloned().map(Item::Contact));
                }
                if !f.messages.is_empty() {
                    v.push(Item::Header(tr!("Messages").into()));
                    v.extend(f.messages.iter().cloned().map(Item::Message));
                }
                if v.iter().all(|i| matches!(i, Item::Back)) {
                    v.push(Item::Info(tr!("No chats, contacts or messages found").into()));
                }
            }
            None => v.push(Item::Info(tr!("Searching…").into())),
        }
        v
    }

    /// The cursor's row, or the first one it can be on.
    pub fn cursor_index(&self, items: &[Item]) -> usize {
        let at = self.cursor.as_ref().and_then(|k| items.iter().position(|i| i.key().as_ref() == Some(k)));
        at.or_else(|| items.iter().position(Item::lands)).or_else(|| items.iter().position(|i| i.key().is_some())).unwrap_or(0)
    }

    fn move_cursor(&mut self, delta: isize) {
        let items = self.items();
        let keyed: Vec<&Item> = items.iter().filter(|i| i.key().is_some()).collect();
        let keys: Vec<String> = keyed.iter().filter_map(|i| i.key()).collect();
        if keys.is_empty() {
            return;
        }
        // From nothing lit, the first step lands on the first chat.
        let i = match self.cursor.as_ref().and_then(|k| keys.iter().position(|x| x == k)) {
            Some(cur) => (cur as isize + delta).clamp(0, keys.len() as isize - 1) as usize,
            None => keyed.iter().position(|i| i.lands()).unwrap_or(0),
        };
        self.cursor = Some(keys[i].clone());
        self.follow = true;
    }

    pub(crate) fn current(&self) -> Option<Item> {
        let items = self.items();
        let i = self.cursor_index(&items);
        items.into_iter().nth(i).filter(|i| i.key().is_some())
    }

    /// Enter on a row: open the chat (from a message, scrolled to it; from a
    /// contact or a number, a new one).
    fn activate(&mut self, item: Item) {
        match item {
            Item::Header(_) | Item::Info(_) => return,
            Item::Archived => return self.show_archived(true),
            Item::Back => return self.show_archived(false),
            Item::Chat(c) => self.open_chat(c.jid),
            Item::Message(m) => {
                self.jump = Some(m.id.clone());
                // What was found may be past its "Ler mais".
                self.expanded.insert((m.chat.clone(), m.id.clone()));
                self.open_chat(m.chat);
            }
            Item::Contact(c) => {
                self.names.insert(c.jid.clone(), c.name);
                self.open_chat(c.jid);
            }
            Item::Number(n) if !n.exists => return self.note(tr!("This number isn't on WhatsApp.")),
            Item::Number(n) => {
                self.names.entry(n.jid.clone()).or_insert_with(|| format!("+{}", n.phone));
                self.open_chat(n.jid);
            }
        }
        self.search.clear();
        self.found = None;
        self.focus_messages();
    }

    /// Into the archived chats, or back to the list (onto "Arquivadas").
    fn show_archived(&mut self, on: bool) {
        self.archived = on;
        self.cursor_to_first();
        if !on {
            self.cursor = Some("a:".into());
        }
    }

    fn open_chat(&mut self, jid: String) {
        self.open_chat_as(jid, true);
    }

    /// Opens a chat; `read` says whether it counts as read (not while it's
    /// only being looked at from the list).
    fn open_chat_as(&mut self, jid: String, read: bool) {
        self.preview_due = None;
        if self.open.as_ref() != Some(&jid) {
            self.scroll = 0;
            self.profile = None;
            self.switch_draft(&jid);
            let count = self.chat(&jid).map_or(0, |c| c.unread as usize);
            self.unread_mark = (count > 0).then(|| UnreadMark { chat: jid.clone(), count, id: None });
        }
        self.cmd(json!({"c": "history", "chat": jid, "limit": 400}));
        // Opened from outside while the window is elsewhere: read once it's seen.
        if self.focused && read {
            self.mark_read(&jid);
        }
        self.cursor = Some(format!("c:{jid}"));
        self.open = Some(jid);
        self.follow = true;
    }

    /// Ctrl+N / Ctrl+P: the next or previous chat, opened.
    fn step_open(&mut self, delta: isize) {
        self.move_cursor(delta);
        if let Some(Item::Chat(c)) = self.current() {
            self.open_chat(c.jid);
        }
    }

    /// Alt+↓ / Alt+↑: the next or previous chat in the list with unread
    /// messages, opened.
    fn step_unread(&mut self, delta: isize) {
        let list: Vec<(String, bool)> = self.visible().iter().map(|c| (c.jid.clone(), c.unread > 0)).collect();
        let here = self.open.clone().or_else(|| self.cursor.as_deref().and_then(|c| c.strip_prefix("c:")).map(String::from));
        let start = here.as_ref().and_then(|h| list.iter().position(|(j, _)| j == h));
        let n = list.len();
        let next = (1..=n)
            .map(|s| match start {
                Some(i) => (i as isize + s as isize * delta).rem_euclid(n as isize) as usize,
                None if delta > 0 => s - 1,
                None => n - s,
            })
            .find(|&i| list[i].1 && (self.peeking() || Some(&list[i].0) != here.as_ref()));
        match next {
            Some(i) => self.open_chat(list[i].0.clone()),
            None => self.note(tr!("No unread chats")),
        }
    }

    /// Opens (or closes) the info panel for the open chat.
    fn toggle_profile(&mut self) {
        let Some(chat) = self.open.clone() else { return };
        if self.profile.as_ref().is_some_and(|p| p.chat == chat) {
            self.profile = None;
            return;
        }
        self.show_profile(chat);
    }

    /// The info panel for `jid`: the open chat, or a group member's.
    pub(crate) fn show_profile(&mut self, jid: String) {
        if self.profile.as_ref().is_some_and(|p| p.chat == jid) {
            return;
        }
        self.profile = Some(ProfileView { chat: jid.clone(), data: None, photo: None, pic: None, big: None, pic_area: Rect::default(), scroll: 0, week: false });
        self.cmd(json!({"c": "profile", "chat": jid}));
    }

    /// The terminal got or lost the keyboard. Coming back reads what arrived
    /// in the open chat meanwhile.
    pub fn set_focused(&mut self, focused: bool) {
        if self.focused == focused {
            return;
        }
        self.focused = focused;
        self.read_seen();
    }

    /// Whether what arrives in `chat` is read as it does: it's open, in the
    /// terminal with the keyboard, and in vim mode the keys are on it, not on
    /// the list it's only being looked at from.
    pub(crate) fn seen(&self, chat: &str) -> bool {
        self.focused && self.open.as_deref() == Some(chat) && !self.peeking()
    }

    /// Vim mode, out of the conversation: the open chat is only shown.
    pub(crate) fn peeking(&self) -> bool {
        self.vim() && self.focus != Focus::Input
    }

    fn read_seen(&mut self) {
        if let Some(j) = self.open.clone().filter(|j| self.seen(j)) {
            self.mark_read(&j);
        }
    }

    pub(crate) fn vim(&self) -> bool {
        self.settings.on(crate::config::VIM_MODE)
    }

    /// Vim's normal mode: the keys are the messages', not the message box's.
    /// A chat that takes no messages has no other.
    pub(crate) fn normal(&self) -> bool {
        self.vim() && self.focus == Focus::Input && (!self.insert || self.read_only_open())
    }

    /// The keys are the message box's.
    pub(crate) fn composing(&self) -> bool {
        self.focus == Focus::Input && !self.normal() && self.picked().is_none()
    }

    fn mark_read(&mut self, jid: &str) {
        if let Some(c) = self.chats.iter_mut().find(|c| c.jid == jid && c.unread > 0) {
            c.unread = 0;
            self.send_read(jid);
        }
    }

    /// Read here; the sender hears of it only with read receipts on.
    fn send_read(&mut self, jid: &str) {
        let quiet = !self.settings.on(crate::config::RECEIPTS);
        self.cmd(json!({"c": "read", "chat": jid, "quiet": quiet}));
    }

    /// A command from another process (`ipc`).
    fn on_remote(&mut self, cmd: crate::ipc::Cmd) {
        use crate::ipc::Cmd;
        match cmd {
            Cmd::Focus => crate::tray::focus(),
            Cmd::Open { chat, id, focus } => {
                if focus {
                    crate::tray::focus();
                }
                self.emoji_panel.open = false;
                self.search.clear();
                self.found = None;
                self.jump = id;
                self.open_chat(chat);
                self.focus_messages();
            }
            Cmd::MarkRead(chat) => self.mark_read(&chat),
            Cmd::Pause(until) => self.set_pause(Some(until)),
            Cmd::Resume => self.set_pause(None),
            Cmd::Quit => self.quit = true,
        }
    }

    pub fn on(&mut self, ev: Ev) {
        // Typing or clicking means the window is seen, also in terminals
        // that never report focus.
        // A pointer passing over doesn't count.
        let seen = match &ev {
            Ev::Term(TermEvent::Mouse(m)) => m.kind != MouseEventKind::Moved,
            Ev::Term(TermEvent::Key(_) | TermEvent::Paste(_)) => true,
            _ => false,
        };
        if seen {
            self.set_focused(true);
        }
        match ev {
            Ev::Remote(cmd) => self.on_remote(cmd),
            Ev::Update(note) => self.on_update(note),
            Ev::MyPhoto(res) => self.on_my_photo(res),
            Ev::Saved(s) => self.on_saved(s),
            Ev::Term(TermEvent::FocusGained) => {
                self.recheck_cell = true;
                self.set_focused(true)
            }
            Ev::Term(TermEvent::Resize(..)) => {
                // Its place on screen moves: the video stops.
                self.video.stop();
                self.recheck_cell = true
            }
            Ev::Term(TermEvent::FocusLost) => self.set_focused(false),
            Ev::Bridge { generation, event } => {
                if generation == self.bridge_generation {
                    self.on_bridge(event);
                }
            }
            Ev::Attach(e) => self.on_attach(e),
            Ev::Player(e) => self.player.on(e),
            Ev::Video(e) => {
                if self.video.on(e) {
                    self.repaint = true;
                    // Over: the viewer shows its picture again, to play once more.
                    if let Some(v) = self.viewer.as_mut().filter(|v| v.state == crate::viewer::State::Playing) {
                        v.state = crate::viewer::State::Idle;
                    }
                }
            }
            Ev::Picture(path, img) => {
                self.pictures.insert(path, img.map_or(Picture::Failed, Picture::Ready));
            }
            // Into your name or recado, while "Perfil" has one being typed.
            Ev::Term(TermEvent::Paste(s)) if self.editing_profile() => self.profile_paste(&s),
            // An empty paste: the clipboard holds a picture or files.
            Ev::Term(TermEvent::Paste(s)) if self.focus == Focus::Input && !self.normal() && s.is_empty() => self.paste_clipboard(),
            Ev::Term(TermEvent::Key(k)) => self.key(k),
            Ev::Term(TermEvent::Mouse(m)) => self.mouse(m),
            Ev::Term(TermEvent::Paste(s)) if self.focus == Focus::Input && !self.normal() => self.insert(&s),
            Ev::Term(_) => {}
        }
    }

    fn on_bridge(&mut self, e: Event) {
        // Logout ends this helper's authority, even before its stdout closes.
        if self.phase == Phase::LoggedOut && !matches!(&e, Event::Exited) {
            return;
        }
        match e {
            Event::Qr { code } => {
                self.account.signing_out = false;
                // No session: whatever is still here was the last account's.
                self.forget_account();
                self.phase = Phase::Qr(code);
            }
            Event::Paired => self.phase = Phase::Connecting,
            Event::Connecting { name, me } => {
                // Kept when the session doesn't have it (yet).
                if !name.is_empty() {
                    self.me_name = name;
                }
                self.me = me;
                if self.phase == Phase::Starting {
                    self.phase = Phase::Connecting
                }
            }
            Event::Ready { name, me } => {
                if !name.is_empty() {
                    self.me_name = name;
                }
                if !me.is_empty() {
                    self.me = me;
                }
                self.phase = Phase::Ready
            }
            Event::LoggedOut => {
                self.phase = Phase::LoggedOut;
                self.forget_account();
                (self.me, self.me_name) = Default::default();
                // Only whether it was ours stays, for the screen that follows.
                let ours = self.account.signing_out;
                self.account = Default::default();
                self.account.signing_out = ours;
            }
            Event::Exited => {
                if self.phase == Phase::LoggedOut {
                    self.start();
                } else if !matches!(self.phase, Phase::Dead(_)) {
                    let log = crate::bridge::data_dir().join("bridge.log");
                    self.phase = Phase::Dead(tr!("The bridge stopped. Log at {path}", path =  log.display()));
                }
            }
            Event::Sync { progress } => {
                self.sync = (progress < 100).then_some(progress);
                if let Some(j) = self.open.clone() {
                    self.cmd(json!({"c": "history", "chat": j, "limit": 400}));
                }
            }
            Event::Chats { chats } => {
                self.chats = chats;
                self.events.chats_loaded = true;
                // Counted by the bridge while it was already open here.
                if let Some(j) = self.open.clone().filter(|j| self.seen(j)) {
                    if let Some(c) = self.chats.iter_mut().find(|c| c.jid == j && c.unread > 0) {
                        c.unread = 0;
                        self.send_read(&j);
                    }
                }
            }
            Event::History { chat, msgs } => {
                self.msgs.insert(chat, msgs);
            }
            Event::Message { msg, new } => {
                if new {
                    self.announce(&msg);
                }
                self.upsert(msg, new);
            }
            Event::Unread { chat, msgs } => self.on_unread(chat, msgs),
            Event::Status { chat, ids, status } => {
                self.msg_info_status(&chat, &ids);
                if let Some(list) = self.msgs.get_mut(&chat) {
                    for m in list.iter_mut().filter(|m| m.from_me && ids.contains(&m.id)) {
                        m.status = m.status.max(status);
                    }
                    // The sidebar's ticks follow the last message.
                    if let (Some(last), Some(c)) = (list.last(), self.chats.iter_mut().find(|c| c.jid == chat)) {
                        if last.from_me && ids.contains(&last.id) {
                            c.status = c.status.max(status);
                        }
                    }
                }
            }
            Event::Cleared { chat, deleted } => {
                if deleted && self.open.as_ref() == Some(&chat) {
                    self.close_chat();
                }
                // Gone from the cache; open, what's left of it comes again.
                self.msgs.remove(&chat);
                if self.open.as_ref() == Some(&chat) {
                    self.cmd(json!({"c": "history", "chat": chat, "limit": 400}));
                }
            }
            Event::Merged { chat, into } => self.merged(chat, into),
            Event::Removed { chat, ids } => self.removed(&chat, &ids),
            Event::Read { chat } => {
                if let Some(c) = self.chats.iter_mut().find(|c| c.jid == chat) {
                    c.unread = 0;
                }
            }
            Event::Typing { chat, from, who, on } => {
                self.stopped_typing(&chat, &from);
                if on {
                    self.typing.entry(chat).or_default().push((from, who, Instant::now()));
                }
            }
            Event::Search { query, contacts, messages, number } => {
                if self.phase == Phase::Ready && !query.trim().is_empty() && query == self.search.trim() {
                    self.found = Some(Found { query, contacts, messages, number });
                }
            }
            Event::Profile(p) => {
                if self.on_my_profile(&p) {
                    return;
                }
                if let Some(view) = self.profile.as_mut().filter(|v| v.chat == p.chat) {
                    view.data = Some(p);
                }
            }
            Event::Photo { chat, path, error } => {
                let Some(view) = self.profile.as_mut().filter(|v| v.chat == chat) else { return };
                view.photo = (!path.is_empty()).then(|| image::open(&path).ok()).flatten();
                view.pic = Some(path.clone());
                self.protocols.retain(|(k, _, _), _| !k.starts_with("big:") && !k.starts_with("photo:"));
                self.photo_arrived(&path, &error);
            }
            Event::ProfileSet { what, text, error } => self.on_profile_set(&what, text, error),
            Event::Avatar { chat, path } => {
                let img = (!path.is_empty()).then(|| image::open(&path).ok()).flatten();
                self.avatars.insert(chat.clone(), img.map_or(Avatar::None, Avatar::Ready));
                // Its picture, and with an unread count over it (`badge`).
                let counted = format!("badge:{chat}:");
                self.protocols.retain(|(j, _, _), _| j != &chat && !j.starts_with(&counted));
            }
            Event::Media { chat, id, path, error } => {
                if !error.is_empty() {
                    if let Some(m) = self.msgs.get_mut(&chat).and_then(|l| l.iter_mut().find(|m| m.id == id)) {
                        m.unavailable = true;
                    }
                    if self.player.of(&chat, &id).is_some() {
                        self.player.stop();
                        self.note(error.clone());
                    }
                } else if let Err(e) = self.player.ready(&chat, &id, &path) {
                    self.note(e);
                }
                self.media_arrived(&chat, &id, &path, &error);
            }
            Event::Thumb { chat, id, path } => {
                if let Some(md) = self.msgs.get_mut(&chat).and_then(|l| l.iter_mut().find(|m| m.id == id)).and_then(|m| m.media.as_mut()) {
                    md.thumb = path;
                }
            }
            Event::StickerFav { chat, id, fav } => self.viewer_fav_state(&chat, &id, fav),
            Event::MsgInfo { chat, id, receipts, others } => self.msg_info_arrived(&chat, &id, receipts, others),
            Event::Members { chat, members } => self.members_arrived(chat, members),
            Event::ChatSubs { subs } => self.msg_menu.fwd.subs = subs,
            Event::Error { text, fatal } => {
                if fatal {
                    self.phase = Phase::Dead(text);
                } else {
                    // A logout that didn't go through leaves you linked.
                    self.account.signing_out = false;
                    self.note(text);
                }
            }
            Event::Other => {}
        }
    }

    /// What was kept for a chat goes on with the one it's now part of.
    fn merged(&mut self, chat: String, into: String) {
        self.msgs.remove(&chat);
        self.typing.remove(&chat);
        if let Some(name) = self.names.remove(&chat) {
            self.names.entry(into.clone()).or_insert(name);
        }
        if let Some(id) = self.msg_menu.replies.remove(&chat) {
            self.msg_menu.replies.entry(into.clone()).or_insert(id);
        }
        if let Some(files) = self.attach.files.remove(&chat) {
            self.attach.files.entry(into.clone()).or_default().extend(files);
        }
        if self.profile.as_ref().is_some_and(|p| p.chat == chat) {
            self.profile = None;
        }
        if let Some(m) = self.unread_mark.as_mut().filter(|m| m.chat == chat) {
            m.chat = into.clone();
        }
        if self.cursor.as_deref().and_then(|c| c.strip_prefix("c:")) == Some(chat.as_str()) {
            self.cursor = Some(format!("c:{into}"));
        }
        if self.open.as_ref() == Some(&chat) {
            self.open = Some(into.clone());
        }
        self.drafts.merged.insert(chat.clone(), into.clone());
        if let Some(text) = self.drafts.texts.remove(&chat) {
            self.restore_text(into.clone(), text);
        }
        if self.open.as_ref() == Some(&into) {
            self.cmd(json!({"c": "history", "chat": into, "limit": 400}));
        }
    }

    fn stopped_typing(&mut self, chat: &str, jid: &str) {
        if let Some(who) = self.typing.get_mut(chat) {
            who.retain(|(j, ..)| j != jid);
            if who.is_empty() {
                self.typing.remove(chat);
            }
        }
    }

    /// A new message, or a new version of one (sent → delivered, edited, deleted).
    fn upsert(&mut self, m: Msg, new: bool) {
        // Read as it arrives only while it's in front of you.
        let seen = self.seen(&m.chat);
        let mut existed = false;
        if let Some(list) = self.msgs.get_mut(&m.chat) {
            if let Some(old) = list.iter_mut().find(|x| x.id == m.id) {
                let status = old.status.max(m.status);
                *old = m.clone();
                old.status = status;
                existed = true;
            } else {
                list.push(m.clone());
                if list.len() > 1 && list[list.len() - 2].ts > m.ts {
                    list.sort_by_key(|x| x.ts);
                }
            }
        }
        if !m.from_me {
            self.stopped_typing(&m.chat, &m.sender);
        }
        match self.chats.iter_mut().find(|c| c.jid == m.chat) {
            Some(c) => {
                if m.ts >= c.last_ts {
                    c.last_ts = m.ts;
                    // As the bridge's list has it: names for the @s, and in a group who wrote it.
                    let text = crate::markup::mentions(&m.text, &m.mentions).0;
                    // A call goes as it is: no name before it, no ticks.
                    let call = m.call.is_some();
                    c.preview = if c.group && !m.from_me && !call && !text.is_empty() { format!("{}: {text}", m.sender_name) } else { text };
                    c.from_me = m.from_me && !call;
                    c.status = m.status;
                }
                if new && !existed && !seen {
                    c.unread += 1;
                }
            }
            None => {
                let group = m.chat.ends_with("@g.us");
                self.chats.push(Chat {
                    jid: m.chat.clone(),
                    name: if group { tr!("Group").into() } else { m.sender_name.clone() },
                    group,
                    last_ts: m.ts,
                    unread: u32::from(new && !seen),
                    marked: false,
                    pinned: false,
                    pin_ts: 0,
                    archived: false,
                    muted: false,
                    favorite: false,
                    preview: m.text.clone(),
                    from_me: m.from_me && m.call.is_none(),
                    status: m.status,
                    read_only: String::new(),
                    verified: false,
                });
            }
        }
        // As the bridge sorts them: pinned, the last pinned first, then by the newest message.
        self.chats.sort_by(|a, b| b.pin_ts.cmp(&a.pin_ts).then(b.last_ts.cmp(&a.last_ts)));
        if seen && new && !existed {
            if let Some(c) = self.chats.iter_mut().find(|c| c.jid == m.chat) {
                c.unread = 0;
            }
            self.send_read(&m.chat);
        }
    }

    /// A click on an audio's button (`at` None) or on its track, `at` seconds in.
    pub(crate) fn play(&mut self, chat: &str, id: &str, secs: u32, at: Option<f64>) {
        match (self.player.of(chat, id).is_some(), at) {
            (true, Some(t)) => self.player.seek(t),
            (true, None) => self.player.toggle(),
            (false, at) => {
                self.player.load(chat, id, secs as f64, at.unwrap_or(0.0));
                self.cmd(json!({"c": "download", "chat": chat, "id": id}));
            }
        }
    }

    /// A photo or video downloaded (or not): it shows, opens or plays.
    fn media_arrived(&mut self, chat: &str, id: &str, path: &str, error: &str) {
        if error.is_empty() {
            if let Some(md) = self.msgs.get_mut(chat).and_then(|l| l.iter_mut().find(|m| m.id == id)).and_then(|m| m.media.as_mut()) {
                md.file = path.to_string();
            }
        }
        let key = (chat.to_string(), id.to_string());
        if self.open_when_ready.as_ref() == Some(&key) {
            self.open_when_ready = None;
            if error.is_empty() {
                self.open_outside(chat, id, path);
            } else {
                self.note(error);
            }
        }
        self.save_arrived(chat, id, error);
        self.viewer_media(chat, id, error);
    }

    /// Opens it outside the app: a video in mpv's window, a photo in the
    /// image viewer.
    pub(crate) fn open_outside(&mut self, chat: &str, id: &str, path: &str) {
        let md = self.msgs.get(chat).and_then(|l| l.iter().find(|m| m.id == id)).and_then(|m| m.media.as_ref());
        match md.filter(|md| md.kind == "video") {
            Some(md) => {
                if let Err(e) = crate::video::external(path, md.gif) {
                    self.note(e);
                }
            }
            None => crate::links::open(path),
        }
    }

    /// Downloading to open outside the app.
    pub(crate) fn opening(&self, chat: &str, id: &str) -> bool {
        self.open_when_ready.as_ref().is_some_and(|(c, i)| c == chat && i == id)
    }

    /// The message's file, when it's on disk.
    pub(crate) fn media_file(&self, chat: &str, id: &str) -> Option<String> {
        let md = self.msgs.get(chat).and_then(|l| l.iter().find(|m| m.id == id)).and_then(|m| m.media.as_ref())?;
        Some(md.file.clone()).filter(|f| !f.is_empty() && std::path::Path::new(f).exists())
    }

    /// Videos play in the viewer where the terminal speaks kitty's
    /// graphics and the setting's on; elsewhere in mpv's window.
    pub(crate) fn plays_inside(&self) -> bool {
        let kitty = self.picker.as_ref().is_some_and(|p| p.protocol_type() == ratatui_image::picker::ProtocolType::Kitty);
        kitty && self.settings.on(crate::config::VIDEO_INLINE)
    }

    /// A click on a photo or video opens it in the viewer, a video playing
    /// at once; without pictures (or, for a video, without kitty's or with
    /// the setting off) it opens outside, once it's downloaded.
    pub(crate) fn open_media(&mut self, h: MediaHit) {
        // A shared place's map opens the place in Maps.
        if let Some(url) = self.msgs.get(&h.chat).and_then(|l| l.iter().find(|m| m.id == h.id)).and_then(|m| m.place.as_ref()).map(|p| p.url.clone()) {
            if !url.is_empty() {
                crate::links::open(&url);
            }
            return;
        }
        let inside = if h.video { self.plays_inside() } else { self.picker.is_some() };
        if inside {
            return self.open_viewer(&h.chat, &h.id, h.video, h.gif);
        }
        if self.opening(&h.chat, &h.id) {
            self.open_when_ready = None;
            return;
        }
        match self.media_file(&h.chat, &h.id) {
            Some(f) => self.open_outside(&h.chat, &h.id, &f),
            None => {
                self.open_when_ready = Some((h.chat.clone(), h.id.clone()));
                self.cmd(json!({"c": "download", "chat": h.chat, "id": h.id}));
            }
        }
    }

    /// A document opens in the system's app for its type, once it's downloaded.
    pub(crate) fn open_document(&mut self, chat: &str, id: &str) {
        if self.opening(chat, id) {
            return;
        }
        match self.media_file(chat, id) {
            Some(f) => crate::links::open(&f),
            None => {
                self.open_when_ready = Some((chat.to_string(), id.to_string()));
                self.note(tr!("Downloading…"));
                self.cmd(json!({"c": "download", "chat": chat, "id": id}));
            }
        }
    }

    /// A photo on screen is fetched by itself, as WhatsApp Web does; only
    /// what WhatsApp's servers still have, the phone isn't asked.
    pub(crate) fn want_photo(&mut self, chat: &str, id: &str) {
        if self.fetched.insert((chat.to_string(), id.to_string())) {
            self.cmd(json!({"c": "download", "chat": chat, "id": id, "auto": true}));
        }
    }

    /// A picture on disk, read off the UI thread the first time it's wanted.
    pub(crate) fn picture(&mut self, path: &str) -> Option<&DynamicImage> {
        if path.is_empty() {
            return None;
        }
        if !self.pictures.contains_key(path) {
            self.pictures.insert(path.to_string(), Picture::Loading);
            let (tx, path) = (self.tx.clone(), path.to_string());
            std::thread::spawn(move || {
                // Big photos come down to what a bubble can show.
                let img = image::open(&path).ok().map(|i| if i.width().max(i.height()) > 1280 { i.thumbnail(1280, 1280) } else { i });
                let _ = tx.send(Ev::Picture(path, img));
            });
        }
        match self.pictures.get(path) {
            Some(Picture::Ready(img)) => Some(img),
            _ => None,
        }
    }

    /// `v` on the sidebar: the open chat's last video, in the viewer.
    fn play_last_video(&mut self) {
        let Some(chat) = self.open.clone() else { return };
        let last = self.msgs.get(&chat).and_then(|l| {
            l.iter().rev().find_map(|m| m.media.as_ref().filter(|md| md.kind == "video").map(|md| (m.id.clone(), md.gif)))
        });
        if let Some((id, gif)) = last {
            self.open_media(MediaHit { rect: Rect::default(), chat, id, video: true, gif });
        }
    }

    /// Space on the sidebar: the open chat's last audio, played or paused.
    fn play_last(&mut self) {
        let Some(chat) = self.open.clone() else { return };
        let last = self.msgs.get(&chat).and_then(|l| l.iter().rev().find_map(|m| audio_of(m).filter(|a| a.playable).map(|a| (m.id.clone(), a.secs))));
        if let Some((id, secs)) = last {
            self.play(&chat, &id, secs, None);
        }
    }

    fn key(&mut self, k: KeyEvent) {
        if k.kind == KeyEventKind::Release {
            return;
        }
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && k.code == KeyCode::Char('c') {
            // Messages picked, or text selected in them, are copied, as
            // WhatsApp Web's; otherwise it quits.
            if self.msg_menu.fwd.picker.is_some() {
                return;
            } else if self.msg_menu.select.is_some() {
                self.copy_picked();
            } else if self.text_sel.active() {
                self.copy_selection();
            } else if self.picked().is_some() {
                self.pick_key(k);
            } else {
                self.quit = true;
            }
            return;
        }
        // The viewer's over everything, also while its video has the screen.
        if self.viewer_key(k) || self.photo_key(k) {
            return;
        }
        let main_view = self.phase == Phase::Ready || (!self.chats.is_empty() && matches!(self.phase, Phase::Starting | Phase::Connecting));
        if !main_view {
            match k.code {
                KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
                KeyCode::Char('r') if matches!(self.phase, Phase::Dead(_)) => self.start(),
                _ => {}
            }
            return;
        }
        // The account menu's and dialogs' first: they cover everything.
        if self.account_key(k) || self.msg_info_key(k) || self.poll_key(k) || self.chat_menu_key(k) || self.msg_menu_key(k) {
            return;
        }
        // The emoji panel's and popup's keys come first, their Esc before the info panel's.
        if self.react_key(k) || self.emoji_panel_key(k) || self.mention_key(k) || self.emoji_key(k) || self.attach_key(k) {
            return;
        }
        let page = (self.msgs_area.height as usize / 2).max(1);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        if k.code == KeyCode::Esc && self.text_sel.active() {
            self.text_sel.clear();
            return;
        }
        // Typing with text selected lets it go and goes on in the box.
        let typing = !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) && matches!(k.code, KeyCode::Char(_) | KeyCode::Backspace);
        if typing && self.text_sel.active() {
            // Vim's yank takes the selection, not the picked message.
            if k.code == KeyCode::Char('y') && (self.normal() || self.vim() && self.focus == Focus::Sidebar) {
                self.copy_selection();
                self.text_sel.clear();
                return;
            }
            self.text_sel.clear();
            if self.open.is_some() && self.focus != Focus::Search && !self.vim() {
                self.focus_input();
            }
        }
        if k.code == KeyCode::Esc && self.profile.is_some() {
            self.profile = None;
            return;
        }
        match k.code {
            KeyCode::Char('n') if ctrl => return self.step_open(1),
            KeyCode::Char('p') if ctrl => return self.step_open(-1),
            // The search, from anywhere, the message box too.
            KeyCode::Char('k' | 'K') if ctrl => {
                self.emoji_panel.open = false;
                self.focus = Focus::Search;
                return;
            }
            KeyCode::Down if alt => return self.step_unread(1),
            KeyCode::Up if alt => return self.step_unread(-1),
            KeyCode::End if ctrl => {
                self.scroll = 0;
                self.msg_menu.pick = None;
                return;
            }
            KeyCode::PageUp => {
                self.scroll += page;
                return;
            }
            KeyCode::PageDown => {
                self.scroll = self.scroll.saturating_sub(page);
                return;
            }
            _ => {}
        }
        match self.focus {
            Focus::Sidebar => self.key_sidebar(k),
            Focus::Search => self.key_search(k),
            Focus::Input if self.normal() => self.normal_key(k),
            // A message picked with ↑: its keys, as slick's.
            Focus::Input if self.picked().is_some() => self.pick_key(k),
            Focus::Input if self.read_only_open() => self.key_read_only(k),
            Focus::Input => self.key_input(k),
        }
    }

    /// Moves the list's cursor. In vim mode the conversation follows it, once
    /// it rests: not every chat passed by is loaded.
    fn move_list(&mut self, delta: isize) {
        self.move_cursor(delta);
        self.preview_due = self.vim().then(|| Instant::now() + Duration::from_millis(150));
    }

    /// Shows the chat under the list's cursor, without Enter and unread till
    /// the keys go to it. A message being edited keeps its chat.
    fn preview(&mut self) {
        self.preview_due = None;
        if !self.vim() || self.focus != Focus::Sidebar || self.msg_menu.editing.is_some() {
            return;
        }
        if let Some(Item::Chat(c)) = self.current() {
            if self.open.as_ref() != Some(&c.jid) {
                self.open_chat_as(c.jid, false);
            }
        }
    }

    fn key_sidebar(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => self.move_list(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_list(1),
            KeyCode::Home | KeyCode::Char('g') => self.move_list(isize::MIN / 2),
            KeyCode::End | KeyCode::Char('G') => self.move_list(isize::MAX / 2),
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => {
                if let Some(item) = self.current() {
                    self.activate(item);
                }
            }
            KeyCode::Char('/') => self.focus = Focus::Search,
            KeyCode::Char('1') => self.set_filter(Filter::All),
            KeyCode::Char('2') => self.set_filter(Filter::Unread),
            KeyCode::Char('3') => self.set_filter(Filter::Favorites),
            KeyCode::Char('4') => self.set_filter(Filter::Groups),
            KeyCode::Char('m') => self.chat_menu_here(),
            _ if self.chat_key_here(k) => {}
            KeyCode::Left | KeyCode::Char('h') if self.archived => self.show_archived(false),
            KeyCode::Tab if self.open.is_some() => {
                // The chat under the cursor, if it was about to show.
                if self.preview_due.is_some() {
                    self.preview();
                }
                self.focus_messages();
            }
            // Ctrl+I is Tab to the terminal; `i` here instead.
            KeyCode::Char('i') => self.toggle_profile(),
            KeyCode::Char('I') => self.chat_photo(),
            KeyCode::Char(',') => self.open_account_menu(),
            KeyCode::Char('?') => self.open_shortcuts(),
            KeyCode::Char(' ') => self.play_last(),
            KeyCode::Char('v') => self.play_last_video(),
            // Out of the archived chats once nothing's searched.
            KeyCode::Esc if self.archived && self.search.is_empty() => self.show_archived(false),
            KeyCode::Esc if self.search.is_empty() && self.open.is_some() && !self.vim() => self.close_chat(),
            KeyCode::Esc => {
                self.search.clear();
                self.found = None;
            }
            KeyCode::Char('q') => self.quit = true,
            _ => {}
        }
    }

    fn key_search(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Esc => {
                self.search.clear();
                self.found = None;
                self.focus = Focus::Sidebar;
                self.cursor_to_first();
            }
            KeyCode::Up => self.move_cursor(-1),
            KeyCode::Down => self.move_cursor(1),
            KeyCode::Enter => {
                if let Some(item) = self.current() {
                    self.activate(item);
                }
            }
            KeyCode::Backspace => {
                if self.search.pop().is_none() {
                    self.focus = Focus::Sidebar;
                }
                self.searched();
            }
            KeyCode::Char(c) if !k.modifiers.contains(KeyModifiers::CONTROL) => {
                self.search.push(c);
                self.searched();
            }
            _ => {}
        }
    }

    /// To the open chat: its message box, or only its messages to pick
    /// when it takes none.
    pub fn focus_input(&mut self) {
        self.focus = Focus::Input;
        self.insert = true;
        self.read_seen();
    }

    /// To the open chat: in vim mode, to its messages in normal mode, the
    /// last one on screen picked (by the next draw) to move from; else, to
    /// its message box.
    pub fn focus_messages(&mut self) {
        self.focus_input();
        if self.vim() {
            self.insert = false;
            self.msg_menu.pick = None;
        }
    }

    /// Esc with nothing to give up: to normal mode, or out of the chat.
    fn leave_input(&mut self) {
        if self.vim() {
            self.focus_messages();
        } else {
            self.close_chat();
        }
    }

    /// The open chat takes no messages from you (only admins send).
    pub(crate) fn read_only_open(&self) -> bool {
        self.open.as_deref().and_then(|j| self.chat(j)).is_some_and(|c| !c.read_only.is_empty())
    }

    /// The keys of a chat that takes no messages: ↑ or k picks the newest.
    fn key_read_only(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Esc => self.close_chat(),
            KeyCode::Tab => self.focus = Focus::Sidebar,
            _ if crate::msgmenu::nav_delta(k) == Some(-1) => {
                self.start_pick();
            }
            _ => {}
        }
    }

    fn set_filter(&mut self, f: Filter) {
        self.filter = f;
        self.cursor_to_first();
    }

    fn cursor_to_first(&mut self) {
        self.cursor = None;
        self.side_offset = 0;
        self.follow = true;
    }

    /// Forget both displayed results and a search still waiting to be sent.
    pub(crate) fn clear_search(&mut self) {
        self.search.clear();
        self.found = None;
        self.search_due = None;
    }

    /// The search text changed: the old answer no longer fits; ask again
    /// once typing pauses.
    fn searched(&mut self) {
        self.found = None;
        self.search_due = (!self.search.trim().is_empty()).then(|| Instant::now() + Duration::from_millis(250));
        self.cursor_to_first();
    }

    /// Up or down a line of the message box as it's drawn, keeping the
    /// column. Past the first or last line the conversation scrolls, as in slick.
    fn caret_line(&mut self, delta: isize) {
        let len = self.input.chars().count();
        let (row, col) = crate::ui::caret_pos(&self.input, self.caret, self.input_width);
        let target = row.checked_add_signed(delta);
        let mut best = None;
        for i in 0..=len {
            let (r, c) = crate::ui::caret_pos(&self.input, i, self.input_width);
            if Some(r) == target && c <= col {
                best = Some(i);
            } else if target.is_some_and(|t| r > t) {
                break;
            }
        }
        match best {
            Some(i) => self.caret = i,
            None if delta < 0 => self.scroll += 1,
            None => self.scroll = self.scroll.saturating_sub(1),
        }
    }

    /// Ctrl+←: the start of this word, or of the one before.
    fn word_left(&self) -> usize {
        let chars: Vec<char> = self.input.chars().collect();
        let mut i = self.caret;
        while i > 0 && !chars[i - 1].is_alphanumeric() {
            i -= 1;
        }
        while i > 0 && chars[i - 1].is_alphanumeric() {
            i -= 1;
        }
        i
    }

    /// Ctrl+→: the end of this word, or of the next one.
    fn word_right(&self) -> usize {
        let chars: Vec<char> = self.input.chars().collect();
        let mut i = self.caret;
        while i < chars.len() && !chars[i].is_alphanumeric() {
            i += 1;
        }
        while i < chars.len() && chars[i].is_alphanumeric() {
            i += 1;
        }
        i
    }

    fn key_input(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if self.format_key(k) {
            return;
        }
        match k.code {
            KeyCode::Enter if !self.sends(k) => self.newline(),
            KeyCode::Enter if self.msg_menu.editing.is_some() => self.send_edit(),
            KeyCode::Enter => self.send(),
            KeyCode::Esc if self.msg_menu.editing.is_some() => self.cancel_edit(),
            KeyCode::Esc if self.replying() => self.cancel_reply(),
            KeyCode::Esc => self.leave_input(),
            KeyCode::Tab => self.focus = Focus::Sidebar,
            KeyCode::Backspace if self.caret > 0 => {
                self.caret -= 1;
                self.remove_at(self.caret);
            }
            KeyCode::Delete if self.caret < self.input.chars().count() => self.remove_at(self.caret),
            KeyCode::Left if ctrl => self.caret = self.word_left(),
            KeyCode::Right if ctrl => self.caret = self.word_right(),
            KeyCode::Left => self.caret = self.caret.saturating_sub(1),
            KeyCode::Right => self.caret = (self.caret + 1).min(self.input.chars().count()),
            // As in slick: Up in an empty box picks the newest message, to
            // act on it (E edits yours).
            KeyCode::Up if self.input.is_empty() && self.start_pick() => {}
            KeyCode::Up => self.caret_line(-1),
            KeyCode::Down => self.caret_line(1),
            KeyCode::Home => self.caret = 0,
            KeyCode::End => self.caret = self.input.chars().count(),
            KeyCode::Char('u') if ctrl => {
                self.input.clear();
                self.caret = 0;
            }
            KeyCode::Char('w') if ctrl => {
                let chars: Vec<char> = self.input.chars().collect();
                let mut i = self.caret;
                while i > 0 && chars[i - 1] == ' ' {
                    i -= 1;
                }
                while i > 0 && chars[i - 1] != ' ' {
                    i -= 1;
                }
                self.input = chars[..i].iter().chain(&chars[self.caret..]).collect();
                self.caret = i;
            }
            KeyCode::Char(c) if !ctrl => self.insert(&c.to_string()),
            _ => {}
        }
    }

    /// Enter sends and Alt or Shift+Enter breaks the line, or the other way
    /// round, as the settings have it.
    pub(crate) fn sends(&self, k: KeyEvent) -> bool {
        let modified = k.modifiers.intersects(KeyModifiers::ALT | KeyModifiers::SHIFT);
        modified != self.settings.on(crate::config::ENTER_SENDS)
    }

    fn byte_at(&self, caret: usize) -> usize {
        self.input.char_indices().nth(caret).map_or(self.input.len(), |(i, _)| i)
    }

    pub(crate) fn insert(&mut self, s: &str) {
        if self.read_only_open() {
            return;
        }
        let at = self.byte_at(self.caret);
        let s = s.replace("\r\n", "\n").replace('\r', "\n");
        self.input.insert_str(at, &s);
        self.caret += s.chars().count();
    }

    fn remove_at(&mut self, caret: usize) {
        let at = self.byte_at(caret);
        if at < self.input.len() {
            self.input.remove(at);
        }
    }

    fn send(&mut self) {
        let Some(chat) = self.open.clone() else { return };
        let text = self.input.trim().to_string();
        if text.is_empty() {
            return;
        }
        if self.phase != Phase::Ready {
            return self.note(tr!("Still connecting; try again in a moment."));
        }
        let reply = self.take_reply(&chat);
        let text = self.mention_text(&chat, text);
        self.cmd(json!({"c": "send", "chat": chat, "text": text, "reply": reply}));
        self.input.clear();
        self.caret = 0;
        self.scroll = 0;
    }

    fn mouse(&mut self, m: MouseEvent) {
        // The divider being dragged keeps the mouse until let go; so does a
        // selection being dragged over the messages.
        if self.divider_held(m) || self.select_held(m) {
            return;
        }
        // A click anywhere drops the selection; one on text may start another.
        if matches!(m.kind, MouseEventKind::Down(_)) {
            self.text_sel.clear();
        }
        if self.viewer_mouse(m) || self.photo_mouse(m) || self.who_mouse(m) || self.msg_info_mouse(m) || self.poll_mouse(m) || self.chat_menu_mouse(m) || self.account_mouse(m) || self.msg_menu_mouse(m) || self.emoji_panel_mouse(m) || self.emoji_click(m) || self.mention_click(m) || self.attach_mouse(m) || self.react_mouse(m) {
            return;
        }
        if self.divider_mouse(m) {
            return;
        }
        let at = Position::new(m.column, m.row);
        // Vim mode: a click on the conversation goes to it, as `l` does.
        if self.peeking() && self.open.is_some() && m.kind == MouseEventKind::Down(MouseButton::Left) && self.msgs_area.contains(at) {
            self.focus_messages();
        }
        match m.kind {
            MouseEventKind::ScrollUp if self.panel_area.contains(at) => {
                if let Some(p) = self.profile.as_mut() {
                    p.scroll = p.scroll.saturating_sub(3);
                }
            }
            MouseEventKind::ScrollDown if self.panel_area.contains(at) => {
                if let Some(p) = self.profile.as_mut() {
                    p.scroll += 3;
                }
            }
            MouseEventKind::Down(MouseButton::Left) if self.panel_close.contains(at) => self.profile = None,
            MouseEventKind::Down(MouseButton::Left) if self.panel_maps.contains(at) => {
                let url = self.profile.as_ref().and_then(|p| p.data.as_ref()).map(|d| d.maps.clone()).unwrap_or_default();
                if !url.is_empty() {
                    crate::links::open(&url);
                }
            }
            MouseEventKind::Down(MouseButton::Left) if self.profile.as_ref().is_some_and(|p| p.pic_area.contains(at)) => self.open_photo(),
            MouseEventKind::Down(MouseButton::Left) if self.panel_week.contains(at) => {
                if let Some(p) = self.profile.as_mut() {
                    p.week = !p.week;
                }
            }
            MouseEventKind::Down(MouseButton::Left) if self.panel_area.contains(at) => {
                let hit = self.panel_hits.iter().find(|(r, _)| r.contains(at)).map(|(_, j)| j.clone());
                if let Some(jid) = hit {
                    let name = self.profile.as_ref().and_then(|p| p.data.as_ref()).and_then(|d| d.members.iter().find(|m| m.jid == jid)).map(|m| m.name.clone());
                    if let Some(n) = name {
                        self.names.entry(jid.clone()).or_insert(n);
                    }
                    self.open_chat(jid);
                    self.focus_input();
                }
            }
            MouseEventKind::Down(MouseButton::Left) if self.newest_btn.contains(at) => self.scroll = 0,
            MouseEventKind::Down(MouseButton::Left) if self.audio_hits.iter().any(|h| h.play.contains(at) || h.track.contains(at)) => {
                let h = self.audio_hits.iter().find(|h| h.play.contains(at) || h.track.contains(at)).cloned().unwrap();
                // The track's last cell is the end; mpv's length is better than the message's.
                let dur = self.player.of(&h.chat, &h.id).map(|n| n.dur).filter(|&d| d > 0.0).unwrap_or(h.secs as f64);
                let seek = (h.track.contains(at) && dur > 0.0).then(|| {
                    let frac = (m.column - h.track.x) as f64 / h.track.width.saturating_sub(1).max(1) as f64;
                    frac.clamp(0.0, 1.0) * dur
                });
                self.play(&h.chat, &h.id, h.secs, seek);
            }
            MouseEventKind::Down(MouseButton::Left) if self.media_hits.iter().any(|h| h.rect.contains(at)) => {
                let h = self.media_hits.iter().find(|h| h.rect.contains(at)).cloned().unwrap();
                self.open_media(h);
            }
            MouseEventKind::Down(MouseButton::Left) if self.more_hits.iter().any(|(r, ..)| r.contains(at)) => {
                let hit = self.more_hits.iter().find(|(r, ..)| r.contains(at)).map(|(_, id, grow)| (id.clone(), *grow));
                if let (Some((id, grow)), Some(chat)) = (hit, self.open.clone()) {
                    // It grows downward: what's over it stays put.
                    self.scroll += grow;
                    self.expanded.insert((chat, id));
                }
            }
            MouseEventKind::Down(MouseButton::Left) if self.msgs_area.contains(at) && self.msg_links.iter().any(|(r, _)| r.contains(at)) => {
                if let Some((_, url)) = self.msg_links.iter().find(|(r, _)| r.contains(at)).cloned() {
                    if let Some(link) = url.strip_prefix(crate::poll::LINK) {
                        return self.poll_click(link);
                    }
                    match url.strip_prefix(crate::markup::MENTION) {
                        // "@todos" is nobody in particular.
                        Some("") => {}
                        Some(jid) => {
                            let jid = jid.to_string();
                            let name = self.open.as_ref().and_then(|c| self.msgs.get(c)).and_then(|l| l.iter().flat_map(|m| &m.mentions).find(|x| x.jid == jid)).map(|x| x.name.clone());
                            if let Some(n) = name {
                                self.names.entry(jid.clone()).or_insert(n);
                            }
                            self.show_profile(jid);
                        }
                        None => crate::links::open(&url),
                    }
                }
            }
            MouseEventKind::Down(MouseButton::Left) if self.msgs_area.contains(at) && self.sender_hits.iter().any(|(r, _)| r.contains(at)) => {
                if let Some((_, jid)) = self.sender_hits.iter().find(|(r, _)| r.contains(at)).cloned() {
                    // Their name in the group while the panel loads, not just a number.
                    let name = self.open.as_ref().and_then(|c| self.msgs.get(c)).and_then(|l| l.iter().rev().find(|m| m.sender == jid)).map(|m| m.sender_name.clone());
                    if let Some(n) = name.filter(|n| !n.is_empty()) {
                        self.names.entry(jid.clone()).or_insert(n);
                    }
                    self.show_profile(jid);
                }
            }
            // On text but none of the above: a selection, or a double or triple click.
            MouseEventKind::Down(MouseButton::Left) if self.msgs_area.contains(at) => self.select_press(at),
            MouseEventKind::Down(MouseButton::Left) if self.header_area.contains(at) => self.toggle_profile(),
            MouseEventKind::Down(MouseButton::Left) if self.search_area.contains(at) => self.focus = Focus::Search,
            // A notch goes a fair way, as WhatsApp Web's wheel does.
            MouseEventKind::ScrollUp if self.msgs_area.contains(at) => self.scroll += WHEEL_LINES,
            MouseEventKind::ScrollDown if self.msgs_area.contains(at) => self.scroll = self.scroll.saturating_sub(WHEEL_LINES),
            MouseEventKind::ScrollUp if self.side_list.contains(at) => {
                self.side_offset = self.side_offset.saturating_sub(WHEEL_CHATS);
                self.follow = false;
            }
            MouseEventKind::ScrollDown if self.side_list.contains(at) => {
                self.side_offset += WHEEL_CHATS;
                self.follow = false;
            }
            MouseEventKind::Down(MouseButton::Left) if self.side_list.contains(at) => {
                let key = self.side_hits.iter().find(|(r, _)| r.contains(at)).map(|(_, k)| k.clone());
                if let Some(item) = key.and_then(|k| self.items().into_iter().find(|i| i.key().as_ref() == Some(&k))) {
                    self.activate(item);
                }
            }
            MouseEventKind::Down(MouseButton::Left) if self.chips.iter().any(|(r, _)| r.contains(at)) => {
                let f = self.chips.iter().find(|(r, _)| r.contains(at)).map(|(_, f)| *f).unwrap();
                self.set_filter(f);
            }
            MouseEventKind::Down(MouseButton::Left) if self.input_area.contains(at) && self.open.is_some() => {
                self.focus_input();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut app = App::without_bridge(tx, None, false);
        app.phase = Phase::Ready;
        // Whatever this machine's config says.
        app.settings.put(crate::config::VIM_MODE, false);
        app
    }

    fn chat(jid: &str, unread: u32) -> Chat {
        serde_json::from_value(json!({
            "jid": jid, "name": jid, "last_ts": 0, "unread": unread, "pinned": false,
            "archived": false, "muted": false, "preview": "", "from_me": false,
        }))
        .unwrap()
    }

    fn msg(chat: &str, id: &str, ts: i64, extra: Value) -> Msg {
        let mut v = json!({"chat": chat, "id": id, "sender": "x@s.whatsapp.net", "sender_name": "X", "from_me": false, "ts": ts, "text": "hi", "status": 0});
        if let (Some(o), Value::Object(e)) = (v.as_object_mut(), extra) {
            o.extend(e);
        }
        serde_json::from_value(v).unwrap()
    }

    fn press(app: &mut App, code: KeyCode, mods: KeyModifiers) {
        app.key(KeyEvent::new(code, mods));
    }

    fn plain(app: &mut App, code: KeyCode) {
        press(app, code, KeyModifiers::NONE);
    }

    /// Two chats, "a" open with three messages, the message box focused.
    fn opened() -> App {
        let mut app = app();
        app.chats = vec![chat("a", 0), chat("b", 0)];
        app.msgs.insert("a".into(), vec![msg("a", "1", 1, json!({})), msg("a", "2", 2, json!({})), msg("a", "3", 3, json!({}))]);
        app.open_chat("a".into());
        app.focus_input();
        app
    }

    #[test]
    fn esc_closes_the_chat_and_keeps_it() {
        let mut app = opened();
        app.input = "draft".into();
        plain(&mut app, KeyCode::Esc);
        assert_eq!(app.open, None);
        assert!(app.focus == Focus::Sidebar);
        assert!(app.chats.iter().any(|c| c.jid == "a" && !c.archived));
        assert_eq!(app.msgs["a"].len(), 3);
        app.open_chat("a".into());
        assert_eq!(app.input, "draft");
    }

    #[test]
    fn a_merged_chat_stays_open_with_its_draft() {
        let mut app = opened();
        app.drafts.texts.insert("b".into(), "for b".into());
        app.input = "draft".into();
        app.on_bridge(Event::Merged { chat: "a".into(), into: "n".into() });
        assert_eq!(app.open.as_deref(), Some("n"));
        assert_eq!(app.input, "draft");
        assert!(!app.msgs.contains_key("a"));
        app.on_bridge(Event::Merged { chat: "b".into(), into: "m".into() });
        assert_eq!(app.drafts.texts.get("m").map(String::as_str), Some("for b"));
        app.restore_drafts([("b".to_string(), "older".to_string()), ("c".to_string(), "kept".to_string())].into());
        assert_eq!(app.drafts.texts.get("m").map(String::as_str), Some("for b"));
        assert_eq!(app.drafts.texts.get("c").map(String::as_str), Some("kept"));
    }

    #[test]
    fn esc_gives_up_the_reply_first() {
        let mut app = opened();
        press(&mut app, KeyCode::Char('r'), KeyModifiers::ALT);
        assert!(app.replying());
        plain(&mut app, KeyCode::Esc);
        assert!(!app.replying());
        assert_eq!(app.open.as_deref(), Some("a"));
        plain(&mut app, KeyCode::Esc);
        assert_eq!(app.open, None);
    }

    #[test]
    fn esc_on_the_list_closes_the_chat_and_tab_does_not() {
        let mut app = opened();
        plain(&mut app, KeyCode::Tab);
        assert!(app.focus == Focus::Sidebar);
        assert_eq!(app.open.as_deref(), Some("a"));
        plain(&mut app, KeyCode::Esc);
        assert_eq!(app.open, None);
    }

    #[test]
    fn enter_opens_a_forwarded_photo() {
        let mut app = opened();
        let photo = json!({"forwarded": 1, "text": "📷 Photo", "media": {"kind": "image", "mime": "image/jpeg"}});
        app.msgs.get_mut("a").unwrap().push(msg("a", "fwd", 4, photo));
        plain(&mut app, KeyCode::Up);
        assert_eq!(app.picked(), Some(("a".into(), "fwd".into())));
        plain(&mut app, KeyCode::Enter);
        assert_eq!(app.open_when_ready, Some(("a".into(), "fwd".into())));
    }

    #[test]
    fn picked_message_keys() {
        let mut app = opened();
        plain(&mut app, KeyCode::Up);
        plain(&mut app, KeyCode::Char('g'));
        assert_eq!(app.picked(), Some(("a".into(), "1".into())));
        press(&mut app, KeyCode::Char('G'), KeyModifiers::SHIFT);
        assert_eq!(app.picked(), Some(("a".into(), "3".into())));
        plain(&mut app, KeyCode::Char('k'));
        press(&mut app, KeyCode::Char('r'), KeyModifiers::ALT);
        assert_eq!(app.msg_menu.replies.get("a").map(String::as_str), Some("2"));
        assert!(app.picked().is_none());
    }

    #[test]
    fn ctrl_c_on_a_picked_message_does_not_quit() {
        let mut app = opened();
        let photo = json!({"text": "📷 Photo", "media": {"kind": "image", "mime": "image/jpeg"}});
        app.msgs.get_mut("a").unwrap().push(msg("a", "p", 4, photo));
        plain(&mut app, KeyCode::Up);
        press(&mut app, KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert!(!app.quit);
    }

    #[test]
    fn chat_letters_on_the_list() {
        let mut app = opened();
        plain(&mut app, KeyCode::Tab);
        plain(&mut app, KeyCode::Delete);
        assert!(app.chat_menu.popup.is_some());
        assert!(app.chats.iter().any(|c| c.jid == "a"));
        plain(&mut app, KeyCode::Delete);
        assert!(app.chat_menu.popup.is_none());
        assert!(!app.chats.iter().any(|c| c.jid == "a"));
        assert_eq!(app.open, None);
    }

    #[test]
    fn clear_asks_before() {
        let mut app = opened();
        plain(&mut app, KeyCode::Tab);
        plain(&mut app, KeyCode::Char('c'));
        assert_eq!(app.msgs["a"].len(), 3);
        plain(&mut app, KeyCode::Enter);
        assert!(app.msgs["a"].is_empty());
    }

    #[test]
    fn alt_down_opens_the_next_unread() {
        let mut app = app();
        app.chats = vec![chat("a", 0), chat("b", 2), chat("c", 0), chat("d", 1)];
        app.open_chat("a".into());
        press(&mut app, KeyCode::Down, KeyModifiers::ALT);
        assert_eq!(app.open.as_deref(), Some("b"));
        press(&mut app, KeyCode::Down, KeyModifiers::ALT);
        assert_eq!(app.open.as_deref(), Some("d"));
        press(&mut app, KeyCode::Down, KeyModifiers::ALT);
        assert_eq!(app.open.as_deref(), Some("b"));
        press(&mut app, KeyCode::Up, KeyModifiers::ALT);
        assert_eq!(app.open.as_deref(), Some("d"));
    }

    #[test]
    fn ctrl_end_goes_to_the_newest() {
        let mut app = opened();
        app.scroll = 40;
        press(&mut app, KeyCode::End, KeyModifiers::CONTROL);
        assert_eq!(app.scroll, 0);
    }

    /// "a" open with a document in it, picked; its saves go to `dir`.
    fn with_document(dir: &std::path::Path) -> (App, std::sync::mpsc::Receiver<Ev>) {
        let mut app = opened();
        let (tx, rx) = std::sync::mpsc::channel();
        app.tx = tx;
        app.saves = crate::save::Saves::into_dir(dir);
        let doc = json!({"text": "📄 report.pdf", "media": {"kind": "document", "mime": "application/pdf", "name": "report.pdf"}});
        app.msgs.get_mut("a").unwrap().push(msg("a", "doc", 4, doc));
        plain(&mut app, KeyCode::Up);
        assert_eq!(app.picked(), Some(("a".into(), "doc".into())));
        (app, rx)
    }

    fn next(app: &mut App, rx: &std::sync::mpsc::Receiver<Ev>) {
        let ev = rx.recv_timeout(Duration::from_secs(10)).expect("an event");
        app.on(ev);
    }

    #[test]
    fn b_downloads_then_saves_a_document() {
        let dir = crate::save::tests::Dir::new("app-b");
        let cached = dir.file("cached", "pdf");
        let out = dir.0.join("Downloads");
        let (mut app, rx) = with_document(&out);
        plain(&mut app, KeyCode::Char('b'));
        plain(&mut app, KeyCode::Char('b'));
        assert_eq!(app.saves.waiting(), [("doc", false)], "asked for once");
        // Another message's file isn't the one waited for.
        app.media_arrived("a", "1", "", "gone");
        assert_eq!(app.saves.waiting().len(), 1);
        app.media_arrived("a", "doc", &cached.to_string_lossy(), "");
        next(&mut app, &rx);
        assert!(app.saves.waiting().is_empty());
        assert_eq!(std::fs::read_to_string(out.join("report.pdf")).unwrap(), "pdf");
        assert!(app.notice.as_ref().is_some_and(|(n, _)| n.contains("report.pdf")));
        // Again: it's there already, no second copy.
        plain(&mut app, KeyCode::Char('b'));
        assert!(app.saves.waiting().is_empty());
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1);
    }

    #[test]
    fn a_failed_download_ends_the_save() {
        let dir = crate::save::tests::Dir::new("app-failed");
        let (mut app, _rx) = with_document(&dir.0);
        plain(&mut app, KeyCode::Char('b'));
        plain(&mut app, KeyCode::Char('s'));
        assert_eq!(app.saves.waiting(), [("doc", false), ("doc", true)]);
        app.media_arrived("a", "doc", "", "Media unavailable");
        assert!(app.saves.waiting().is_empty());
        assert_eq!(app.notice.as_ref().map(|(n, _)| n.as_str()), Some("Media unavailable"));
    }

    #[test]
    fn a_cancelled_save_as_saves_nothing() {
        let dir = crate::save::tests::Dir::new("app-cancel");
        let cached = dir.file("cached", "pdf");
        let (mut app, rx) = with_document(&dir.0.join("out"));
        app.msgs.get_mut("a").unwrap().last_mut().unwrap().media.as_mut().unwrap().file = cached.to_string_lossy().into();
        plain(&mut app, KeyCode::Char('s'));
        assert_eq!(app.saves.waiting(), [("doc", true)]);
        // In tests the chooser answers as if cancelled.
        next(&mut app, &rx);
        assert!(app.saves.waiting().is_empty());
        assert!(!dir.0.join("out").exists());
    }

    #[test]
    fn a_save_over_after_signing_out_says_nothing() {
        let dir = crate::save::tests::Dir::new("app-signed-out");
        let cached = dir.file("cached", "pdf");
        let (mut app, rx) = with_document(&dir.0.join("out"));
        app.msgs.get_mut("a").unwrap().last_mut().unwrap().media.as_mut().unwrap().file = cached.to_string_lossy().into();
        plain(&mut app, KeyCode::Char('b'));
        app.saves = crate::save::Saves::into_dir(&dir.0);
        next(&mut app, &rx);
        assert!(app.notice.is_none());
    }

    #[test]
    fn the_message_menu_saves_only_files() {
        let dir = crate::save::tests::Dir::new("app-menu");
        let (mut app, _rx) = with_document(&dir.0);
        // Reply, React, Forward, then Download.
        plain(&mut app, KeyCode::Char('m'));
        for _ in 0..3 {
            plain(&mut app, KeyCode::Down);
        }
        plain(&mut app, KeyCode::Enter);
        assert_eq!(app.saves.waiting(), [("doc", false)]);
        // A message of text has nothing to save.
        plain(&mut app, KeyCode::Up);
        plain(&mut app, KeyCode::Char('b'));
        plain(&mut app, KeyCode::Char('s'));
        assert_eq!(app.saves.waiting().len(), 1);
    }

    #[test]
    fn alt_f_goes_straight_to_the_file_chooser() {
        let mut app = opened();
        let (tx, rx) = std::sync::mpsc::channel();
        app.tx = tx;
        // From the list, with the clip's menu open: the box gets the keys.
        plain(&mut app, KeyCode::Tab);
        press(&mut app, KeyCode::Char('a'), KeyModifiers::ALT);
        assert!(app.attach.menu.is_some());
        press(&mut app, KeyCode::Char('f'), KeyModifiers::ALT);
        assert!(app.attach.menu.is_none());
        assert!(app.focus == Focus::Input);
        assert!(matches!(rx.recv_timeout(Duration::from_secs(10)), Ok(Ev::Attach(crate::attach::Ev::Picked { chat, res: Ok(v) })) if chat == "a" && v.is_empty()));
    }

    #[test]
    fn alt_f_needs_a_chat_that_takes_messages() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = opened();
        app.tx = tx;
        app.chats[0].read_only = "admins".into();
        press(&mut app, KeyCode::Char('f'), KeyModifiers::ALT);
        app.close_chat();
        press(&mut app, KeyCode::Char('f'), KeyModifiers::ALT);
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
    }

    /// `opened`, in vim mode with the terminal focused, over the messages.
    fn vim_opened() -> App {
        let mut app = opened();
        app.settings.put(crate::config::VIM_MODE, true);
        app.focused = true;
        app.focus_messages();
        app
    }

    fn draw(app: &mut App) -> String {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
        term.draw(|f| crate::ui::draw(f, app)).unwrap();
        term.backend().to_string()
    }

    fn chats_again(app: &mut App) {
        let chats = app.chats.clone();
        app.on_bridge(Event::Chats { chats });
    }

    fn unread(app: &App, jid: &str) -> u32 {
        app.chat(jid).unwrap().unread
    }

    #[test]
    fn in_a_group_one_who_stops_typing_leaves_the_others() {
        let mut app = opened();
        let typing = |app: &mut App, from: &str, on: bool| app.on_bridge(Event::Typing { chat: "a".into(), from: from.into(), who: from.into(), on });
        let who = |app: &App| app.typing.get("a").map(|l| l.iter().map(|(j, ..)| j.clone()).collect::<Vec<_>>()).unwrap_or_default();
        typing(&mut app, "ana", true);
        typing(&mut app, "bia", true);
        typing(&mut app, "bia", false);
        assert_eq!(who(&app), ["ana"]);
        app.on_bridge(Event::Message { msg: msg("a", "4", 4, json!({"sender": "bia"})), new: true });
        assert_eq!(who(&app), ["ana"]);
        app.on_bridge(Event::Message { msg: msg("a", "5", 5, json!({"sender": "ana"})), new: true });
        assert!(app.typing.is_empty());
    }

    #[test]
    fn a_poll_shows_its_votes_and_enter_opens_who_voted() {
        let mut app = opened();
        let poll = json!({"text": "📊 Lunch?", "poll": {"name": "Lunch?", "options": [
            {"name": "Pizza", "count": 1, "by": [{"jid": "ana@s.whatsapp.net", "name": "Ana"}]}, {"name": "Sushi"}]}});
        app.on_bridge(Event::Message { msg: msg("a", "p", 9, poll), new: true });
        let screen = draw(&mut app);
        assert!(screen.contains("  Lunch?") && screen.contains("Pizza") && !screen.contains("Ana"), "{screen}");
        let at = |app: &App, link: &str| app.msg_links.iter().find(|(_, l)| l == link).map(|(r, _)| *r);
        assert!(at(&app, "wa-poll:1:p").is_some());
        plain(&mut app, KeyCode::Up);
        plain(&mut app, KeyCode::Enter);
        let screen = draw(&mut app);
        assert!(screen.contains("▸") && screen.contains("Ana"), "{screen}");
        plain(&mut app, KeyCode::Esc);
        assert!(app.poll_view.is_none());
        draw(&mut app);
        let r = at(&app, "wa-poll::p").unwrap();
        app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: r.x, row: r.y, modifiers: KeyModifiers::NONE });
        assert!(app.poll_view.is_some());
    }

    #[test]
    fn vim_mode_is_off_by_default() {
        assert!(!crate::config::VIM_MODE.default);
        let mut app = opened();
        app.focused = true;
        app.close_chat();
        app.cursor = Some("c:a".into());
        plain(&mut app, KeyCode::Enter);
        // Typing goes to the box at once, and moving in the list opens nothing.
        for c in "dale".chars() {
            plain(&mut app, KeyCode::Char(c));
        }
        assert_eq!(app.input, "dale");
        plain(&mut app, KeyCode::Tab);
        plain(&mut app, KeyCode::Char('j'));
        assert!(app.preview_due.is_none());
        assert_eq!(app.open.as_deref(), Some("a"));
        // The open chat is still read as it goes, from the list too.
        app.chats.iter_mut().find(|c| c.jid == "a").unwrap().unread = 1;
        chats_again(&mut app);
        assert_eq!(unread(&app, "a"), 0);
    }

    #[test]
    fn vim_esc_goes_from_insert_to_normal_to_the_list_and_keeps_the_chat() {
        let mut app = vim_opened();
        plain(&mut app, KeyCode::Char('i'));
        for c in "draft".chars() {
            plain(&mut app, KeyCode::Char(c));
        }
        plain(&mut app, KeyCode::Esc);
        assert!(app.normal());
        plain(&mut app, KeyCode::Esc);
        assert!(app.focus == Focus::Sidebar);
        plain(&mut app, KeyCode::Esc);
        assert_eq!(app.open.as_deref(), Some("a"));
        assert_eq!(app.input, "draft");
        plain(&mut app, KeyCode::Tab);
        assert!(app.normal());
    }

    #[test]
    fn vim_h_and_l_move_between_the_panels() {
        let mut app = vim_opened();
        for (out, back) in [(KeyCode::Char('h'), KeyCode::Char('l')), (KeyCode::Left, KeyCode::Right)] {
            plain(&mut app, out);
            assert!(app.focus == Focus::Sidebar);
            plain(&mut app, back);
            assert!(app.normal());
        }
    }

    #[test]
    fn vim_jk_move_and_i_a_type() {
        let mut app = vim_opened();
        plain(&mut app, KeyCode::Char('k'));
        assert_eq!(app.picked(), Some(("a".into(), "2".into())));
        plain(&mut app, KeyCode::Char('j'));
        plain(&mut app, KeyCode::Char('j'));
        assert_eq!(app.picked(), Some(("a".into(), "3".into())), "held at the newest");
        plain(&mut app, KeyCode::Char('z'));
        assert_eq!(app.input, "");
        plain(&mut app, KeyCode::Char('i'));
        assert!(app.composing());
        plain(&mut app, KeyCode::Char('x'));
        assert_eq!(app.input, "x");
        plain(&mut app, KeyCode::Esc);
        plain(&mut app, KeyCode::Char('a'));
        assert!(app.composing());
    }

    #[test]
    fn vim_preview_is_not_read_until_entered() {
        for enter in [KeyCode::Enter, KeyCode::Tab, KeyCode::Char('l')] {
            let mut app = vim_opened();
            app.chats[1].unread = 2;
            plain(&mut app, KeyCode::Char('h'));
            app.cursor = Some("c:a".into());
            plain(&mut app, KeyCode::Char('j'));
            assert_eq!(app.open.as_deref(), Some("a"), "only once it rests");
            assert!(app.preview_due.is_some());
            app.preview();
            assert_eq!(app.open.as_deref(), Some("b"));
            assert!(app.focus == Focus::Sidebar && app.peeking() && !app.seen("b"));
            // Each of these read the open chat.
            chats_again(&mut app);
            app.set_focused(false);
            app.set_focused(true);
            assert_eq!(unread(&app, "b"), 2);
            app.upsert(msg("b", "9", 9, json!({})), true);
            assert_eq!(unread(&app, "b"), 3);
            app.cursor = Some("c:b".into());
            plain(&mut app, enter);
            assert!(app.normal() && app.seen("b"));
            assert_eq!(unread(&app, "b"), 0);
        }
    }

    #[test]
    fn vim_tab_enters_the_chat_about_to_show() {
        let mut app = vim_opened();
        plain(&mut app, KeyCode::Char('h'));
        app.cursor = Some("c:a".into());
        plain(&mut app, KeyCode::Char('j'));
        plain(&mut app, KeyCode::Tab);
        assert_eq!(app.open.as_deref(), Some("b"));
        assert!(app.normal());
    }

    #[test]
    fn vim_preview_leaves_an_edit_alone() {
        let mut app = vim_opened();
        let ts = chrono::Utc::now().timestamp();
        app.msgs.get_mut("a").unwrap().push(msg("a", "mine", ts, json!({"from_me": true, "status": 1})));
        plain(&mut app, KeyCode::Char('G'));
        plain(&mut app, KeyCode::Char('e'));
        assert!(app.msg_menu.editing.is_some());
        plain(&mut app, KeyCode::Tab);
        app.cursor = Some("c:a".into());
        plain(&mut app, KeyCode::Char('j'));
        app.preview();
        assert_eq!(app.open.as_deref(), Some("a"));
        assert!(app.msg_menu.editing.is_some());
    }

    #[test]
    fn vim_words_typed_by_habit_delete_nothing() {
        let ts = chrono::Utc::now().timestamp();
        for word in ["dale", "de nada", "dll"] {
            let mut app = vim_opened();
            app.msgs.get_mut("a").unwrap().push(msg("a", "mine", ts, json!({"from_me": true, "status": 1})));
            plain(&mut app, KeyCode::Char('G'));
            for c in word.chars() {
                plain(&mut app, KeyCode::Char(c));
            }
            plain(&mut app, KeyCode::Enter);
            let mine = app.msgs["a"].iter().find(|m| m.id == "mine").expect("still there");
            assert_eq!(mine.text, "hi", "{word}");
        }
    }

    fn attach(app: &mut App) {
        app.attach.files.insert(
            "a".into(),
            vec![crate::attach::Attachment { key: "k".into(), path: "/nowhere/x.pdf".into(), name: "x.pdf".into(), size: 1, kind: crate::attach::Kind::Document, thumb: None, temp: false }],
        );
    }

    #[test]
    fn enter_and_backspace_on_a_message_leave_the_attachment() {
        let mut picked = opened();
        plain(&mut picked, KeyCode::Up);
        for mut app in [picked, vim_opened()] {
            attach(&mut app);
            plain(&mut app, KeyCode::Enter);
            plain(&mut app, KeyCode::Backspace);
            assert_eq!(app.attach.files["a"].len(), 1);
        }
        let mut app = vim_opened();
        attach(&mut app);
        plain(&mut app, KeyCode::Char('i'));
        plain(&mut app, KeyCode::Backspace);
        assert!(app.attach.files.get("a").is_none_or(Vec::is_empty));
    }

    #[test]
    fn vim_paste_only_in_insert() {
        let mut app = vim_opened();
        app.on(Ev::Term(TermEvent::Paste("text".into())));
        assert_eq!(app.input, "");
        plain(&mut app, KeyCode::Char('i'));
        app.on(Ev::Term(TermEvent::Paste("text".into())));
        assert_eq!(app.input, "text");
    }

    #[test]
    fn vim_reacting_through_the_panel_stays_in_normal() {
        let mut app = vim_opened();
        draw(&mut app);
        app.emoji_panel_react(("a".into(), "3".into()));
        assert!(app.emoji_panel.open);
        plain(&mut app, KeyCode::Esc);
        assert!(!app.emoji_panel.open && app.normal());
    }

    #[test]
    fn vim_the_picked_message_is_always_on_screen() {
        let mut app = vim_opened();
        let list = (0..60).map(|i| msg("a", &format!("m{i}"), i, json!({}))).collect();
        app.msgs.insert("a".into(), list);
        draw(&mut app);
        assert_eq!(app.picked().unwrap().1, "m59");
        for code in [KeyCode::PageUp, KeyCode::PageUp, KeyCode::PageUp, KeyCode::PageDown, KeyCode::PageDown] {
            plain(&mut app, code);
            draw(&mut app);
            let id = app.picked().unwrap().1;
            assert!(app.bubbles.iter().any(|h| h.id == id && h.rect.bottom() > app.msgs_area.y && h.rect.y < app.msgs_area.bottom()), "{id}");
        }
        assert_ne!(app.picked().unwrap().1, "m59");
    }

    #[test]
    fn vim_next_chat_picks_in_it() {
        let mut app = vim_opened();
        app.msgs.insert("b".into(), vec![msg("b", "1", 1, json!({})), msg("b", "2", 2, json!({}))]);
        plain(&mut app, KeyCode::Char('k'));
        draw(&mut app);
        app.open_chat("b".into());
        plain(&mut app, KeyCode::Char('k'));
        assert_eq!(app.picked(), Some(("b".into(), "1".into())));
    }

    #[test]
    fn vim_a_chat_that_takes_no_messages_stays_in_normal() {
        let mut app = vim_opened();
        app.chats[0].read_only = "Only admins".into();
        plain(&mut app, KeyCode::Char('i'));
        assert!(app.normal());
        app.focus_input();
        assert!(app.normal());
    }

    #[test]
    fn the_message_box_says_the_mode_only_in_vim_mode() {
        let mut app = vim_opened();
        assert!(draw(&mut app).contains("-- NORMAL --"));
        plain(&mut app, KeyCode::Char('i'));
        plain(&mut app, KeyCode::Char('x'));
        assert!(draw(&mut app).contains("-- INSERT --"));
        app.settings.put(crate::config::VIM_MODE, false);
        let screen = draw(&mut app);
        assert!(!screen.contains("-- INSERT --") && !screen.contains("-- NORMAL --"));
    }

    #[test]
    fn vim_preview_fetches_no_photos() {
        let mut app = vim_opened();
        app.picker = Some(Picker::halfblocks());
        let photo = json!({"text": "📷 Photo", "media": {"kind": "image", "mime": "image/jpeg", "width": 400, "height": 300}});
        app.msgs.insert("a".into(), vec![msg("a", "pic", 1, photo)]);
        plain(&mut app, KeyCode::Char('h'));
        draw(&mut app);
        assert!(app.fetched.is_empty());
        plain(&mut app, KeyCode::Tab);
        draw(&mut app);
        assert!(app.fetched.contains(&("a".into(), "pic".into())));
    }
}
