# WhatsTUI

![whatstui: WhatsApp in your terminal, built in Rust](assets/cover.png)

A lightweight WhatsApp client for the terminal. It links to your phone as
another device (like WhatsApp Web) and shows your chats, groups, pictures,
voice notes and contact details in a terminal UI.

The WhatsApp side is [rustzap](https://github.com/leonavas/rustzap), a Rust
port of [whatsmeow](https://github.com/tulir/whatsmeow), carried inside the
binary; the interface is Rust too ([ratatui](https://ratatui.rs)).

The interface is in English by default and can be switched to Brazilian
Portuguese or Spanish in **Settings** (account menu, Alt+S), stored as
`language = pt-BR` or `language = es` in `~/.config/whatstui/config`.

Every text lives in a dictionary, not in the code:
`locales/ui/<code>.tsv` here for the interface and
`rust/src/bin/rustzap/locales/<code>.tsv` in rustzap for the WhatsApp
helper. Adding a language is adding those two files (with their `# name:`
line); the build finds them and the settings cycle through
them. Emoji names are optional per language: `src/emoji_<code>.txt` (CLDR)
plus its arm in `src/emoji.rs`; English falls back to the `emojis` crate.

> **Unofficial.** whatstui is not affiliated with, endorsed by or
> connected to WhatsApp or Meta. "WhatsApp" is a trademark of its owner, used
> here only to say what this connects to. Use it at your own risk.

## Promo

![whatstui in 40 seconds: navigation, search, reactions, replies, photos, voice notes and shortcuts](assets/promo.webp)

The full one-minute promo, with sound: [promo.mp4](https://github.com/leonavas/whatstui/raw/master/assets/promo.mp4).

## Requirements

- Linux (x86_64 or aarch64).
- A terminal with an image protocol is recommended for pictures and avatars:
  kitty, ghostty, WezTerm, foot or any sixel terminal. Others fall back to
  half-block images.
- A [Nerd Font](https://www.nerdfonts.com/) for the icons.
- Optional, at run time: `mpv` for voice notes, audio and videos, `ffmpeg`
  for sharper video previews, `wl-paste` or
  `xclip` to paste pictures, `zenity`, `yad` or `kdialog` to pick files.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/leonavas/whatstui/master/install.sh | sh
```

The script ([install.sh](install.sh)) downloads the latest
[release](https://github.com/leonavas/whatstui/releases) for your
architecture (built on Ubuntu 24.04, so glibc 2.39 or newer), checks its
SHA-256 and puts `whatstui` in `~/.local/bin`, without sudo, plus its
desktop entry and icon in `~/.local/share`, so it shows in your app launcher.
It warns when that folder is not on your `PATH`. `WHATSTUI_INSTALL_DIR`
changes the folder and `WHATSTUI_VERSION=v0.1.0` picks a version.
Installed this way, whatstui updates itself (see [Auto-update](#auto-update));
running the script again also updates it.

### Upgrading from whatsapp-tui

The app was renamed whatstui. On first start it moves
`~/.local/share/whatsapp-tui`, `~/.cache/whatsapp-tui` and
`~/.config/whatsapp-tui` to the `whatstui` names, linked session included, so
there's no QR code to scan again. The old binary
(`~/.local/bin/whatsapp-tui`), desktop entry
(`~/.local/share/applications/whatsapp-tui.desktop`) and icons
(`whatsapp-tui.*`) can be removed. The window class is now
`org.omarchy.whatstui`.

### From source

You need Rust (stable) and `curl`: the build downloads the rustzap release
named in `rustzap.sums` and checks its SHA-256. To use a rustzap of your own,
set `RUSTZAP_BIN` to its absolute path.

Then either:

```sh
cargo install --locked --git https://github.com/leonavas/whatstui
```

or, from a clone:

```sh
cargo build --release
./target/release/whatstui
```

`assets/` has the icon and a desktop entry (`whatstui.desktop`, which
opens it in a terminal with the window class `org.omarchy.whatstui`).
`assets/icons/<set>/whatstui.svg.tpl` are the Omarchy icon set templates
(Papercraft and Arcade): on Omarchy, install.sh copies them to
`~/.config/omarchy/icons/<set>/`, so the launcher icon follows the theme.

## Link your phone

The first start shows a QR code: scan it in WhatsApp on your phone, under
**Linked devices**. The session is kept in `~/.local/share/whatstui/`.

## Keys

| key | does |
| --- | --- |
| `↑` `↓` / `k` `j`, `g` `G` | move through the chats |
| `Enter` / `→` / `l` | open the chat |
| `Ctrl+N` / `Ctrl+P` | open the next or previous chat |
| `Alt+↓` / `Alt+↑` | open the next or previous chat with unread messages |
| `/`, `Ctrl+K` | search chats, contacts, messages and phone numbers (`Ctrl+K` from anywhere, the message box too) |
| `1` `2` `3` `4` | all chats, unread, favorites, groups |
| `m` | the chat's menu: archive, pin, mark read or unread, mute, favorite, clear, delete |
| `a` `p` `u` `M` `f` `c` `Del` | on the highlighted chat (and in its menu): archive, pin, mark read or unread, mute, favorite, clear, delete (clear and delete ask: the same key again or `Enter` confirms) |
| `Esc` / `←` | out of the archived chats |
| `Esc` | close the open chat (from the message box or the list; a reply or an edit is given up first) |
| `Tab` | between the chat list and the message box |
| `i` | the contact's or group's details |
| `Space` | play or pause the open chat's last audio |
| `v` | open the open chat's last video in the viewer |
| `Space` / `Enter`, `b`, `p`, `o`, `f`, `Esc` / `q` | in the viewer: play or stop the video, save it to your downloads folder, save it and show it in the file manager, open it outside the app, a sticker to or from your favorites, close |
| `PgUp` `PgDn` | scroll the conversation |
| `Ctrl+End` | back to the newest message |
| `Enter` / `Shift+Enter` | send / new line |
| `Ctrl+←` `Ctrl+→`, `Home` `End`, `Ctrl+W`, `Ctrl+U` | in the message box: a word left or right, start or end, delete the word before, delete everything |
| `Backspace` in an empty message box | remove the last attachment |
| `↑` in an empty message box, or in a chat where only admins write | pick a message, starting from the newest; the message box shows what the picked one takes |
| `↑` `↓` / `k` `j` on a picked message | move to the one before or after (the conversation scrolls to keep it on screen; `↓` past the newest goes back to the box) |
| `g` `G` / `Home` `End` on a picked message | to the oldest or newest loaded |
| `Enter`, `Alt+R`, `Ctrl+C`, `i`, `E`, `R`, `F`, `b`, `s`, `Del`, `m` on a picked message | open its photo, video, document (in its app), place (in Maps) or poll's votes or play its audio, reply, copy, its info (yours), edit it (yours, within 15 minutes; `Esc` gives up), react, forward, save its file to your downloads folder, save it where you choose, delete, its menu |
| `Esc` / `Tab` on a picked message | back to the message box / to the chat list |
| `Alt+R` | reply to the chat's last message; again, to the one before (`Esc` gives up) |
| `Ctrl+B` / `Ctrl+I` | bold / italic (`Alt+B` / `Alt+I` where the terminal keeps them) |
| `Ctrl+Shift+X` `M` `C` | strikethrough, monospace, code (`Alt+X` `Alt+M` `Alt+C` too) |
| `Ctrl+Shift+9` | make the line a quote, or not |
| `:` | emoji by name |
| `@` in a group | mention someone, or **todos** for everyone (`↑` `↓` pick, `Enter` or `Tab` take it) |
| `Alt+E` | the emoji panel |
| `Alt+F` | attach files: straight to the file chooser |
| `Alt+A` | the clip's menu: attach a document, photos and videos, or audio |
| `Ctrl+V` | paste a picture or files |
| `Alt+S` / `,` | your account: pause notifications, profile, settings, shortcuts, disconnect |
| `Ctrl+/` / `?` | the keyboard shortcuts (`?` from the chat list) |
| `Ctrl+C` with messages picked or text selected | copy them (one message, its text; more, a line each with time and author) |
| `q`, `Ctrl+C` | quit |

All of them are also in your name › **Atalhos de teclado**, which follows
whether Enter sends.

Your name › **Perfil** changes your name (`n`), your recado (`r`) and your
photo (`f`, through the file chooser; cropped square from the middle) or
removes it (`x`), as WhatsApp Web's profile does; the phone follows.

The mouse works too: click chats, links, audio players, photos and videos (open
them in the viewer; a click outside the picture closes it), a business message's link buttons, the clip
and the smiley in the message box, and your name at the foot of the chat
list; right-click a chat (or click the chevron by its time) for its menu.

Hovering a message shows a chevron in its corner (a right-click, or `m` on
a picked message, does the same) with its menu: **Responder**, **Copiar**, **Editar** (yours, for 15
minutes), **Reagir**, **Baixar** and **Salvar como…** (a photo, video, audio,
document or sticker: to your downloads folder, or where the file chooser says,
downloaded from WhatsApp first if it has to be), **Abrir no Maps** (a shared place), **Dados da mensagem**
(yours: when it was delivered, read and played; in a group, by whom, and how
many it hasn't reached yet) and **Apagar**. Responder shows the message over the
message box, with ✕ to give up; what's sent next goes as its reply. Apagar puts a checkbox by each message to pick
more of them (`Esc` leaves, `Enter` or the trash asks, `Ctrl+C` or the copy button copies them); then **Apagar para
mim**, or **Apagar para todos** when every one picked is yours, about two and
a half days old at most, and not in the chat with yourself.

### Vim mode

Off by default: your name › **Configurações** › **Modo vim**, or
`vim_mode = true` in `~/.config/whatstui/config`. A chat then opens on its
messages, in **normal mode**, and only takes text in **insert mode**; the
message box says which one it's in.

| key in normal mode | does |
| --- | --- |
| `k` `j` / `↑` `↓`, `g` `G` | move between the messages, to the oldest or newest loaded |
| `i` / `a` | insert mode: type in the message box |
| `R`, `y`, `d` | reply, copy (the selected text, if there is any), delete (asks, starting on **Cancelar**) |
| `e`, `r`, `f`, `I`, `b`, `s`, `m`, `Enter` | edit, react, forward, info, download, save as…, menu, open: as on a picked message |
| `/`, `?` | search, the keyboard shortcuts |
| `h` / `←` / `Tab` / `Esc` | to the chat list; `l`, `→`, `Enter` or `Tab` come back |

`Esc` in insert mode goes to normal mode, once a reply or an edit is given up.

Moving through the chat list shows each chat you stop on, without `Enter`.
It's only being looked at: it stays unread, sends no read receipts, still
notifies and downloads no photos until the keys go to it. The same goes for
the open chat while you're back on the list, where `Esc` no longer closes it.

## Photos and videos

Photos and videos show inside their bubbles, as on WhatsApp Web: the
message's thumbnail at once (blurred, as the Web's, till the file is here), the photo itself once it's downloaded (photos on
screen download by themselves; for older ones the phone isn't asked). A click
opens one in the viewer, as WhatsApp Web's: big over the whole window, with
who sent it, when, and its caption. A video (GIFs too, looped and muted)
plays there through `mpv --vo=kitty` in terminals that speak kitty's graphics
protocol (kitty, ghostty); the rest of the screen waits while it plays, and
when it ends its picture stays, to play again. `o` opens it outside the app.
Elsewhere, or with **Tocar vídeos no app** off in the settings, a video opens
in an mpv window, and without mpv in whatever `xdg-open` picks; photos open
in your image viewer in terminals without pictures. With `ffmpeg` installed, a downloaded video's bubble gets a
sharper frame than the thumbnail. Messages from businesses (and from
WhatsApp itself) show their header picture, title, footer and buttons; link
buttons open in the browser.

A shared place shows the small map the phone sent, its name and address; a
click on the map or the name opens it in Google Maps.

A poll shows its options, each with its votes and a bar of their share. A
click on one votes for it, or takes the vote back; **Ver votos** (or `Enter`
on the picked message) lists who voted for what, and there `↑` `↓` pick an
option and `Enter` or `Space` votes. Polls that came before v0.10.0 show only
their question.

What others send is bounded before anything opens it: downloads stop at the
size their message says, pictures keep to a limit of bytes and pixels, and
`mpv` and `ffmpeg` read only the received file, never what it points to.

Downloads are kept in `~/.cache/whatstui/media/`: what isn't seen in 7
days goes, and over 900 MB the media seen longest ago goes first (it
downloads again when it's wanted).

## Chats

As on WhatsApp Web, pinned chats come first (the last pinned on top, three at
most), and a chat's row shows when it's muted or pinned. Archived chats leave
the list for **Arquivadas** at its top, with how many of them are unread; new
messages keep them there unless the phone is set to unarchive them. The chat
menu archives, pins, marks read or unread, mutes (8 hours, a week or always),
adds to Favorites (the **Favoritas** chip), clears and deletes, and the
change goes to WhatsApp, so your phone and other devices follow; changes made
there show here too. A favorite added here reaches the phone once WhatsApp
has sent this device its favorites (that is, once you have at least one
favorite set on the phone); until then it's kept here only.

A chat opened with unread messages starts at the first of them, under a
"N unread messages" divider, as on the phone.

A chat started from a phone number is one chat with its replies; those an
earlier version split in two are merged when whatstui starts.

When this device's copy of these settings strays from the phone's, it's read
again in full, or asked of the phone when that isn't enough.

A chat read on the phone stops being unread here, with read receipts on or
off, and edits made on the phone change their message here too. Business
chats you haven't saved go by their verified name, as on WhatsApp Web.

In a chat with disappearing messages, each leaves on time here too, with its
file and the quotes of it, unless it was kept in the chat, and what you send
there carries the timer. Turning the timer on or off is done on the phone.
Messages stored before v0.10.0 stay.

Calls show in their chat, centered, and as the chat's last message in the
list: voice or video, and how they went (missed, declined, answered on
another device, or how long they lasted). They're heard live and taken from
the phone's call log, older ones included; only a missed call counts as
unread. This device never rings or answers one.

## Events and scripting

whatstui runs once per session (running it again brings the open one to
the front) and tells other programs what is unread: a snapshot in
`$XDG_RUNTIME_DIR/whatstui/state.json`, an event stream
(`whatstui events`), hooks in `~/.config/whatstui/hooks/`, and
commands such as `whatstui open <chat>` and `whatstui pause 1h`. See
[docs/events.md](docs/events.md).

It shows a tray icon (StatusNotifierItem) with a dot while chats wait. The
settings (your name › Configurações) turn it off, and with it the sidebar's
photos, read receipts, whether Enter sends and the update check, and turn on
vim mode; they're kept as `key = value` lines in `~/.config/whatstui/config`
(`tray`, `sidebar_avatars`, `read_receipts`, `enter_sends`, `vim_mode`,
`auto_update`).

## Colors

[#colors](#colors)

By default the interface keeps WhatsApp Web's dark colors, with the greens following your terminal's. To use your own, put a `[palette]` in `~/.config/whatstui/theme.toml` (or point `WHATSTUI_THEME` at a file, for one run: `WHATSTUI_THEME=~/light.toml whatstui`):

```
[palette]
bg = "#dcddea"       # background (also the terminal's while whatstui runs)
bg_alt = "#d5d7e7"   # popups
surface = "#cfd2e4"  # selected row, bubbles of the others
overlay = "#777d9a"  # rules and edges
comment = "#414765"  # dates, shortcuts, placeholders
subtext = "#414765"  # previews, time in bubbles
fg = "#292b45"       # text
red = "#a53c59"      # errors, closed
orange = "#992c4b"
yellow = "#755a1d"   # warnings
green = "#39683a"
cyan = "#286966"
blue = "#4c59a3"     # unread counters, your bubbles' tint, links
purple = "#805085"
pink = "#70437a"     # members' names in groups
accent = "#5058b1"   # the terminal's cursor
```

Only `bg` and `fg` are required; the rest default to shades of those. While whatstui runs, the terminal's own background, text and cursor colors are set to the palette (and put back on exit).

## Omarchy plugin

![WhatsApp in the Omarchy bar: badges, the hover preview and the menu](https://raw.githubusercontent.com/leonavas/omarchy-whatsapp-tui/master/preview.png)

On [Omarchy](https://omarchy.org), the
[WhatsApp TUI bar plugin](https://github.com/leonavas/omarchy-whatsapp-tui)
(`leonavas.whatsapp-tui`) runs on whatstui and puts WhatsApp in the bar in
place of the tray icon:

- red and blue badges for unread direct chats and groups (muted chats stay
  quiet);
- a preview of the unread chats and their newest messages on hover, a click
  jumps to the chat;
- desktop notifications for new messages, with the contact's picture;
- whatstui parked in the scratchpad (SUPER+S), a click shows or hides it;
- a right-click menu: Launch on Login, Launch in Foreground, Open in
  Scratchpad, pause notifications.

Install whatstui first (above), then:

```sh
omarchy plugin add https://github.com/leonavas/omarchy-whatsapp-tui.git
omarchy plugin enable leonavas.whatsapp-tui --section right
```

Update it with `omarchy plugin update leonavas.whatsapp-tui`, then
`omarchy restart shell`. With the plugin in the bar, turn whatstui's own
tray icon off in Settings (your name › Configurações), or with `tray = false`
in the config. Remove it with `omarchy plugin remove leonavas.whatsapp-tui`.

## Auto-update

Every time it starts, and every 6 hours while open, whatstui asks GitHub
for the latest release in the background (errors are ignored). When there is
a newer one, a small green "↑ X.Y.Z" button shows at the right of your name in
the account button, at the bottom of the sidebar. Nothing is downloaded until
you click it:

- If whatstui was installed from a release into a folder you can write to
  (like `~/.local/bin`, where install.sh puts it), the click downloads the
  archive for your architecture, checks its SHA-256 and replaces
  `whatstui` in place (and the desktop entry and icons, if install.sh put
  them in `~/.local/share`). The button reads "atualizando…" meanwhile, then
  "↻ reiniciar": click it (or press `Ctrl+O`) to restart into the new version
  in the same terminal; the WhatsApp helper stops and the new one starts with
  its own. On failure the button comes back and the error shows in the status
  line.
- If the binary belongs to something else (`~/.cargo/bin`, `/usr`, `/opt`,
  `/nix`) or the folder is read-only, the click only tells in the status line
  how to update (for cargo, the `cargo install` command above).

Development builds (`target/`) never check, unless `WHATSTUI_UPDATE_DEV=1`
is set: then the button shows (with a made-up version when there is no
release) and a click only says it is a development build.

`whatstui update` checks and installs right away, printing what it does,
and "Procurar atualizações" in the account menu checks right away from the app
(also with `auto_update = false`). Turn the automatic check off in Settings
(your name › Configurações › Atualizações), or with `auto_update = false` in
the config.

## License

Apache-2.0. See [NOTICE](NOTICE) for the trademarks and third-party data.
