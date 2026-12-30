fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=macos/Info.plist");
        println!(
            "cargo:rustc-link-arg-bin=recorder=-Wl,-sectcreate,__TEXT,__info_plist,macos/Info.plist"
        );
    }
}
