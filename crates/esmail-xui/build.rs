//! Attaches the application icon and version information to the esmail-xui
//! binary on Windows, so Explorer, the taskbar and Alt+Tab show esMail's icon
//! and name. On other hosts this is a no-op.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../esmail/assets/icon.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("../esmail/assets/icon.ico")
        .set("ProductName", "esMail")
        .set("FileDescription", "esMail - IMAP mail client (xui)")
        .set("OriginalFilename", "esmail-xui.exe");
    resource.compile().expect("embed the esmail-xui icon and version info");
}
