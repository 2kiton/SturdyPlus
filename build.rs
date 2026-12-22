//! Runs before the app is compiled. On Windows it builds the program's icon
//! and details into Sturdy+.exe, where File Explorer, the taskbar and Task
//! Manager find them. The Mac keeps these in the app bundle instead (see
//! `scripts/bundle.sh`), so this does nothing there.
//!
//! Windows reads them from a "resource" inside the .exe file. `winresource`
//! writes one and runs Microsoft's resource compiler (`rc.exe`, part of the
//! C++ build tools) to build it in.

fn main() {
    // Build again only if the icon or this file changes, not on every edit.
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=assets/AppIcon.ico");

    // `cfg(windows)` asks about the computer doing the building, which is
    // where `winresource` is installed (see Cargo.toml). The variable asks
    // about the computer the app is built for. Both are Windows here.
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        // Number 1, which the windows load with `LoadImageW` (see
        // `src/win/theme.rs`). Explorer shows the first icon, which is this.
        resource.set_icon_with_id("assets/AppIcon.ico", "1");
        // Task Manager lists the program by its description, so it reads
        // "Sturdy+" rather than the package's sentence-long description.
        // The version numbers come from Cargo.toml by themselves.
        resource.set("FileDescription", "Sturdy+");
        resource.set("ProductName", "Sturdy+");
        resource
            .compile()
            .expect("couldn't build the icon into the program. Are Microsoft's C++ build tools installed?");
    }
}
