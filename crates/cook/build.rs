//! Embeds the frying pan as `cook.exe`'s icon (SPEC.md 4.1, step 7): draws
//! it at every size (`src/icon.rs`), writes the icon resource as a COFF
//! object (`build/res.rs`) and links it into the executable. No resource
//! compiler or crate is needed, and nothing outside `OUT_DIR` is written.

#[path = "src/icon.rs"]
#[allow(dead_code)]
mod icon;
#[path = "build/res.rs"]
#[allow(dead_code)]
mod res;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build/res.rs");
    println!("cargo:rerun-if-changed=src/icon.rs");
    let var = |name| std::env::var(name).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") != "windows" {
        return;
    }
    let machine = match var("CARGO_CFG_TARGET_ARCH").as_str() {
        "x86_64" => res::X86_64,
        "x86" => res::X86,
        "aarch64" => res::ARM64,
        other => {
            println!("cargo:warning=no icon resource for {other}");
            return;
        }
    };
    let out = std::path::PathBuf::from(var("OUT_DIR"));
    let images = res::images();
    let ext = if var("CARGO_CFG_TARGET_ENV") == "msvc" {
        "obj"
    } else {
        "o"
    };
    let object = out.join(format!("cook-icon.{ext}"));
    std::fs::write(&object, res::coff(&machine, &images)).expect("writing the icon resource");
    std::fs::write(out.join("cook.ico"), res::ico(&images)).expect("writing cook.ico");
    // Only the executable: examples and tests don't need an icon.
    println!("cargo:rustc-link-arg-bins={}", object.display());
}
