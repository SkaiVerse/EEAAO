fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_OS");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        #[cfg(target_os = "windows")]
        {
            let ver = env!("CARGO_PKG_VERSION");
            let mut res = winresource::WindowsResource::new();
            res.set_icon("../../assets/eeaao.ico");
            res.set("ProductName", "EEAAO");
            res.set("FileDescription", "EEAAO Multi-Device Control, Clipboard & File Hub");
            res.set("ProductVersion", ver);
            res.set("FileVersion", ver);
            if let Err(e) = res.compile() {
                println!("cargo:warning=winresource failed: {e}");
            }
        }
    }
}
