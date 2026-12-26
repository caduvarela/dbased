//! Windows-only link settings, icon and version resource for the `dbased` binary.

use std::error::Error;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS")? != "windows" {
        return Ok(());
    }

    // @NOTE: Windows gives the main thread 1 MiB against 8 MiB on Linux, and GPUI lays out and
    // paints recursively on it.
    if std::env::var("CARGO_CFG_TARGET_ENV")? == "msvc" {
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }

    let version = std::env::var("CARGO_PKG_VERSION")?;
    let numbers = [
        std::env::var("CARGO_PKG_VERSION_MAJOR")?,
        std::env::var("CARGO_PKG_VERSION_MINOR")?,
        std::env::var("CARGO_PKG_VERSION_PATCH")?,
    ]
    .join(",");
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR")?;
    let icon = format!("{manifest_dir}/../../assets/icon/dbased.ico");
    println!("cargo:rerun-if-changed={icon}");
    let script = PathBuf::from(std::env::var("OUT_DIR")?).join("version.rc");
    let resources = icon_resource(&icon) + &version_resource(&numbers, &version);
    std::fs::write(&script, resources)?;
    // @NOTE: GPUI already embeds the application manifest, so this one adds only these two.
    embed_resource::compile(&script, embed_resource::NONE).manifest_optional()?;
    Ok(())
}

// @NOTE: GPUI loads the window and taskbar icon from resource id 1.
fn icon_resource(path: &str) -> String {
    // @NOTE: a backslash starts an escape in a resource script.
    let path = path.replace('\\', "/");
    format!("1 ICON \"{path}\"\n")
}

fn version_resource(numbers: &str, version: &str) -> String {
    format!(
        r#"1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "FileDescription", "DBased"
            VALUE "FileVersion", "{version}"
            VALUE "InternalName", "dbased"
            VALUE "LegalCopyright", "GPL-3.0-only"
            VALUE "OriginalFilename", "dbased.exe"
            VALUE "ProductName", "DBased"
            VALUE "ProductVersion", "{version}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    )
}
