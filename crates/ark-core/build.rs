use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    println!("cargo:rerun-if-changed=../../.git/refs/heads");

    let git_sha = Command::new("git")
        .args(["rev-parse", "--short=7", "HEAD"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "local".to_owned());

    let profile = std::env::var("PROFILE").unwrap_or_else(|_| "debug".to_owned());

    println!("cargo:rustc-env=ARK_GIT_COMMIT={git_sha}");
    println!("cargo:rustc-env=ARK_BUILD_PROFILE={profile}");
}
