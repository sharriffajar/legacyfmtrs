fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "linux" || target_os == "freebsd" || target_os == "netbsd" {
        println!("cargo:rustc-cdylib-link-arg=-Wl,-soname,liblegacyfmtrs.so.0");
    }
}
