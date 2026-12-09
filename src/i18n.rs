//! The interface's language: every text the user sees goes through `tr!`,
//! and every translation lives in a dictionary, not in the code. The
//! dictionaries are `locales/ui/<code>.tsv`, one `key<TAB>text` line each;
//! `build.rs` discovers them, so a new language is just a new file there.
//!
//! A key is the English text itself (placeholders and all) unless two
//! different texts share it; those get a short, unique key of their own.
//! A missing translation falls back to English, and if English itself has
//! no entry, to the key.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

mod generated {
    include!(concat!(env!("OUT_DIR"), "/locales.rs"));
}

/// The config key, and the language when the config doesn't say one.
pub const KEY: &str = "language";
pub const DEFAULT: &str = "en";

struct Lang {
    code: &'static str,
    name: &'static str,
    texts: HashMap<&'static str, &'static str>,
}

static LANGS: OnceLock<Vec<Lang>> = OnceLock::new();
static INDEX: AtomicUsize = AtomicUsize::new(0);

fn langs() -> &'static Vec<Lang> {
    LANGS.get_or_init(|| {
        generated::LANGS
            .iter()
            .map(|(code, name, body)| Lang { code, name, texts: parse(body) })
            .collect()
    })
}

fn parse(body: &'static str) -> HashMap<&'static str, &'static str> {
    body.lines()
        .filter_map(|line| {
            let line = line.trim_end_matches('\r');
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let (key, text) = line.split_once('\t')?;
            (!key.is_empty()).then_some((key, text))
        })
        .collect()
}

/// Reads the config once at start-up (after `bridge::migrate`).
pub fn init() {
    set_code(crate::config::value(KEY).as_deref().unwrap_or(DEFAULT));
}

/// Finds a language by its code, accepting `pt` for `pt-BR` and the like.
fn find(code: &str) -> Option<usize> {
    let code = code.trim().to_ascii_lowercase().replace('_', "-");
    let all = langs();
    all.iter().position(|l| l.code.to_ascii_lowercase() == code).or_else(|| {
        let short = code.split('-').next().unwrap_or(&code);
        all.iter().position(|l| l.code.to_ascii_lowercase().split('-').next() == Some(short))
    })
}

/// The language in use, by code (`en`, `pt-BR`, …).
pub fn current() -> &'static str {
    langs()[INDEX.load(Ordering::Relaxed)].code
}

/// A language's own name, as its dictionary says (`English`, `Português`).
pub fn name(code: &str) -> &str {
    find(code).map_or(code, |i| langs()[i].name)
}

/// Switches to `code`, unless there is no such dictionary; then English.
pub fn set_code(code: &str) -> bool {
    let found = find(code);
    let index = found.unwrap_or_else(|| find(DEFAULT).unwrap_or(0));
    INDEX.store(index, Ordering::Relaxed);
    found.is_some()
}

/// Whether `code` names a language there is a dictionary for.
pub fn known(code: &str) -> bool {
    find(code).is_some()
}

/// The next language in the settings dialog's cycle.
pub fn next() -> &'static str {
    let all = langs();
    all[(INDEX.load(Ordering::Relaxed) + 1) % all.len()].code
}

/// The language's code, as the Go helper gets it in `WHATSTUI_LANG`.
pub fn code() -> &'static str {
    current()
}

/// The translation of `key`, English when the language has none, and the
/// key itself when English has none either.
pub fn text(key: &'static str) -> &'static str {
    let all = langs();
    let index = INDEX.load(Ordering::Relaxed);
    all[index].texts.get(key).copied().or_else(|| {
        all.iter().find(|l| l.code == DEFAULT).and_then(|l| l.texts.get(key).copied())
    }).unwrap_or(key)
}

/// Every language's translation of `key`, for texts that must be
/// recognized whatever language wrote them (an edited mark, say).
pub fn translations(key: &'static str) -> Vec<&'static str> {
    langs().iter().filter_map(|l| l.texts.get(key).copied()).collect()
}

/// `text` without the start of any language's translation of `key`
/// (a bridge-written label like "📷 Photo", in whichever language ran).
pub fn strip<'a>(key: &'static str, text: &'a str) -> Option<&'a str> {
    translations(key).into_iter().find_map(|label| text.strip_prefix(label))
}

/// Whether `text` starts like any language's translation of `key`, up to
/// its first `{placeholder}` (a notice built from a template, say).
pub fn starts(key: &'static str, text: &str) -> bool {
    translations(key).into_iter().any(|t| {
        let prefix = t.split('{').next().unwrap_or(t);
        !prefix.is_empty() && text.starts_with(prefix)
    })
}

/// Fills `{name}` placeholders in a translated text. `{{` and `}}` stand
/// for literal braces; an optional `:>width`, `:<width` or `:^width` pads.
pub fn fill(template: &str, args: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                out.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                out.push('}');
            }
            '{' => {
                let mut field = String::new();
                let mut closed = false;
                for d in chars.by_ref() {
                    if d == '}' {
                        closed = true;
                        break;
                    }
                    field.push(d);
                }
                if !closed {
                    out.push('{');
                    out.push_str(&field);
                    continue;
                }
                let (name, spec) = field.split_once(':').unwrap_or((field.as_str(), ""));
                let value = args.iter().find(|(n, _)| *n == name).map_or("", |(_, v)| v.as_str());
                out.push_str(&pad(value, spec));
            }
            c => out.push(c),
        }
    }
    out
}

fn pad(value: &str, spec: &str) -> String {
    let Some((align, width)) = spec.split_at_checked(1) else { return value.into() };
    let Ok(width) = width.parse::<usize>() else { return value.into() };
    let len = value.chars().count();
    if len >= width {
        return value.into();
    }
    let spaces = width - len;
    match align {
        ">" => format!("{}{value}", " ".repeat(spaces)),
        "^" => {
            let left = spaces / 2;
            format!("{}{value}{}", " ".repeat(left), " ".repeat(spaces - left))
        }
        _ => format!("{value}{}", " ".repeat(spaces)),
    }
}

/// `tr!(key)`: the text for the language in use.
/// `tr!(key, name = value, …)`: the text with its `{name}` placeholders
/// filled; only the chosen language's expression is built.
macro_rules! tr {
    ($key:expr $(,)?) => {
        $crate::i18n::text($key)
    };
    ($key:expr, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::i18n::fill(
            $crate::i18n::text($key),
            &[$( (stringify!($name), $value.to_string()) ),+],
        )
    };
}
