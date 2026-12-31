//! Polls, as WhatsApp Web's: in the bubble, under the question, each option
//! with its votes and a bar of their share; a click on one votes for it, or
//! takes the vote back. "View votes" (Enter on the picked message) opens
//! them in a box, each option with who voted for it, where the keys vote too.

use crate::app::{App, Phase};
use crate::bridge::Poll;
use crate::chatmenu::boxed;
use crate::ui::{display_name, green, truncate, wrap};
use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::Frame;
use serde_json::json;
use std::collections::HashSet;
use unicode_width::UnicodeWidthStr;

/// A piece of a bubble a click acts on, among its links: this, the option's
/// index (or nothing, to see the votes), a colon and the message's id.
pub const LINK: &str = "wa-poll:";
pub const ICON: &str = "\u{f080}";
const OFF: &str = "\u{f0130}";
const ON: &str = "\u{f05e0}";
/// As wide as the bars get in a bubble.
const WIDE: usize = 44;

/// The votes open over the conversation.
pub struct View {
    chat: String,
    id: String,
    /// The option the keys are on.
    sel: usize,
    /// The first row of the list shown, when it doesn't all fit.
    top: usize,
    /// The keys moved: the option on them is brought on screen.
    follow: bool,
    // From the last draw.
    area: Rect,
    rows: Vec<(Rect, usize)>,
}

fn voters(p: &Poll) -> usize {
    p.options.iter().flat_map(|o| &o.by).map(|r| r.jid.as_str()).collect::<HashSet<_>>().len()
}

/// What you'd vote for once option `i` is clicked: it or, if it was yours,
/// not; the others stay where the poll takes more than one.
fn picks(p: &Poll, i: usize) -> Vec<String> {
    p.options.iter().enumerate().filter(|&(k, o)| if k == i { !o.mine } else { p.multi && o.mine }).map(|(_, o)| o.name.clone()).collect()
}

fn hint(p: &Poll) -> &'static str {
    if p.multi {
        tr!("Select one or more")
    } else {
        tr!("Select one")
    }
}

/// An option's rows, `w` wide: its box, name and count, then its bar.
fn option_rows(p: &Poll, i: usize, w: usize, base: Style, dim: Style) -> Vec<Vec<Span<'static>>> {
    let o = &p.options[i];
    let (count, blank) = (o.count.to_string(), |n: usize| Span::styled(" ".repeat(n), base));
    let (mark, tint) = if o.mine { (ON, base.fg(green())) } else { (OFF, dim) };
    let room = w.saturating_sub(count.width() + 4).max(1);
    let mut rows = Vec::new();
    for (k, l) in wrap(&o.name, room).into_iter().enumerate() {
        let pad = blank(room.saturating_sub(l.width()) + 1);
        rows.push(match k {
            0 => vec![Span::styled(mark, tint), blank(2), Span::styled(l, base), pad, Span::styled(count.clone(), dim)],
            _ => vec![blank(3), Span::styled(l, base)],
        });
    }
    let bar = w.saturating_sub(3);
    let full = match voters(p) {
        0 => 0,
        n => (bar * o.count as usize).div_ceil(n).min(bar),
    };
    rows.push(vec![blank(3), Span::styled("━".repeat(full), base.fg(green())), Span::styled("─".repeat(bar - full), dim)]);
    rows
}

/// What goes in the bubble under the question, `room` wide at most, and
/// what takes clicks in it, as (row, col, width, link).
#[allow(clippy::type_complexity)]
pub fn bubble(p: &Poll, id: &str, room: usize, base: Style, dim: Style) -> (Vec<Vec<Span<'static>>>, Vec<(usize, usize, usize, String)>) {
    let w = room.min(WIDE);
    let mut rows = vec![vec![Span::styled(truncate(hint(p), w), dim)]];
    let mut hits = Vec::new();
    for i in 0..p.options.len() {
        rows.push(Vec::new());
        for r in option_rows(p, i, w, base, dim) {
            hits.push((rows.len(), 0, w, format!("{LINK}{i}:{id}")));
            rows.push(r);
        }
    }
    (rows, hits)
}

impl App {
    fn poll_of(&self, chat: &str, id: &str) -> Option<&Poll> {
        self.msgs.get(chat)?.iter().find(|m| m.id == id)?.poll.as_ref()
    }

    /// A click on a poll's option or on "View votes": `link` as `bubble` made it.
    pub(crate) fn poll_click(&mut self, link: &str) {
        let (Some(chat), Some((i, id))) = (self.open.clone(), link.split_once(':')) else { return };
        match i.parse() {
            Ok(i) => self.vote(&chat, id, i),
            Err(_) => self.open_poll(chat, id.to_string()),
        }
    }

    pub(crate) fn open_poll(&mut self, chat: String, id: String) {
        self.poll_view = Some(View { chat, id, sel: 0, top: 0, follow: false, area: Rect::default(), rows: Vec::new() });
    }

    /// Votes for the option, or takes the vote back; where the poll takes
    /// one, it gives up the other.
    fn vote(&mut self, chat: &str, id: &str, i: usize) {
        if self.phase != Phase::Ready {
            return self.note(tr!("Still connecting; try again in a moment."));
        }
        if self.msgs.get(chat).is_some_and(|l| l.iter().any(|m| m.id == id && !m.deleted.is_empty())) {
            return self.note(tr!("This message was deleted by the user"));
        }
        let Some(p) = self.poll_of(chat, id).filter(|p| i < p.options.len()) else { return };
        let picked = picks(p, i);
        self.cmd(json!({"c": "vote", "chat": chat, "id": id, "options": picked}));
    }

    /// While the votes are open: ↑ ↓ the options, Enter or Space votes, Esc
    /// or q closes them; they take every key.
    pub fn poll_key(&mut self, k: KeyEvent) -> bool {
        let Some(v) = self.poll_view.as_ref() else { return false };
        let (chat, id, sel) = (v.chat.clone(), v.id.clone(), v.sel);
        let last = self.poll_of(&chat, &id).map_or(0, |p| p.options.len().saturating_sub(1));
        let to = match k.code {
            KeyCode::Up | KeyCode::Char('k') => sel.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => (sel + 1).min(last),
            KeyCode::Home => 0,
            KeyCode::End => last,
            KeyCode::Enter | KeyCode::Char(' ') => {
                self.vote(&chat, &id, sel);
                sel
            }
            KeyCode::Esc | KeyCode::Char('q') => {
                self.poll_view = None;
                return true;
            }
            _ => return true,
        };
        if let Some(v) = self.poll_view.as_mut() {
            (v.sel, v.follow) = (to, true);
        }
        true
    }

    /// A click on an option votes, the wheel scrolls, a click away closes.
    pub fn poll_mouse(&mut self, m: MouseEvent) -> bool {
        let Some(v) = self.poll_view.as_mut() else { return false };
        let at = Position::new(m.column, m.row);
        let inside = v.area.contains(at);
        match m.kind {
            MouseEventKind::ScrollUp if inside => v.top = v.top.saturating_sub(1),
            MouseEventKind::ScrollDown if inside => v.top += 1,
            MouseEventKind::Down(MouseButton::Left) if inside => {
                if let Some(i) = v.rows.iter().find(|(r, _)| r.contains(at)).map(|&(_, i)| i) {
                    v.sel = i;
                    let (chat, id) = (v.chat.clone(), v.id.clone());
                    self.vote(&chat, &id, i);
                }
            }
            MouseEventKind::Down(_) if !inside => self.poll_view = None,
            _ => return inside,
        }
        true
    }
}

/// The box, at the top of the conversation as the message's info: the
/// question, then each option and who voted for it, the one the keys are on
/// with an arrow.
pub fn draw(f: &mut Frame, app: &mut App) {
    let Some(v) = app.poll_view.as_ref() else { return };
    let (Some(p), true) = (app.poll_of(&v.chat, &v.id).cloned(), app.open.as_ref() == Some(&v.chat)) else {
        app.poll_view = None;
        return;
    };
    let area = app.msgs_area;
    let w = 56.min(area.width.saturating_sub(2)) as usize;
    if w < 30 || area.height < 8 {
        return;
    }
    let base = Style::new().fg(crate::theme::text()).bg(crate::theme::menu_bg());
    let dim = base.fg(crate::theme::meta_in());
    let row = |mut spans: Vec<Span<'static>>| {
        let used: usize = spans.iter().map(|s| s.content.width()).sum();
        spans.push(Span::styled(" ".repeat(w.saturating_sub(used)), base));
        Line::from(spans)
    };
    let inner = w - 6;
    let mut lines: Vec<Line> = Vec::new();
    for l in wrap(&p.name, inner).into_iter().take(3) {
        lines.push(row(vec![Span::styled("   ", base), Span::styled(l, base.add_modifier(Modifier::BOLD))]));
    }
    lines.push(row(vec![Span::styled("   ", base), Span::styled(truncate(hint(&p), inner), dim)]));

    // Each row with the option it votes for, if any.
    let sel = v.sel.min(p.options.len().saturating_sub(1));
    let mut list: Vec<(Line, Option<usize>)> = Vec::new();
    let mut on = 0..0;
    for (i, o) in p.options.iter().enumerate() {
        list.push((row(Vec::new()), None));
        let start = list.len();
        for (k, r) in option_rows(&p, i, inner, base, dim).into_iter().enumerate() {
            let lead = if i == sel && k == 0 { " ▸ " } else { "   " };
            let mut spans = vec![Span::styled(lead, base.fg(green()))];
            spans.extend(r);
            list.push((row(spans), Some(i)));
        }
        for r in &o.by {
            let name = display_name(r.name.trim_start_matches('~'), &r.jid);
            list.push((row(vec![Span::styled("      ", base), Span::styled(truncate(&name, inner - 3), dim)]), None));
        }
        if i == sel {
            on = start..list.len();
        }
    }

    let help = row(vec![Span::styled("   ", base), Span::styled(truncate(tr!("↑↓ move · Enter votes · Esc closes"), inner), dim)]);
    // The two blank rows `boxed` adds, and the help with one over it.
    let room = (area.height as usize).saturating_sub(lines.len() + 4);
    let shown = list.len().min(room);
    let mut top = v.top;
    if v.follow {
        top = top.max(on.end.saturating_sub(shown)).min(on.start);
    }
    let top = top.min(list.len() - shown);
    let head = lines.len();
    let picked: Vec<Option<usize>> = list.iter().skip(top).take(shown).map(|(_, i)| *i).collect();
    lines.extend(list.into_iter().skip(top).take(shown).map(|(l, _)| l));
    lines.extend([row(Vec::new()), help]);
    let rect = Rect::new(area.x + (area.width - w as u16) / 2, area.y, w as u16, (lines.len() as u16 + 2).min(area.height));
    if let Some(v) = app.poll_view.as_mut() {
        (v.sel, v.top, v.area, v.follow) = (sel, top, rect, false);
        v.rows = picked.into_iter().enumerate().filter_map(|(k, i)| Some((Rect::new(rect.x, rect.y + 1 + (head + k) as u16, rect.width, 1), i?))).collect();
    }
    boxed(f, app, rect, lines);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poll(multi: bool, mine: &[bool]) -> Poll {
        let options = mine.iter().enumerate().map(|(i, &mine)| json!({"name": i.to_string(), "mine": mine})).collect::<Vec<_>>();
        serde_json::from_value(json!({"name": "q", "multi": multi, "options": options})).unwrap()
    }

    #[test]
    fn a_click_votes_moves_the_vote_or_takes_it_back() {
        assert_eq!(picks(&poll(false, &[true, false]), 1), ["1"]);
        assert!(picks(&poll(false, &[true, false]), 0).is_empty());
        assert_eq!(picks(&poll(true, &[true, false]), 1), ["0", "1"]);
        assert_eq!(picks(&poll(true, &[true, true]), 0), ["1"]);
    }

    #[test]
    fn a_vote_shows_a_bar_even_when_small() {
        let mut p = poll(false, &[false, false]);
        p.options[0].by = (0..50).map(|i| crate::bridge::Reactor { jid: i.to_string(), name: String::new() }).collect();
        p.options[1].by = vec![crate::bridge::Reactor { jid: "x".into(), name: String::new() }];
        (p.options[0].count, p.options[1].count) = (50, 1);
        let bar = |i| option_rows(&p, i, 20, Style::new(), Style::new()).last().unwrap()[1].content.width();
        assert!(bar(1) == 1 && bar(0) > 10 && bar(0) <= 17);
    }
}
