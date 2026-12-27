fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo::rerun-if-changed=assets/smallgit.ico");
        winresource::WindowsResource::new()
            .set("ProductName", "SmallGit")
            .set("FileDescription", "SmallGit")
            .set_icon("assets/smallgit.ico")
            .compile_for("smallgit")
            .expect("无法编译 SmallGit 的 Windows 图标资源");
    }
}
