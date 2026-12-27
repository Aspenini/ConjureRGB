//! Gives the program its icon, version details and a manifest asking for no special rights.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../assets/icons/conjure.ico");
    println!("cargo:rerun-if-changed=../../assets/windows/app.manifest");
    #[cfg(windows)]
    if let Err(e) = winresource::WindowsResource::new()
        .set("ProductName", "ConjureRGB")
        .set("FileDescription", "ConjureRGB command line")
        .set_icon("../../assets/icons/conjure.ico")
        .set_manifest_file("../../assets/windows/app.manifest")
        .compile()
    {
        println!("cargo:warning=Windows resources were not added: {e}");
    }
}
