#![forbid(unsafe_code)]

use std::{env, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    for name in [
        "CPUBENCH_BUILD",
        "RUSTFLAGS",
        "CARGO_BUILD_RUSTFLAGS",
        "CARGO_ENCODED_RUSTFLAGS",
    ] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    let build = env::var("CPUBENCH_BUILD").unwrap_or_else(|_| {
        let flags = env::var("CARGO_ENCODED_RUSTFLAGS").unwrap_or_default();
        let native = flags.split('\x1f').any(|flag| {
            flag.split_once("target-cpu=")
                .is_some_and(|(_, cpu)| !matches!(cpu, "generic" | "x86-64"))
                || flag
                    .split_once("target-feature=")
                    .is_some_and(|(_, features)| {
                        features
                            .split(',')
                            .any(|feature| feature.starts_with('+') && feature != "+crt-static")
                    })
        });
        if native { "native" } else { "portable" }.to_owned()
    });
    println!("cargo:rustc-env=CPUBENCH_BUILD={build}");

    let rustc = env::var_os("RUSTC").expect("Cargo did not set RUSTC");
    let output = Command::new(rustc)
        .arg("--version")
        .output()
        .expect("could not run rustc --version");
    assert!(output.status.success(), "rustc --version failed");
    let version = String::from_utf8(output.stdout).expect("rustc version was not UTF-8");
    println!("cargo:rustc-env=RUSTC_VERSION={}", version.trim());
}
