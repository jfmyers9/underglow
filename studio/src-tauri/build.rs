fn main() {
    let app = tauri_build::AppManifest::new().commands(&[
        "engine_status",
        "cpu_sample",
        "open_editor",
        "edit_draft",
        "load_active",
        "preview_frame",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(app))
        .expect("build Studio command permissions");
}
