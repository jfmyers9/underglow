use serde_json::{Value, json};

/// A persisted disk preset with synthetic executable and volume identities.
pub fn command_store() -> Value {
    let mount = if cfg!(target_os = "macos") {
        "/System/Volumes/Data"
    } else {
        "/"
    };
    json!({
        "schema_version": 1,
        "revision": 1,
        "sources": [{
            "connection_id": "cmd-00000000000000000000000000000001",
            "operation_id": "fixture-disk",
            "revision": 1,
            "execution_revision": 1,
            "name": "Disk utilization",
            "program": "/bin/df",
            "executable": {"device": 1, "inode": 2, "changed": [3, 4]},
            "sha256": "00".repeat(32),
            "volume": [5, 6],
            "args": ["-Pk", mount],
            "working_dir": "/",
            "environment": "minimal-c-v1",
            "reader": "df-posix-k-v1",
            "interval_seconds": 60,
            "timeout_seconds": 3,
            "fields": [
                {"field_id": "field-00000000000000000000000000000001", "selector": "used_percent", "unit": "%"},
                {"field_id": "field-00000000000000000000000000000002", "selector": "available_gib", "unit": "GiB"}
            ]
        }]
    })
}
