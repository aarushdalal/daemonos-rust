use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=c/vips_thumb.c");

    let output = Command::new("pkg-config")
        .args(["--cflags", "--libs", "vips"])
        .output()
        .expect("pkg-config failed for vips");
    if !output.status.success() {
        panic!(
            "pkg-config --cflags --libs vips failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let flags = String::from_utf8_lossy(&output.stdout);

    let mut build = cc::Build::new();
    build.file("c/vips_thumb.c").opt_level(3);

    for tok in flags.split_whitespace() {
        if let Some(inc) = tok.strip_prefix("-I") {
            build.include(inc);
        } else if let Some(def) = tok.strip_prefix("-D") {
            if let Some((k, v)) = def.split_once('=') {
                build.define(k, Some(v));
            } else {
                build.define(def, None);
            }
        } else if let Some(lib) = tok.strip_prefix("-l") {
            println!("cargo:rustc-link-lib={lib}");
        } else if let Some(dir) = tok.strip_prefix("-L") {
            println!("cargo:rustc-link-search=native={dir}");
        }
    }

    build.compile("omarchy_vips_thumb");
}
