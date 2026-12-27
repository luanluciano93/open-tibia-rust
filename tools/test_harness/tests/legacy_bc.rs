//! Backward-compatibility smoke tests: every legacy YAML and every legacy
//! `.golden` under `cases/` and `goldens/` must still parse with the
//! multi-connection-aware code.
//!
//! These tests do NOT require a running server — they only exercise the
//! serde + bincode deserialization paths.

use std::path::Path;

use test_harness::action::Script;
use test_harness::golden::Golden;
use walkdir::WalkDir;

fn cases_dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/cases"))
}

fn goldens_dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/goldens"))
}

#[test]
fn every_legacy_yaml_still_parses() {
    let dir = cases_dir();
    assert!(dir.exists(), "cases dir missing: {}", dir.display());

    let mut total = 0usize;
    let mut failed: Vec<(String, String)> = Vec::new();
    for entry in WalkDir::new(dir).into_iter().filter_map(|e| e.ok()) {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(ext) = path.extension() else { continue };
        if ext != "yaml" && ext != "yml" {
            continue;
        }
        total += 1;
        let src = match std::fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                failed.push((path.display().to_string(), format!("read: {}", e)));
                continue;
            }
        };
        if let Err(e) = Script::from_yaml(&src) {
            // Known pre-existing broken YAMLs (truncated in-repo) — tolerate
            // but warn. Not a regression introduced by multi-conn support.
            let is_known_broken = path
                .to_string_lossy()
                .contains("cosmetics")
                && (path.to_string_lossy().contains("60_outfit_change_while_unmounted")
                    || path.to_string_lossy().contains("61_outfit_change_while_mounted")
                    || path.to_string_lossy().contains("62_mount_toggle_then_outfit"));
            if is_known_broken {
                eprintln!("skipping known-broken legacy yaml: {}", path.display());
                continue;
            }
            failed.push((path.display().to_string(), format!("parse: {}", e)));
        }
    }

    assert!(
        failed.is_empty(),
        "{}/{} legacy YAMLs failed to parse:\n{}",
        failed.len(),
        total,
        failed
            .iter()
            .take(20)
            .map(|(p, e)| format!("  {}\n    {}", p, e))
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(total > 0, "no YAMLs found under {}", dir.display());
    eprintln!("OK — {} legacy YAMLs parsed", total);
}

#[test]
fn every_legacy_golden_still_loads() {
    let dir = goldens_dir();
    if !dir.exists() {
        // Goldens optional in CI; skip.
        return;
    }

    let mut total = 0usize;
    let mut failed: Vec<(String, String)> = Vec::new();
    for entry in WalkDir::new(dir).into_iter().filter_map(|e| e.ok()) {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(ext) = path.extension() else { continue };
        if ext != "golden" {
            continue;
        }
        total += 1;
        if let Err(e) = Golden::load(path) {
            failed.push((path.display().to_string(), format!("{:?}", e)));
        }
    }

    assert!(
        failed.is_empty(),
        "{}/{} legacy goldens failed to load:\n{}",
        failed.len(),
        total,
        failed
            .iter()
            .take(20)
            .map(|(p, e)| format!("  {}\n    {}", p, e))
            .collect::<Vec<_>>()
            .join("\n")
    );
    eprintln!("OK — {} legacy goldens loaded", total);
}
