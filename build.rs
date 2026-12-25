fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Packs the list of addresses to fill in at each start, which takes 1.1 MB off the program.
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "gnu") {
        println!("cargo:rustc-link-arg-bins=-Wl,-z,pack-relative-relocs");
    }
}
