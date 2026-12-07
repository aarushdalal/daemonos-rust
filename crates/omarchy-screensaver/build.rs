fn main() {
    println!("cargo:rerun-if-changed=c/audio_spectrum.c");

    let mut build = cc::Build::new();
    build.file("c/audio_spectrum.c").opt_level(3);

    if let Ok(lib) = pkg_config::Config::new().probe("libpulse-simple") {
        for inc in &lib.include_paths {
            build.include(inc);
        }
    }

    build.compile("omarchy_audio_spectrum");
    println!("cargo:rustc-link-lib=pulse-simple");
    println!("cargo:rustc-link-lib=pulse");
    println!("cargo:rustc-link-lib=m");
    println!("cargo:rustc-link-lib=EGL");
}
