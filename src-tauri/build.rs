fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").expect("Cargo must provide the target OS");
    assert_eq!(target_os, "macos", "ModelDeck requires a macOS target");
    tauri_build::build();
}
