fn main() {
    slint_build::compile("ui/app.slint").expect("the window compiles");
    icon();
}

/// The icon and the name Windows shows for navi.exe. Only Windows has the tool that puts them there.
#[cfg(windows)]
fn icon() {
    println!("cargo:rerun-if-changed=ui/navi.ico");
    winresource::WindowsResource::new()
        .set_icon("ui/navi.ico")
        .set("ProductName", "Navi")
        .set("FileDescription", "Navi")
        .compile()
        .expect("the icon goes in");
}

#[cfg(not(windows))]
fn icon() {}
