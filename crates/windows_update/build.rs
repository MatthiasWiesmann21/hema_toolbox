// Embeds the Windows version resource (file version from Cargo.toml)
// so the toolbox can tell which version of a tool is installed.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set("FileDescription", "hema Windows-Update-Reparatur");
        res.set("ProductName", "hema Windows-Update-Reparatur");
        if let Err(e) = res.compile() {
            // Never fail the build over the resource (e.g. missing rc.exe
            // in a non-MSVC environment) — worst case there is no version.
            println!("cargo:warning=version resource not embedded: {e}");
        }
    }
}
