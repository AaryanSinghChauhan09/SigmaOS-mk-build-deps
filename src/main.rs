// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]
//! mk-build-deps — install build dependencies from debian/control.

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use sigmaos_mk_build_deps::{install_argv, Tool};

const USAGE: &str = "usage: mk-build-deps [options] <control-file>\n\
\x20  --arch=ARCH       build architecture (default: host dpkg arch or amd64)\n\
\x20  --profile=P[,P]   build profile restrictions (e.g. nocheck,cross)\n\
\x20  --tool=TOOL       apt-get (default) or aptitude\n\
\x20  --install         execute the resolved install command\n\
\x20  --print           print the resolved package list (default action)\n\
\x20  -h, --help        this help\n";

fn main() -> ExitCode {
    let mut arch = env::var("DEB_HOST_ARCH").unwrap_or_else(|_| "amd64".to_string());
    let mut profiles = BTreeSet::new();
    let mut tool = Tool::AptGet;
    let mut install = false;
    let mut print_pkgs = false;
    let mut file: Option<PathBuf> = None;

    for arg in env::args().skip(1) {
        if let Some(v) = arg.strip_prefix("--arch=") {
            arch = v.to_string();
        } else if let Some(v) = arg.strip_prefix("--profile=") {
            profiles = v
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        } else if let Some(v) = arg.strip_prefix("--tool=") {
            match Tool::parse(v) {
                Some(t) => tool = t,
                None => {
                    eprintln!("mk-build-deps: unknown tool {v:?} (apt-get|aptitude)");
                    return ExitCode::from(2);
                }
            }
        } else if arg == "--install" {
            install = true;
        } else if arg == "--print" {
            print_pkgs = true;
        } else if arg == "-h" || arg == "--help" {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        } else if arg.starts_with('-') {
            eprintln!("mk-build-deps: unknown option {arg}");
            eprint!("{USAGE}");
            return ExitCode::from(2);
        } else if file.is_none() {
            file = Some(PathBuf::from(arg));
        } else {
            eprintln!("mk-build-deps: unexpected argument {arg}");
            return ExitCode::from(2);
        }
    }

    let Some(path) = file else {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    };
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("mk-build-deps: cannot read {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };

    let argv = match install_argv(&text, &arch, &profiles, tool) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("mk-build-deps: {e}");
            return ExitCode::FAILURE;
        }
    };

    if install {
        let (prog, args) = argv.split_first().unwrap();
        let status = std::process::Command::new(prog).args(args).status();
        match status {
            Ok(s) if s.success() => ExitCode::SUCCESS,
            Ok(s) => ExitCode::from(s.code().unwrap_or(1) as u8),
            Err(e) => {
                eprintln!("mk-build-deps: failed to run {}: {e}", prog);
                ExitCode::FAILURE
            }
        }
    } else if print_pkgs {
        // print package names only (argv minus tool prefix)
        let skip = match tool {
            Tool::AptGet => 4,
            Tool::Aptitude => 3,
        };
        for p in &argv[skip.min(argv.len())..] {
            println!("{p}");
        }
        ExitCode::SUCCESS
    } else {
        println!("{}", argv.join(" "));
        ExitCode::SUCCESS
    }
}
