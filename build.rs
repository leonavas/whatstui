//! Puts the WhatsApp helper (rustzap) in `$OUT_DIR/whatstui-bridge`, for
//! `bridge.rs` to carry inside whatstui: the release in `rustzap.sums`, or
//! the binary that `RUSTZAP_BIN` names.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} not set"));
    let root = PathBuf::from(env("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env("OUT_DIR"));

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=rustzap.sums");
    println!("cargo:rerun-if-env-changed=RUSTZAP_BIN");
    let out = out_dir.join("whatstui-bridge");
    match std::env::var("RUSTZAP_BIN").ok().filter(|p| !p.is_empty()).map(PathBuf::from) {
        Some(bin) => {
            assert!(bin.is_absolute() && bin.is_file(), "RUSTZAP_BIN is not an absolute path to a file: {}", bin.display());
            println!("cargo:rerun-if-changed={}", bin.display());
            std::fs::copy(&bin, &out).unwrap_or_else(|e| panic!("copying {}: {e}", bin.display()));
        }
        None => download(&root, &out, &env("CARGO_CFG_TARGET_ARCH")),
    }

    locales(&root, &out_dir);
}

/// The rustzap release that `rustzap.sums` names, checked against its SHA-256.
fn download(root: &Path, out: &Path, arch: &str) {
    let sums = std::fs::read_to_string(root.join("rustzap.sums")).expect("reading rustzap.sums");
    let field = |key: &str| sums.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(' ')).map(str::trim);
    let version = field("version").expect("no version in rustzap.sums");
    let sum = field(arch).unwrap_or_else(|| panic!("rustzap has no release for {arch}: set RUSTZAP_BIN to a build of your own"));
    let url = format!("https://github.com/leonavas/rustzap/releases/download/v{version}/rustzap-{arch}");
    let fetched = Command::new("curl").args(["-fsSL", "--proto", "=https", "--retry", "3", "-o"]).arg(out).arg(&url).status();
    assert!(fetched.is_ok_and(|s| s.success()), "downloading {url} failed (curl): try again, or set RUSTZAP_BIN");
    let found = Command::new("sha256sum").arg(out).output().expect("running sha256sum");
    let found = String::from_utf8_lossy(&found.stdout);
    if found.split_whitespace().next().map(|s| s.trim_start_matches('\\')) != Some(sum) {
        let _ = std::fs::remove_file(out);
        panic!("{url} does not have the SHA-256 in rustzap.sums");
    }
}

/// Turns `locales/ui/<code>.tsv` into `$OUT_DIR/locales.rs`: one
/// `(code, name, contents)` per file, English first. A new language is a
/// new file here; nothing else in the build needs to change.
fn locales(root: &PathBuf, out_dir: &PathBuf) {
    let dir = root.join("locales").join("ui");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "tsv")).collect())
        .unwrap_or_default();
    files.sort();
    // English is the fallback: keep it first whatever the file names are.
    files.sort_by_key(|p| p.file_stem().is_none_or(|s| s != "en"));

    let mut out = String::from("pub static LANGS: &[(&str, &str, &str)] = &[\n");
    for file in files {
        let code = file.file_stem().and_then(|s| s.to_str()).expect("locale file name");
        let body = std::fs::read_to_string(&file).expect("reading a locale file");
        let name = body
            .lines()
            .find_map(|l| l.strip_prefix("# name:").map(str::trim))
            .filter(|n| !n.is_empty())
            .unwrap_or(code);
        out.push_str(&format!("    ({code:?}, {name:?}, include_str!({:?})),\n", file.display().to_string()));
    }
    out.push_str("];\n");
    std::fs::write(out_dir.join("locales.rs"), out).expect("writing the locale table");
}
