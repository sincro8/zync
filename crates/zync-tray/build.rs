//! Compiles the Slint window with the translations of `i18n/{en,es}.po` bundled in the binary
//! (ADR 0007). The catalogs carry no context: one `msgid` (the pt-BR text) is shared by the
//! window, the tray menu, notifications and the CLI.

use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("set by cargo"));
    let catalogs = manifest.join("../../i18n");
    // Slint expects `<dir>/<lang>/LC_MESSAGES/<crate>.po`.
    for lang in ["en", "es"] {
        let source = catalogs.join(format!("{lang}.po"));
        println!("cargo:rerun-if-changed={}", source.display());
        let dir = out.join("i18n").join(lang).join("LC_MESSAGES");
        std::fs::create_dir_all(&dir).expect("OUT_DIR is writable");
        std::fs::copy(&source, dir.join("zync-tray.po")).expect("the catalog exists");
    }
    let config = slint_build::CompilerConfiguration::new()
        .with_bundled_translations(out.join("i18n"))
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/app.slint", config).expect("the window compiles");
}
