fn main() {
    #[cfg(windows)]
    if cfg!(not(debug_assertions)) {
        println!("cargo:rerun-if-changed=../docs/assets/vsd-desktop.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../docs/assets/vsd-desktop.ico");
        res.compile().expect("Failed to embed icon resource");
    }
}
