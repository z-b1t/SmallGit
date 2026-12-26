fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo::rerun-if-changed=assets/gittools.ico");
        winresource::WindowsResource::new()
            .set("ProductName", "GitTools")
            .set("FileDescription", "GitTools")
            .set_icon("assets/gittools.ico")
            .compile_for("gittools")
            .expect("无法编译 GitTools 的 Windows 图标资源");
    }
}
