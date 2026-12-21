fn main() {
    let app = tauri_build::AppManifest::new().commands(&[
        "api_list",
        "api_details",
        "api_test_start",
        "api_test_result",
        "api_test_cancel",
        "api_save",
        "api_enable",
        "api_disable",
        "api_configure",
        "api_delete",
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
