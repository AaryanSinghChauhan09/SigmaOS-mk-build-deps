// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration tests for the mk-build-deps CLI.

use std::process::Command;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_mk-build-deps"))
}

fn write_control(dir: &std::path::Path, text: &str) -> std::path::PathBuf {
    let p = dir.join("debian-control");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, text).unwrap();
    p
}

const CONTROL: &str = "Source: foo\nSection: devel\n\
Build-Depends: debhelper-compat (= 13),\n\
\tcargo:native | rustc, cmake <nocheck>\n\
Build-Depends-Indep: texlive-latex-base | texlive-latex-recommended\n\n\
Package: foo\nArchitecture: any\n";

#[test]
fn prints_apt_get_command_by_default() {
    let dir = std::env::temp_dir().join(format!("mbd-{}", std::process::id()));
    let ctl = write_control(&dir, CONTROL);
    let out = bin().arg(&ctl).output().unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("apt-get install -y --no-install-recommends"));
    assert!(stdout.contains("debhelper-compat"));
    assert!(stdout.contains("cargo"));
    assert!(stdout.contains("cmake"));
    assert!(stdout.contains("texlive-latex-base"));
    assert!(!stdout.contains("rustc")); // first alternative wins
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn print_flag_lists_packages() {
    let dir = std::env::temp_dir().join(format!("mbd-p-{}", std::process::id()));
    let ctl = write_control(&dir, CONTROL);
    let out = bin().arg("--print").arg(&ctl).output().unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["debhelper-compat", "cargo", "cmake", "texlive-latex-base"]
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn arch_flag_selects_alternative() {
    let dir = std::env::temp_dir().join(format!("mbd-a-{}", std::process::id()));
    let ctl = write_control(
        &dir,
        "Source: x\nBuild-Depends: libfoo-dev [amd64] | libbar-dev [arm64]\n",
    );
    let out = bin()
        .arg("--arch=arm64")
        .arg("--print")
        .arg(&ctl)
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(stdout.trim(), "libbar-dev");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn profile_flag_excludes_dep() {
    let dir = std::env::temp_dir().join(format!("mbd-pr-{}", std::process::id()));
    let ctl = write_control(&dir, "Source: x\nBuild-Depends: cmake <nocheck>, foo\n");
    let out = bin()
        .arg("--profile=nocheck")
        .arg("--print")
        .arg(&ctl)
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(stdout.trim(), "foo");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn tool_flag_aptitude() {
    let dir = std::env::temp_dir().join(format!("mbd-t-{}", std::process::id()));
    let ctl = write_control(&dir, CONTROL);
    let out = bin().arg("--tool=aptitude").arg(&ctl).output().unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.starts_with("aptitude install -y --without-recommends"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn missing_file_fails() {
    let out = bin().arg("/nonexistent/control").output().unwrap();
    assert!(!out.status.success());
}

#[test]
fn no_source_stanza_fails() {
    let dir = std::env::temp_dir().join(format!("mbd-e-{}", std::process::id()));
    let ctl = write_control(&dir, "Package: x\nArchitecture: any\n");
    let out = bin().arg(&ctl).output().unwrap();
    assert!(!out.status.success());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn help_exits_zero() {
    let out = bin().arg("--help").output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("usage:"));
}
