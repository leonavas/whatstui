//! "Atalhos de teclado": the keys whatstui takes, grouped, each key a
//! chip, as WhatsApp Web's shortcuts dialog shows them; two columns when
//! the screen is wide enough, scrolled when it's too short.

use crate::app::App;
use crate::config::ENTER_SENDS;
use crate::ui::{dim, truncate, CAP_L, CAP_R, green};
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

/// Between the two columns.
const GAP: u16 = 4;

type Section = (&'static str, Vec<(&'static str, &'static str)>);

/// Each key as it's written here: " / " between alternatives, "+" between
/// keys held together, a space between keys of a list.
fn sections(app: &App) -> Vec<Section> {
    let vim = app.vim();
    let (send, newline) =
        if app.settings.on(ENTER_SENDS) { ("Enter", "Shift+Enter / Alt+Enter") } else { ("Shift+Enter / Alt+Enter", "Enter") };
    vec![
        (
            tr!("Navigation"),
            vec![
                ("↑ ↓ / k j", tr!("Move through the list")),
                ("g / G", tr!("Top / bottom of the list")),
                ("Enter / → / l", tr!("Open the chat")),
                ("Ctrl+N / Ctrl+P", tr!("Next / previous chat")),
                ("Alt+↓ / Alt+↑", tr!("Next / previous unread chat")),
                ("Ctrl+K / /", tr!("Search chats and messages")),
                ("1 2 3 4", tr!("All, Unread, Favorites, Groups")),
                ("Esc", tr!("Clear the search")),
                ("Esc / ← / h", tr!("Leave archived")),
            ],
        ),
        (
            tr!("Chat"),
            vec![
                if vim { ("Tab / Enter / → / l", tr!("From the list to the messages")) } else { ("Tab", tr!("From the list to the message")) },
                ("m", tr!("Chat menu")),
                ("i", tr!("Contact or group info")),
                ("I", tr!("Contact or group photo")),
                ("Esc", tr!("Close the info")),
                if vim { ("j k", tr!("Show a chat without reading it")) } else { ("Esc", tr!("Close the chat")) },
                ("a", tr!("Archive or unarchive")),
                ("p", tr!("Pin or unpin")),
                ("u", tr!("Mark as read or unread")),
                ("M", tr!("Mute or unmute")),
                ("f", tr!("Add to or remove from Favorites")),
                ("c", tr!("Clear the chat")),
                ("Del", tr!("Delete the chat")),
                (tr!("Space"), tr!("Play or pause the last audio")),
                ("v", tr!("Open the last video")),
                ("PgUp PgDn", tr!("Scroll the chat")),
                ("Ctrl+End", tr!("To the newest message")),
            ],
        ),
        (
            tr!("Photos and videos"),
            vec![
                (tr!("Space / Enter"), tr!("Play or stop the video")),
                ("b", tr!("Download to the Downloads folder")),
                ("p", tr!("Download and show in folder")),
                ("o", tr!("Open outside the app")),
                ("f", tr!("Sticker to or from favorites")),
                ("Esc / q", tr!("Close")),
            ],
        ),
        (
            tr!("Message"),
            vec![
                (send, tr!("Send")),
                (newline, tr!("New line")),
                (":", tr!("Emoji by name")),
                ("Alt+E", tr!("Emoji panel")),
                ("Alt+F", tr!("Attach files")),
                ("Alt+A", tr!("Attach menu: document, photos and videos, audio")),
                ("Ctrl+V", tr!("Paste image or files")),
                ("Ctrl+← / Ctrl+→", tr!("Move a word")),
                ("Home / End", tr!("Start / end of the message")),
                ("Ctrl+W", tr!("Delete the previous word")),
                ("Ctrl+U", tr!("Delete the message")),
                ("Backspace", tr!("Remove the last attachment, from an empty box")),
                ("↑", tr!("Pick a message, from an empty box")),
                ("Alt+R", tr!("Reply to the last one; again, to the one before")),
                ("Esc", tr!("Cancel the reply")),
                ("Esc", if vim { tr!("Normal mode, over the messages") } else { tr!("Close the chat") }),
                ("Tab", tr!("Back to the list")),
            ],
        ),
        if vim {
            (
                tr!("Messages (normal mode)"),
                vec![
                    ("↑ ↓ / k j", tr!("Move between messages")),
                    ("g / G", tr!("Oldest / newest loaded")),
                    ("i / a", tr!("Type a message (insert mode)")),
                    ("Enter", tr!("Open the photo, video, document, place or poll's votes, play the audio")),
                    ("R / Alt+R", tr!("Reply")),
                    ("y / Ctrl+C", tr!("Copy")),
                    ("I", tr!("Message info (yours)")),
                    ("e", tr!("Edit (yours, for 15 minutes)")),
                    ("r", tr!("React")),
                    ("f", tr!("Forward")),
                    ("b", tr!("Download to the Downloads folder")),
                    ("s", tr!("Save its file as…")),
                    ("d / Del", tr!("Delete")),
                    ("m", tr!("Message menu")),
                    ("/", tr!("Search chats and messages")),
                    ("Esc / Tab / h / ←", tr!("To the list")),
                ],
            )
        } else {
            (
                tr!("Picked message"),
                vec![
                    ("↑ ↓ / k j", tr!("Move between messages")),
                    ("g / G", tr!("Oldest / newest loaded")),
                    ("Enter", tr!("Open the photo, video, document, place or poll's votes, play the audio")),
                    ("Alt+R", tr!("Reply")),
                    ("Ctrl+C", tr!("Copy")),
                    ("i", tr!("Message info (yours)")),
                    ("E", tr!("Edit (yours, for 15 minutes)")),
                    ("R", tr!("React")),
                    ("F", tr!("Forward")),
                    ("b", tr!("Download to the Downloads folder")),
                    ("s", tr!("Save its file as…")),
                    ("Del", tr!("Delete")),
                    ("m", tr!("Message menu")),
                    ("Esc", tr!("Back to the message box")),
                    ("Tab", tr!("To the list")),
                ],
            )
        },
        (
            tr!("Select and forward"),
            vec![
                ("↑ ↓ / k j", tr!("Move between messages")),
                (tr!("Space"), tr!("Select or deselect the message")),
                ("Enter", tr!("Forward (or delete) the selected")),
                ("Del / Backspace", tr!("Delete the selected, when deleting")),
                ("Esc", tr!("Leave selection")),
                ("Ctrl+C", tr!("Copy the selected, or the highlighted text")),
                ("Enter", tr!("Select the chat, when forwarding")),
                ("Alt+Enter / Ctrl+Enter", tr!("Forward to the selected")),
            ],
        ),
        (
            tr!("Formatting"),
            vec![
                ("Ctrl+B / Alt+B", tr!("Bold")),
                ("Ctrl+I / Alt+I", tr!("Italic")),
                ("Ctrl+Shift+X / Alt+X", tr!("Strikethrough")),
                ("Ctrl+Shift+M / Alt+M", tr!("Monospace")),
                ("Ctrl+Shift+C / Alt+C", tr!("Code")),
                ("Ctrl+Shift+9", tr!("Quote")),
            ],
        ),
        (
            tr!("Profile"),
            vec![
                ("n", tr!("Change your name")),
                ("r", tr!("Change your about")),
                ("f", tr!("Change your photo")),
                ("x", tr!("Remove your photo")),
            ],
        ),
        (
            tr!("App"),
            vec![
                ("Alt+S / ,", tr!("Account menu")),
                ("Ctrl+/ / ?", tr!("Keyboard shortcuts")),
                ("↑ ↓ Enter Esc", tr!("Move, choose and close in menus")),
                ("Ctrl+O", tr!("Restart into the installed version")),
                ("q / Ctrl+C", tr!("Quit")),
            ],
        ),
    ]
}

fn chip(key: &str) -> [Span<'static>; 3] {
    [
        Span::styled(CAP_L, Style::new().fg(crate::theme::key())),
        Span::styled(key.to_string(), Style::new().fg(crate::theme::text()).bg(crate::theme::key())),
        Span::styled(CAP_R, Style::new().fg(crate::theme::key())),
    ]
}

/// A key as it's written in `sections`, in chips.
fn chips(spec: &str) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    for (i, alt) in spec.split(" / ").enumerate() {
        if i > 0 {
            out.push(Span::styled(" / ", dim()));
        }
        for (j, seq) in alt.split(' ').enumerate() {
            if j > 0 {
                out.push(Span::raw(" "));
            }
            for (n, key) in seq.split('+').enumerate() {
                if n > 0 {
                    out.push(Span::styled("+", dim()));
                }
                out.extend(chip(key));
            }
        }
    }
    out
}

fn width(spans: &[Span]) -> u16 {
    spans.iter().map(|s| s.content.width()).sum::<usize>() as u16
}

/// A column of sections: its lines, and its keys' and descriptions' widths.
struct Column {
    rows: Vec<Line<'static>>,
    keys: u16,
    words: u16,
}

impl Column {
    fn of(sections: &[Section], words: Option<u16>) -> Column {
        let keys = sections.iter().flat_map(|(_, r)| r).map(|(k, _)| width(&chips(k))).max().unwrap_or(0);
        let full = sections.iter().flat_map(|(_, r)| r).map(|(_, d)| d.width() as u16).max().unwrap_or(0);
        let words = words.map_or(full, |w| w.min(full));
        let mut rows = Vec::new();
        for (n, (heading, keys_of)) in sections.iter().enumerate() {
            if n > 0 {
                rows.push(Line::default());
            }
            rows.push(Line::from(format!(" {heading}")).style(Style::new().fg(green()).bold()));
            for (k, d) in keys_of {
                let mut spans = vec![Span::raw("  ")];
                let c = chips(k);
                let pad = keys.saturating_sub(width(&c)) + 2;
                spans.extend(c);
                spans.push(Span::raw(" ".repeat(pad as usize)));
                spans.push(Span::raw(truncate(d, words as usize)));
                rows.push(Line::from(spans));
            }
        }
        Column { rows, keys, words }
    }

    fn width(&self) -> u16 {
        2 + self.keys + 2 + self.words
    }
}

/// The dialog, over everything, scrolled `app.account.shortcuts` rows down.
pub(crate) fn draw(f: &mut Frame, app: &mut App) {
    let Some(top) = app.account.shortcuts else { return };
    let area = f.area();
    let all = sections(app);
    // Beside the box: its border and a column of margin each side, and some
    // of the screen left around it.
    let room = area.width.saturating_sub(8);
    // Two columns, split where they come out the most even.
    let height = |s: &[Section]| s.iter().map(|(_, r)| r.len() + 2).sum::<usize>();
    let split = (1..all.len()).min_by_key(|&s| height(&all[..s]).max(height(&all[s..]))).unwrap_or(1);
    let (left, right) = (Column::of(&all[..split], None), Column::of(&all[split..], None));
    let cols = if left.width() + GAP + right.width() <= room {
        vec![left, right]
    } else {
        let one = Column::of(&all, None);
        let words = room.saturating_sub(one.keys + 4);
        vec![Column::of(&all, Some(words))]
    };

    let body: Vec<Line> = (0..cols.iter().map(|c| c.rows.len()).max().unwrap_or(0))
        .map(|i| {
            let mut spans = Vec::new();
            for (n, c) in cols.iter().enumerate() {
                let line = c.rows.get(i).cloned().unwrap_or_default();
                let w = line.width() as u16;
                spans.extend(line.spans.into_iter().map(|s| s.patch_style(line.style)));
                if n + 1 < cols.len() {
                    spans.push(Span::raw(" ".repeat((c.width() + GAP).saturating_sub(w) as usize)));
                }
            }
            Line::from(spans)
        })
        .collect();
    let content_w = cols.iter().map(Column::width).sum::<u16>() + GAP * (cols.len() as u16 - 1);
    // A blank row on top; under the keys, a blank row and the hint.
    let (_, inner) = crate::account::dialog(f, app, content_w + 5, body.len() as u16 + 5, tr!(" Keyboard shortcuts "));
    let shown = inner.height.saturating_sub(3);
    let max = (body.len() as u16).saturating_sub(shown);
    let top = top.min(max);
    app.account.shortcuts = Some(top);
    app.account.shortcuts_page = shown;
    let rows: Vec<Line> = body.into_iter().skip(top as usize).take(shown as usize).collect();
    f.render_widget(Paragraph::new(rows), Rect { y: inner.y + 1, height: shown, ..inner });
    let hint = match (top > 0, top < max) {
        (false, false) => tr!(" Esc closes").to_string(),
        (up, down) => {
            let arrows = if up && down { "▲▼" } else if up { "▲" } else { "▼" };
            tr!(" {arrows} ↑↓ scrolls · Esc closes", arrows = arrows)
        }
    };
    let foot = Rect { y: inner.bottom().saturating_sub(1), height: 1, ..inner };
    f.render_widget(Paragraph::new(hint).style(dim()), foot);
}
