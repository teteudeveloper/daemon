//! Runs the real binary against configuration files on disk.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn daemond(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_daemond"))
        .args(args)
        .env_clear()
        .env("HOME", home)
        .output()
        .unwrap_or_else(|error| panic!("could not run daemond: {error}"))
}

/// An empty home for each test, inside Cargo's own temporary directory.
fn empty_home(test: &str) -> PathBuf {
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(home.join(".config/daemon"))
        .unwrap_or_else(|error| panic!("could not create {}: {error}", home.display()));
    home
}

#[test]
fn uses_the_defaults_without_a_file() {
    let output = daemond(&empty_home("defaults"), &["check-config"]);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("valores padrão"));
}

#[test]
fn refuses_an_invalid_file_with_a_clear_message() {
    let home = empty_home("invalid");
    let file = home.join(".config/daemon/daemon.toml");
    fs::write(&file, "[wake]\nsimilarity_threshold = 3.0\n").unwrap();

    for command in ["check-config", "run"] {
        let output = daemond(&home, &[command]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{command}");
        assert!(stderr.contains("wake.similarity_threshold"), "{stderr}");
        assert!(stderr.contains("no máximo 1"), "{stderr}");
    }
}

#[test]
fn refuses_a_missing_file_asked_for_by_name() {
    let output = daemond(
        &empty_home("missing"),
        &["check-config", "--config", "/nao/existe.toml"],
    );
    assert!(!output.status.success());
}
