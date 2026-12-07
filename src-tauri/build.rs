fn main() {
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "diagnostics",
            "set_role",
            "operation",
            "cancel",
            "network",
        ]),
    ))
    .expect("Tauri build");
}
