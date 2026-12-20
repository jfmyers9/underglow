fn main() {
    let app = tauri_build::AppManifest::new().commands(&["engine_status", "preview_meter"]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(app))
        .expect("build Studio command permissions");
}
