//! Builds the WhatsApp bridge (bridge/, Go + whatsmeow) into
//! `$OUT_DIR/whatstui-bridge`, for `bridge.rs` to carry inside whatstui.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} not set"));
    let root = PathBuf::from(env("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env("OUT_DIR"));
    let out = out_dir.join("whatstui-bridge");
    let release = env("PROFILE") == "release";

    let mut args: Vec<String> = vec!["build".into(), "-trimpath".into()];
    if release {
        args.extend(["-ldflags".into(), "-s -w".into()]);
    }
    args.extend(["-o".into(), out.display().to_string(), ".".into()]);

    // `go` from PATH, or through mise (mise.toml pins it) when it isn't there.
    let run = |prog: &str, pre: &[&str]| {
        Command::new(prog)
            .args(pre)
            .args(&args)
            .current_dir(root.join("bridge"))
            .env("CGO_ENABLED", "1")
            .status()
    };
    let status = run("go", &[]).or_else(|_| run("mise", &["exec", "--", "go"])).expect("go build of bridge/ (install Go, or mise)");
    assert!(status.success(), "building the WhatsApp bridge (bridge/) failed");

    // The whole folder: a new .go file counts too.
    for p in ["bridge", "build.rs"] {
        println!("cargo:rerun-if-changed={p}");
    }

    locales(&root, &out_dir);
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
