use super::*;
use serde_json::{Value, json};

fn edit(editor: &mut Editor, value: Value) -> Result<Value, String> {
    let edit: Edit = serde_json::from_value(value).map_err(|e| e.to_string())?;
    let view = editor.edit(&editor.draft.view().generation, edit, None)?;
    Ok(json!(view))
}

fn frame(editor: &mut Editor, brightness: u8) -> Value {
    json!(
        editor
            .frame(
                editor.draft.view().generation,
                Values::default(),
                brightness
            )
            .unwrap()
    )
}

fn weather(editor: &mut Editor) -> Value {
    edit(
        editor,
        json!({"kind":"temperature-wash","connection_id":"berlin",
        "field":{"field_id":"temperature_2m","unit":"°C","example":4800}}),
    )
    .unwrap()
}

#[test]
fn desktop_temperature_contract_matches_the_control_frame_and_keeps_simulation_private() {
    let mut editor = Editor::new().unwrap();
    let view = weather(&mut editor);
    assert_eq!(view["schema_version"], 6);
    assert_eq!(view["animated"], false);
    assert_eq!(view["layers"][0]["target"], json!({"kind":"whole"}));
    assert_eq!(view["layers"][0]["visualization"]["kind"], "color-scale");
    assert_eq!(
        view["layers"][0]["visualization"]["stops"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    assert_eq!(view["api_signals"][0]["example"], true);
    let saved = editor.draft.doc.clone();
    let first = frame(&mut editor, 180);
    assert_eq!(first["generation"], view["generation"]);
    assert_eq!(first["rgb"], json!(vec![[33, 151, 143]; 84]));
    assert_eq!(first["meters"], json!({}));
    assert_eq!(
        first["visualizations"]["scale-1"],
        json!({
            "kind":"color-scale","signal_id":"temperature","health":"ready","active":true,
            "value_milli":4800,"value_bp":null,"unit":"°C","resolved_rgb":[47,215,203],"clamped":false
        })
    );
    for (value, rgb, clamped) in [
        (-5000, [42, 156, 242], false),
        (0, [34, 211, 238], false),
        (50000, [244, 63, 94], true),
    ] {
        edit(
            &mut editor,
            json!({"kind":"simulate-field","id":"temperature","value_milli":value}),
        )
        .unwrap();
        let next = frame(&mut editor, 255);
        assert_eq!(next["rgb"], json!(vec![rgb; 84]));
        assert_eq!(next["visualizations"]["scale-1"]["clamped"], clamped);
        assert_eq!(editor.draft.doc, saved);
        assert!(
            editor
                .frame(
                    first["generation"].as_str().unwrap().into(),
                    Values::default(),
                    255
                )
                .is_err()
        );
    }
    edit(&mut editor, json!({"kind":"all-live"})).unwrap();
    let missing = frame(&mut editor, 255);
    assert_eq!(missing["rgb"], json!(vec![[0; 3]; 84]));
    assert_eq!(missing["visualizations"]["scale-1"]["active"], false);
    assert!(missing["visualizations"]["scale-1"]["resolved_rgb"].is_null());
    assert_eq!(editor.draft.doc, saved);
    assert!(editor.draft.live());
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert!(editor.draft.doc.layers.is_empty());
}

#[test]
fn identical_meter_fill_does_not_hide_a_new_scale_publication() {
    let mut editor = Editor::new().unwrap();
    weather(&mut editor);
    edit(&mut editor, json!({"kind":"all-live"})).unwrap();
    edit(
        &mut editor,
        json!({"kind":"update-field","id":"temperature","settings":{
        "name":"Temperature","min_milli":-10000,"max_milli":30000,"unit":"°C"}}),
    )
    .unwrap();
    edit(
        &mut editor,
        json!({"kind":"add","signal":"temperature","keys":["F1","F2"]}),
    )
    .unwrap();
    let generation = editor.draft.view().generation;
    for (sequence, raw, expected) in [(1, 30000, [245, 111, 53]), (2, 32500, [244, 87, 73])] {
        let batch=serde_json::from_value(json!({"generation":"engine","samples":{},"fields":[{
            "key":{"connection_id":"berlin","field_id":"temperature_2m"},"revision":"1","sequence":sequence.to_string(),
            "age_ms":1,"max_age_ms":60000,"health":"ready","value_milli":raw,"reason":null
        }]})).unwrap();
        editor.cache(&batch);
        let values = Values {
            fields: vec![format!("api:engine:berlin:temperature_2m:1:{sequence}")],
            ..Default::default()
        };
        let frame = editor.frame(generation.clone(), values, 255).unwrap();
        assert_eq!(frame.sequence, sequence.to_string());
        assert_eq!(frame.meters["meter-1"].lit, 2);
        assert_eq!(frame.meters["meter-1"].normalized, Some(10000));
        assert_eq!(frame.rgb[0], expected);
        assert_eq!(
            json!(frame.visualizations["scale-1"])["resolved_rgb"],
            json!(expected)
        );
        assert_eq!(json!(frame.visualizations["meter-1"])["value_milli"], raw);
    }
}

#[test]
fn convert_preserves_identity_and_requires_explicit_keys_for_whole() {
    let mut editor = Editor::new().unwrap();
    weather(&mut editor);
    let before = editor.draft.doc.clone();
    let convert = |kind: &str, target: Value| {
        json!({"kind":"layer","id":"scale-1",
        "change":{"kind":"convert","visualization":kind,"target":target}})
    };
    let generation = editor.draft.view().generation;
    assert!(edit(&mut editor, convert("gradient-meter", Value::Null)).is_err());
    assert_eq!(editor.draft.view().generation, generation);
    let meter = edit(
        &mut editor,
        convert(
            "gradient-meter",
            json!({"kind":"selection","keys":["F2","F1"]}),
        ),
    )
    .unwrap();
    assert_eq!(meter["schema_version"], 4);
    assert_eq!(
        meter["layers"][0]["visualization"]["colors"],
        json!([[50, 100, 245], [67, 220, 146], [244, 63, 94]])
    );
    let scale = edit(&mut editor, convert("color-scale", Value::Null)).unwrap();
    assert_eq!(scale["layers"][0]["target"], meter["layers"][0]["target"]);
    assert_eq!(scale["layers"][0]["id"], "scale-1");
    assert_eq!(scale["schema_version"], 6);
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(editor.draft.doc, before);
}

#[test]
fn scale_edits_validate_before_commit_and_bind_native_system_values() {
    let mut editor = Editor::new().unwrap();
    let created=edit(&mut editor,json!({"kind":"create-signal","metric":"cpu.usage","name":"Load","min_bp":1000,"max_bp":9000,
        "destination":{"kind":"color-scale","target":{"kind":"whole"}}})).unwrap();
    let signal = created["signals"][0]["id"].clone();
    let stops = &created["layers"][0]["visualization"]["stops"];
    assert_eq!(stops[0]["value_milli"], 10000);
    assert_eq!(stops[1]["value_milli"], 90000);
    let change = |change: Value| json!({"kind":"layer","id":"scale-1","change":change});
    let before = editor.draft.doc.clone();
    for invalid in [
        change(json!({"kind":"set-target","target":{"kind":"selection","keys":[]}})),
        change(json!({"kind":"set-stops","stops":[stops[0],stops[0]]})),
        change(json!({"kind":"bind","signal":"missing"})),
        json!({"kind":"simulate","id":signal,"value_bp":10001}),
    ] {
        assert!(edit(&mut editor, invalid).is_err());
        assert_eq!(editor.draft.view().generation, created["generation"]);
        assert_eq!(editor.draft.doc, before);
    }
    edit(
        &mut editor,
        change(json!({"kind":"set-stops","stops":[
        {"value_milli":0,"color":[0,0,0]},{"value_milli":100000,"color":[254,100,0]}]})),
    )
    .unwrap();
    edit(
        &mut editor,
        json!({"kind":"simulate","id":signal,"value_bp":5000}),
    )
    .unwrap();
    let result = frame(&mut editor, 255);
    assert_eq!(result["rgb"], json!(vec![[127, 50, 0]; 84]));
    assert_eq!(result["visualizations"]["scale-1"]["value_bp"], 5000);
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(editor.draft.doc, before);
    edit(
        &mut editor,
        json!({"kind":"add-scale","signal":signal,"target":{"kind":"selection","keys":["F5"]}}),
    )
    .unwrap();
    assert_eq!(editor.draft.doc.layers.len(), 2);
}

#[test]
fn unit_changes_require_confirmation_to_reuse_scale_stops() {
    let mut editor = Editor::new().unwrap();
    let before = weather(&mut editor);
    let mut update = json!({"kind":"update-field","id":"temperature","settings":{
        "name":"Temperature","unit":"°F","min_milli":14000,"max_milli":95000}});
    assert!(
        edit(&mut editor, update.clone())
            .unwrap_err()
            .contains("Confirm")
    );
    assert_eq!(editor.draft.view().generation, before["generation"]);
    update["keep_stops"] = json!(true);
    let view = edit(&mut editor, update).unwrap();
    assert_eq!(view["api_signals"][0]["unit"], "°F");
    assert_eq!(
        view["layers"][0]["visualization"]["stops"],
        before["layers"][0]["visualization"]["stops"]
    );
}
