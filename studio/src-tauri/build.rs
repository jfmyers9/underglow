fn main() {
    let app = tauri_build::AppManifest::new().commands(&[
        "engine_status",
        "live_samples",
        "smoke_presented",
        "open_editor",
        "edit_draft",
        "load_active",
        "list_setups",
        "save_setup",
        "pause_lighting",
        "resume_lighting",
        "start_engine",
        "preview_frame",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(app))
        .expect("build Studio command permissions");
}
