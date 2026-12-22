use super::*;
use serde_json::{Value, json};

pub(super) fn edit(editor: &mut Editor, value: Value) -> Result<Value, String> {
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
    assert_eq!(first["rgb"], json!(vec![[33, 151, 143]; 86]));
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
        assert_eq!(next["rgb"], json!(vec![rgb; 86]));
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
    assert_eq!(missing["rgb"], json!(vec![[0; 3]; 86]));
    assert_eq!(missing["visualizations"]["scale-1"]["active"], false);
    assert!(missing["visualizations"]["scale-1"]["resolved_rgb"].is_null());
    assert_eq!(editor.draft.doc, saved);
    assert!(editor.draft.live());
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert!(editor.draft.doc.layers.is_empty());
}

#[test]
fn mode_and_fn_are_independent_lighting_targets() {
    let mut editor = Editor::new().unwrap();
    weather(&mut editor);
    let view = edit(
        &mut editor,
        json!({"kind":"layer","id":"scale-1","change":{
            "kind":"set-target","target":{"kind":"selection","keys":["Mode","Fn"]}
        }}),
    )
    .unwrap();
    assert_eq!(view["layers"][0]["target"]["keys"], json!(["Mode", "Fn"]));

    let preview = frame(&mut editor, 255);
    let black = json!([0, 0, 0]);
    let lit: Vec<_> = editor
        .keys
        .iter()
        .zip(preview["rgb"].as_array().unwrap())
        .filter_map(|((name, coord), rgb)| {
            (rgb != &black).then_some((name.as_str(), coord.row, coord.column))
        })
        .collect();
    assert_eq!(lit, [("Mode", 0, 14), ("Fn", 5, 12)]);
}

#[test]
fn light_bar_selection_produces_a_separate_preview_color() {
    let mut editor = Editor::new().unwrap();
    weather(&mut editor);
    assert!(frame(&mut editor, 255)["light_bar_rgb"].is_null());

    let target = json!({"kind":"selection","keys":["LightBar"]});
    let view = edit(
        &mut editor,
        json!({"kind":"layer","id":"scale-1","change":{"kind":"set-target","target":target}}),
    )
    .unwrap();
    assert_eq!(view["layers"][0]["target"], target);
    let preview = frame(&mut editor, 180);
    assert_eq!(preview["light_bar_rgb"], json!([33, 151, 143]));
    assert_eq!(preview["light_bar_leds"], json!(vec![[33, 151, 143]; 10]));
    assert_eq!(preview["rgb"], json!(vec![[0; 3]; editor.keys.len()]));

    edit(&mut editor, json!({"kind":"all-live"})).unwrap();
    assert!(frame(&mut editor, 255)["light_bar_rgb"].is_null());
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
    assert_eq!(result["rgb"], json!(vec![[127, 50, 0]; 86]));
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

#[test]
fn editor_inserts_interpolated_colors_and_keeps_invalid_edits_out_of_history() {
    let mut editor = Editor::new().unwrap();
    weather(&mut editor);
    let layer = |change: Value| json!({"kind":"layer","id":"scale-1","change":change});
    let insert = |after: usize| layer(json!({"kind":"insert-stop","after":after}));
    let before = editor.draft.doc.clone();
    let view = edit(&mut editor, insert(0)).unwrap();
    assert_eq!(
        view["layers"][0]["visualization"]["stops"][1],
        json!({"value_milli":-5000,"color":[42,156,242]})
    );
    assert!(edit(&mut editor, insert(7)).is_err());
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(editor.draft.doc, before);

    let adjacent = layer(json!({"kind":"set-stops","stops":[
        {"value_milli":-1,"color":[255,255,255]},
        {"value_milli":0,"color":[1,1,1]},
        {"value_milli":3,"color":[100,100,100]}]}));
    edit(&mut editor, adjacent).unwrap();
    assert!(edit(&mut editor, insert(0)).is_err());
    let view = edit(&mut editor, insert(1)).unwrap();
    assert_eq!(
        view["layers"][0]["visualization"]["stops"][2],
        json!({"value_milli":1,"color":[34,34,34]})
    );
    for _ in 0..2 {
        edit(&mut editor, json!({"kind":"undo"})).unwrap();
    }
    assert_eq!(editor.draft.doc, before);
}

#[test]
fn new_background_selects_the_bottom_and_reordering_is_undoable() {
    let mut editor = Editor::new().unwrap();
    let meter = edit(
        &mut editor,
        json!({"kind":"create-signal","metric":"cpu.usage","name":"CPU",
        "min_bp":0,"max_bp":10000,"destination":{"kind":"meter","keys":["F1","F2"]}}),
    )
    .unwrap();
    let signal = &meter["signals"][0]["id"];
    let view = edit(
        &mut editor,
        json!({"kind":"add-scale","signal":signal,"target":{"kind":"whole"}}),
    )
    .unwrap();
    assert_eq!(view["layers"][0]["id"], "meter-1");
    assert_eq!(view["layers"][1]["id"], "scale-1");
    assert_eq!(view["layers"][1]["opaque"], true);
    edit(
        &mut editor,
        json!({"kind":"simulate","id":signal,"value_bp":5000}),
    )
    .unwrap();
    let change = |change: Value| json!({"kind":"layer","id":"scale-1","change":change});
    let mixed = frame(&mut editor, 255);
    assert_eq!(mixed["meters"]["meter-1"]["lit"], 1);
    edit(&mut editor, change(json!({"kind":"move","up":true}))).unwrap();
    let hidden = frame(&mut editor, 255);
    assert_eq!(hidden["rgb"], json!(vec![[146, 146, 144]; 86]));
    assert_ne!(hidden["rgb"], mixed["rgb"]);
    edit(&mut editor, change(json!({"kind":"move-to-bottom"}))).unwrap();
    assert_eq!(frame(&mut editor, 255)["rgb"], mixed["rgb"]);
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(frame(&mut editor, 255)["rgb"], hidden["rgb"]);
}

#[test]
fn reset_unit_applies_to_all_scales_as_one_edit_and_leaves_the_meter_intact() {
    let mut editor = Editor::new().unwrap();
    weather(&mut editor);
    edit(
        &mut editor,
        json!({"kind":"add-scale","signal":"temperature","temperature":true,
        "target":{"kind":"selection","keys":["Escape"]}}),
    )
    .unwrap();
    edit(
        &mut editor,
        json!({"kind":"add","signal":"temperature","keys":["F1"]}),
    )
    .unwrap();
    let before = editor.draft.doc.clone();
    let settings = json!({"unit":"°F","name":"Temperature","min_milli":14000,"max_milli":95000});
    let view = edit(
        &mut editor,
        json!({"kind":"update-field","id":"temperature","settings":settings,"policy":"reset"}),
    )
    .unwrap();
    for i in [1, 2] {
        let stops = &view["layers"][i]["visualization"]["stops"];
        assert_eq!(stops.as_array().unwrap().len(), 2);
        assert_eq!(stops[0]["value_milli"], 14000);
        assert_eq!(stops[1]["value_milli"], 95000);
    }
    assert_eq!(editor.draft.doc.layers.last(), before.layers.last());
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(editor.draft.doc, before);
    let mut create = json!({"kind":"create-signal","name":"CPU","metric":"cpu.usage","min_bp":1000,"max_bp":9900,
        "destination":{"kind":"bind","layer":"scale-1"}});
    assert!(edit(&mut editor, create.clone()).is_err());
    assert_eq!(editor.draft.doc, before);
    create["destination"]["policy"] = json!("reset");
    let rebound = edit(&mut editor, create).unwrap();
    assert_eq!(
        rebound["layers"][1]["visualization"]["stops"][0]["value_milli"],
        10000
    );
    assert_eq!(
        rebound["layers"][2]["visualization"]["stops"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
}

#[test]
fn unlinked_temperature_example_cannot_be_saved_even_as_a_copy() {
    let mut editor = Editor::new().unwrap();
    let view = edit(
        &mut editor,
        json!({"kind":"temperature-wash","connection_id":"example:berlin",
        "field":{"field_id":"temperature_2m","unit":"°C","example":null}}),
    )
    .unwrap();
    let origin: Origin = serde_json::from_value(
        json!({"generation":"engine","id":"old","revision":"1","library_revision":"2"}),
    )
    .unwrap();
    assert_eq!(view["api_signals"][0]["offline"], true);
    assert_eq!(view["overrides"]["temperature"], 4800);
    let before = view["layers"].clone();
    for name in [None, Some("Example copy".into())] {
        assert!(editor.draft.prepare_save(&origin, name).is_err());
    }
    let linked = edit(
        &mut editor,
        json!({"kind":"relink-field","id":"temperature",
        "key":{"connection_id":"approved","field_id":"outdoor"}}),
    )
    .unwrap();
    assert_eq!(linked["layers"], before);
    assert_eq!(linked["api_signals"][0]["offline"], false);
    assert!(editor.draft.live());
    let (_, saved) = editor.draft.prepare_save(&origin, None).unwrap();
    let serialized = serde_json::to_string(&saved).unwrap();
    assert!(!serialized.contains("example:berlin") && !serialized.contains("4800"));
    let undone = edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(undone["overrides"]["temperature"], 4800);
    assert_eq!(
        frame(&mut editor, 180)["rgb"],
        json!(vec![[33, 151, 143]; 86])
    );
}

#[test]
fn disk_alert_on_escape_over_weather_and_cpu_supports_simulation_undo_and_relink() {
    let mut editor = Editor::new().unwrap();
    weather(&mut editor);
    let cpu = edit(
        &mut editor,
        json!({"kind":"create-signal","metric":"cpu.usage","name":"CPU",
        "min_bp":0,"max_bp":10000,"destination":{"kind":"meter","keys":["F1","F2"]}}),
    )
    .unwrap();
    edit(
        &mut editor,
        json!({"kind":"simulate","id":cpu["signals"][0]["id"],"value_bp":5000}),
    )
    .unwrap();
    let before = frame(&mut editor, 255);
    let view=edit(&mut editor,json!({"kind":"create-command-field","key":{"connection_id":"drive","field_id":"used"},
        "settings":{"name":"Space used","unit":"%","min_milli":0,"max_milli":100000},
        "destination":{"kind":"threshold-indicator","target":{"kind":"selection","keys":["Escape"]}}})).unwrap();
    assert_eq!(view["schema_version"], 7);
    assert_eq!(
        view["layers"][0]["visualization"]["kind"],
        "threshold-indicator"
    );
    assert_eq!(view["layers"][0]["target"]["keys"], json!(["Escape"]));
    let signal = &view["command_signals"][0]["id"];
    let change = |change: Value| json!({"kind":"layer","id":"threshold-1","change":change});
    let saved = editor.draft.doc.clone();
    assert_eq!(frame(&mut editor, 255)["rgb"], before["rgb"]);
    for (n, color) in [
        (79999, [47, 215, 203]),
        (80000, [255, 170, 0]),
        (90000, [255, 35, 35]),
    ] {
        edit(
            &mut editor,
            json!({"kind":"simulate-field","id":signal,"value_milli":n}),
        )
        .unwrap();
        let next = frame(&mut editor, 255);
        let mut expected = before["rgb"].clone();
        expected[0] = json!(color);
        assert_eq!(next["rgb"], expected);
        assert_eq!(editor.draft.doc, saved);
    }
    let mut threshold = view["layers"][0]["visualization"]["threshold"].clone();
    threshold["deadband_milli"] = json!(-1);
    assert!(
        edit(
            &mut editor,
            change(json!({"kind":"set-threshold","threshold":threshold}))
        )
        .is_err()
    );
    assert!(
        edit(
            &mut editor,
            change(json!({"kind":"bind","signal":"temperature"}))
        )
        .is_err()
    );
    assert_eq!(editor.draft.doc, saved);
    threshold["deadband_milli"] = json!(2000);
    threshold["idle_color"] = json!([0, 0, 0]);
    edit(
        &mut editor,
        change(json!({"kind":"set-threshold","threshold":threshold})),
    )
    .unwrap();
    for (n, band) in [(89000, json!(1)), (77999, Value::Null)] {
        edit(
            &mut editor,
            json!({"kind":"simulate-field","id":signal,"value_milli":n}),
        )
        .unwrap();
        assert_eq!(
            frame(&mut editor, 255)["visualizations"]["threshold-1"]["band"],
            band
        );
    }
    assert_eq!(frame(&mut editor, 255)["rgb"][0], json!([0, 0, 0]));
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(editor.draft.doc, saved);
    let removed = edit(&mut editor, change(json!({"kind":"remove"}))).unwrap();
    assert_eq!(removed["schema_version"], 6);
    let added=edit(&mut editor,json!({"kind":"add-threshold","signal":signal,"target":{"kind":"selection","keys":["Escape"]}})).unwrap();
    assert_eq!(
        added["layers"][0]["visualization"],
        view["layers"][0]["visualization"]
    );
}

#[test]
fn pulse_uses_live_then_simulated_battery_with_preview_only_steady_output() {
    let mut editor = Editor::new().unwrap();
    let target =
        json!({"kind":"selection","keys":["ArrowUp","ArrowLeft","ArrowDown","ArrowRight"]});
    let view = edit(
        &mut editor,
        json!({"kind":"create-signal","metric":"battery.level","name":"Battery",
        "min_bp":0,"max_bp":10000,"destination":{"kind":"signal-pulse","target":target}}),
    )
    .unwrap();
    let id = &view["signals"][0]["id"];
    assert_eq!(view["schema_version"], 8);
    assert_eq!(view["layers"][0]["target"], target);
    let doc = editor.draft.doc.clone();
    let steady = |editor: &mut Editor| {
        json!(
            editor
                .frame(
                    editor.draft.view().generation,
                    Values {
                        level: Some(5000),
                        steady_pulses: true,
                        ..Default::default()
                    },
                    255
                )
                .unwrap()
        )
    };
    let peak = steady(&mut editor);
    assert_eq!(peak["visualizations"]["pulse-1"]["period_ms"], 3750);
    assert_eq!(peak["visualizations"]["pulse-1"]["brightness"], 255);
    assert_eq!(
        peak["rgb"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| **p == json!([52, 211, 153]))
            .count(),
        4
    );
    edit(&mut editor, json!({"kind":"simulate","id":id,"value_bp":0})).unwrap();
    assert_eq!(
        steady(&mut editor)["visualizations"]["pulse-1"]["period_ms"],
        1500
    );
    assert!(!editor.draft.live());
    edit(&mut editor, json!({"kind":"all-live"})).unwrap();
    assert_eq!(editor.draft.doc, doc);
    assert_eq!(
        frame(&mut editor, 255)["visualizations"]["pulse-1"]["active"],
        false
    );

    let change = |change: Value| json!({"kind":"layer","id":"pulse-1","change":change});
    let mut pulse = view["layers"][0]["visualization"]["pulse"].clone();
    pulse["high_brightness"] = json!(38);
    assert!(
        edit(
            &mut editor,
            change(json!({"kind":"set-pulse","pulse":pulse}))
        )
        .is_err()
    );
    assert_eq!(editor.draft.doc, doc);
    pulse["high_brightness"] = json!(210);
    pulse["period_at_min_ms"] = json!(2000);
    pulse["color"] = json!([255, 0, 0]);
    edit(
        &mut editor,
        change(json!({"kind":"set-pulse","pulse":pulse})),
    )
    .unwrap();
    let custom = steady(&mut editor);
    assert_eq!(custom["visualizations"]["pulse-1"]["period_ms"], 4000);
    assert!(
        custom["rgb"]
            .as_array()
            .unwrap()
            .contains(&json!([210, 0, 0]))
    );
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(editor.draft.doc, doc);
    for kind in ["gradient-meter", "color-scale", "threshold-indicator"] {
        let converted = edit(
            &mut editor,
            change(json!({"kind":"convert","visualization":kind})),
        )
        .unwrap();
        assert!(converted["schema_version"].as_u64().unwrap() < 8);
        let restored = edit(
            &mut editor,
            change(json!({"kind":"convert","visualization":"signal-pulse"})),
        )
        .unwrap();
        assert_eq!(restored["layers"][0], view["layers"][0]);
    }
    let added = edit(
        &mut editor,
        json!({"kind":"add-pulse","signal":id,"target":{"kind":"whole"}}),
    )
    .unwrap();
    assert_eq!(added["signals"].as_array().unwrap().len(), 1);
    assert_eq!(added["layers"][0]["target"]["kind"], "whole");
}

#[test]
fn conditional_layers_preserve_rules_at_the_desktop_boundary() {
    let doc: SetupDocument =
        serde_json::from_str(include_str!("../../../../examples/battery-context.json")).unwrap();
    let mut editor = Editor::new().unwrap();
    editor.draft.doc = doc.clone();
    editor.install(compile(&doc, &editor.info).unwrap());
    let view = json!(editor.draft.view());
    assert_eq!(
        view["layers"][0]["show_when"],
        json!(doc.layers[2].show_when)
    );
    let render = |editor: &mut Editor, values: Value| {
        json!(
            editor
                .frame(
                    editor.draft.view().generation,
                    serde_json::from_value(values).unwrap(),
                    255
                )
                .unwrap()
        )
    };
    for health in ["stale", "warming", "unavailable"] {
        let snapshot = render(
            &mut editor,
            json!({"level":2200,"health":{"battery.charging":health}}),
        );
        let row = &snapshot["visualizations"]["battery-charging"]["show_when"]["rows"][0];
        assert_eq!(row["health"], health);
        assert_eq!(row["value_milli"], Value::Null);
        assert_eq!(row["result"], "unknown");
        assert_eq!(snapshot["visualizations"]["battery-low"]["active"], false);
    }
    let live = json!({"level":2200,"charging":0});
    let snapshot = render(&mut editor, live.clone());
    assert_eq!(snapshot["visualizations"]["battery-low"]["active"], true);
    assert_eq!(
        snapshot["visualizations"]["battery-charging"]["show_when"]["result"],
        "fail"
    );
    edit(
        &mut editor,
        json!({"kind":"simulate","id":"charging","value_bp":10000}),
    )
    .unwrap();
    let snapshot = render(&mut editor, live);
    assert_eq!(
        snapshot["visualizations"]["battery-charging"]["active"],
        true
    );
    assert_eq!(snapshot["visualizations"]["battery-low"]["active"], false);
    assert_eq!(editor.draft.doc, doc);
    for layer in &doc.layers {
        edit(
            &mut editor,
            json!({"kind":"layer","id":layer.id,"change":{"kind":"enable","enabled":false}}),
        )
        .unwrap();
    }
    assert!(edit(&mut editor, json!({"kind":"delete-signal","id":"charging"})).is_err());
    assert_eq!(
        editor.draft.doc.layers[0].show_when,
        doc.layers[0].show_when
    );
    assert_eq!(editor.draft.doc.schema_version, 9);
    let disabled = frame(&mut editor, 255);
    assert!(
        disabled["visualizations"]["battery-low"]
            .get("show_when")
            .is_none()
    );
}

#[test]
fn condition_only_field_retains_cache_health_and_requires_unit_review() {
    let mut doc: SetupDocument =
        serde_json::from_str(include_str!("../../../../examples/cpu-meter.json")).unwrap();
    let weather: SetupDocument =
        serde_json::from_str(include_str!("../../../../examples/temperature-wash.json")).unwrap();
    doc.field_signals = weather.field_signals;
    doc.layers[0].show_when = Some(
        serde_json::from_value(json!({"match":"any","conditions":[
            {"signal_id":"temperature","op":"lt","value_milli":-1000}
        ]}))
        .unwrap(),
    );
    doc.schema_version = doc.minimum_schema_version();
    let mut editor = Editor::new().unwrap();
    editor.draft.doc = doc.clone();
    editor.install(compile(&doc, &editor.info).unwrap());
    // Update an imported one-row Any rule through the desktop edit path.
    let change = |value| {
        json!({"kind":"layer","id":"meter","change":{
            "kind":"set-conditions","group":{"match":"any","conditions":[{"signal_id":"temperature","op":"lt","value_milli":value}]}
        }})
    };
    edit(&mut editor, change(-1250)).unwrap();
    assert_ne!(editor.draft.doc.layers, doc.layers);
    edit(&mut editor, change(-1000)).unwrap();
    assert_eq!(editor.draft.doc, doc);
    let token = "api:engine:local-weather-id:local-temperature-id:2:1";
    for (health, value) in [("warming", None), ("ready", Some(-2000)), ("stale", None)] {
        let batch = serde_json::from_value(json!({"generation":"engine","samples":{},"fields":[{
            "key":{"connection_id":"local-weather-id","field_id":"local-temperature-id"},
            "revision":"2","sequence":"1","age_ms":1,"max_age_ms":60000,
            "health":health,"value_milli":value,"reason":null
        }]}))
        .unwrap();
        editor.cache(&batch);
        let snapshot = json!(
            editor
                .frame(
                    editor.draft.view().generation,
                    Values {
                        cpu: Some(5000),
                        fields: vec![token.to_owned()],
                        ..Default::default()
                    },
                    255
                )
                .unwrap()
        );
        let meter = &snapshot["visualizations"]["meter"];
        assert_eq!(meter["show_when"]["rows"][0]["health"], health);
        assert_eq!(meter["active"], health == "ready");
    }
    let mut update = json!({"kind":"update-field","id":"temperature",
        "settings":{"name":"Temperature","unit":"°F","min_milli":-10000,"max_milli":35000}});
    assert!(edit(&mut editor, update.clone()).is_err());
    assert_eq!(editor.draft.doc, doc);
    update["policy"] = json!("keep");
    edit(&mut editor, update).unwrap();
    assert_eq!(editor.draft.doc.layers, doc.layers);
    assert_eq!(editor.draft.doc.field_signals[0].unit, "°F");
}

#[test]
fn charging_only_pulse_is_one_edit_and_reopens_with_live_inputs() {
    let original: SetupDocument =
        serde_json::from_str(include_str!("../../../../examples/battery-pulse.json")).unwrap();
    let mut editor = Editor::new().unwrap();
    editor.draft.doc = original.clone();
    editor.install(compile(&original, &editor.info).unwrap());
    let set = json!({"kind":"layer","id":"battery-arrows","change":{
        "kind":"set-conditions","group":{"match":"all","conditions":[{"signal_id":"charging","op":"is-on"}]},
        "create":[{"id":"charging","name":"Charging","metric":"battery.charging"}]
    }});
    let initial = editor.draft.view().generation;
    let view = edit(&mut editor, set.clone()).unwrap();
    assert_eq!(view["schema_version"], 9);
    assert_eq!(view["signals"].as_array().unwrap().len(), 2);
    assert_eq!(view["layers"][0]["visualization"]["signal"], "charge");
    assert_eq!(
        view["layers"][0]["show_when"]["conditions"][0],
        set["change"]["group"]["conditions"][0]
    );
    let clear = json!({"kind":"layer","id":"battery-arrows","change":{"kind":"clear-condition"}});
    assert!(
        editor
            .edit(
                &initial,
                serde_json::from_value(clear.clone()).unwrap(),
                None
            )
            .is_err()
    );
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(editor.draft.doc, original);

    edit(&mut editor, set).unwrap();
    let changed = editor.draft.doc.clone();
    edit(&mut editor, clear).unwrap();
    assert_eq!(editor.draft.doc.schema_version, 8);
    assert_eq!(editor.draft.doc.signals.len(), 2);
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(editor.draft.doc, changed);
    let origin: Origin = serde_json::from_value(json!({
        "generation":"test","id":"original","revision":"0","library_revision":"1"
    }))
    .unwrap();
    edit(
        &mut editor,
        json!({"kind":"simulate","id":"charging","value_bp":10000}),
    )
    .unwrap();
    let (_, copy) = editor
        .draft
        .prepare_save(&origin, Some("Charging only".into()))
        .unwrap();
    let stored = serde_json::to_string(&copy).unwrap();
    let selected: Origin = serde_json::from_value(json!({
        "generation":"test","id":copy.id,"revision":copy.revision.to_string(),"library_revision":"2"
    }))
    .unwrap();
    editor.draft.saved(selected.clone(), copy);
    assert!(editor.draft.resume_base(&selected).is_err());
    let restored: SetupDocument = serde_json::from_str(&stored).unwrap();
    editor.draft.replace(selected.clone(), restored.clone());
    editor.install(compile(&restored, &editor.info).unwrap());
    assert!(editor.draft.resume_base(&selected).is_ok());
    for (charging, active) in [
        (None, false),
        (Some(0), false),
        (Some(10000), true),
        (Some(0), false),
    ] {
        let frame = editor
            .frame(
                editor.draft.view().generation,
                Values {
                    level: Some(2200),
                    charging,
                    ..Default::default()
                },
                255,
            )
            .unwrap();
        assert_eq!(frame.visualizations["battery-arrows"].active, active);
        assert_eq!(
            frame.rgb.iter().filter(|rgb| **rgb != [0; 3]).count(),
            if active { 4 } else { 0 }
        );
    }
}

#[test]
fn condition_editor_rejects_invalid_changes_without_mutating_rules_or_history() {
    let original: SetupDocument =
        serde_json::from_str(include_str!("../../../../examples/battery-context.json")).unwrap();
    let mut editor = Editor::new().unwrap();
    editor.draft.doc = original.clone();
    editor.install(compile(&original, &editor.info).unwrap());
    let before = json!(editor.draft.view());
    let update = |id: &str, change: Value| json!({"kind":"layer","id":id,"change":change});
    let replace = json!({"kind":"set-conditions","group":{"match":"all","conditions":[{"signal_id":"charge","op":"gt","value_milli":0}]}});
    for request in [
        update(
            "battery-low",
            json!({"kind":"set-conditions","group":{"match":"all","conditions":[]}}),
        ),
        update(
            "battery-critical",
            json!({"kind":"set-conditions","group":{"match":"any","conditions":vec![json!({"signal_id":"charging","op":"is-on"});9]}}),
        ),
        update(
            "battery-charging",
            json!({"kind":"set-conditions","group":{"match":"all","conditions":[{"signal_id":"charging","op":"lt","value_milli":1}]}}),
        ),
        update(
            "battery-charging",
            json!({"kind":"set-conditions","group":{"match":"all","conditions":[{"signal_id":"missing","op":"is-on"}]}}),
        ),
        update(
            "battery-charging",
            json!({"kind":"set-conditions","group":{"match":"all","conditions":[{"signal_id":"bad","op":"is-on"}]},
            "create":[{"id":"bad","metric":"cpu.usage","name":"Bad"}]}),
        ),
        update(
            "battery-charging",
            json!({"kind":"set-conditions","group":{"match":"all","conditions":[{"signal_id":"charge","op":"gte","value_milli":1}]}}),
        ),
    ] {
        assert!(edit(&mut editor, request).is_err());
        assert_eq!(json!(editor.draft.view()), before);
        assert_eq!(editor.draft.doc, original);
    }
    edit(&mut editor, update("battery-charging", replace)).unwrap();
    assert_eq!(editor.draft.doc.layers[..2], original.layers[..2]);
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(editor.draft.doc, original);
}

#[test]
fn a_command_used_only_for_visibility_gates_a_scale_and_indicator() {
    let mut editor = Editor::new().unwrap();
    let wash = weather(&mut editor);
    let temperature = &wash["api_signals"][0]["id"];
    edit(
        &mut editor,
        json!({"kind":"add-threshold","signal":temperature,
        "target":{"kind":"selection","keys":["Escape"]}}),
    )
    .unwrap();
    let view = edit(
        &mut editor,
        json!({"kind":"create-command-field",
        "key":{"connection_id":"drive","field_id":"used"},
        "settings":{"name":"Disk","unit":"%","min_milli":0,"max_milli":100000},
        "destination":{"kind":"standalone"}}),
    )
    .unwrap();
    let id = &view["command_signals"][0]["id"];
    for layer in view["layers"].as_array().unwrap() {
        let updated = edit(&mut editor, json!({"kind":"layer","id":layer["id"],
            "change":{"kind":"set-conditions","group":{"match":"all","conditions":[{"signal_id":id,"op":"gte","value_milli":75000}]}}})).unwrap();
        assert_eq!(updated["schema_version"], 9);
    }
    assert!(edit(&mut editor, json!({"kind":"delete-signal","id":id})).is_err());
    for (value, verdict) in [
        (None, "unknown"),
        (Some(74999), "fail"),
        (Some(75000), "pass"),
    ] {
        if let Some(n) = value {
            edit(
                &mut editor,
                json!({"kind":"simulate-field","id":id,"value_milli":n}),
            )
            .unwrap();
        }
        let snapshot = frame(&mut editor, 255);
        let outputs = snapshot["visualizations"].as_object().unwrap();
        assert_eq!(outputs.len(), 2);
        for result in outputs.values() {
            assert_eq!(result["show_when"]["result"], verdict);
            assert_eq!(result["signal_id"], *temperature);
        }
    }
}

fn battery_frame(editor: &mut Editor, level: Option<u16>, charging: Option<u16>) -> Value {
    let frame = editor
        .frame(
            editor.draft.view().generation,
            Values {
                level,
                charging,
                steady_pulses: true,
                ..Default::default()
            },
            255,
        )
        .unwrap();
    json!(frame.rgb)
}

#[test]
fn manual_conditions_and_battery_starter_paint_identical_frames() {
    let mut starter = Editor::new().unwrap();
    let view = edit(
        &mut starter,
        json!({"kind":"battery-status","new_setup":true}),
    )
    .unwrap();
    assert_eq!(view["layers"][0]["name"], "Charging pulse");
    assert_eq!(view["schema_version"], 10);
    assert_eq!(view["layer_groups"][0]["kind"], "battery-status");
    assert_eq!(
        view["layer_groups"][0]["members"]["charging"],
        view["layers"][0]["id"]
    );
    assert_eq!(view["signals"].as_array().unwrap().len(), 2);

    let mut manual = Editor::new().unwrap();
    edit(&mut manual, json!({"kind":"new"})).unwrap();
    let arrows =
        json!({"kind":"selection","keys":["ArrowUp","ArrowLeft","ArrowDown","ArrowRight"]});
    let created = edit(
        &mut manual,
        json!({"kind":"create-signal","name":"Level","metric":"battery.level",
        "min_bp":0,"max_bp":10000,"destination":{"kind":"signal-pulse","target":arrows}}),
    )
    .unwrap();
    let level = &created["signals"][0]["id"];
    let pulse = &created["layers"][0]["id"];
    edit(&mut manual,json!({"kind":"layer","id":pulse,"change":{"kind":"set-pulse","pulse":{
        "color":[0,255,0],"period_at_min_ms":1500,"period_at_max_ms":6000,"low_brightness":38,"high_brightness":255
    }}})).unwrap();
    edit(
        &mut manual,
        json!({"kind":"layer","id":pulse,"change":{"kind":"set-conditions",
        "create":[{"metric":"battery.charging","name":"Plug","id":"plug"}],
        "group":{"match":"all","conditions":[{"signal_id":"plug","op":"is-on"}]}}}),
    )
    .unwrap();
    // Color scales are inserted at the bottom. Create the low warning last.
    for (top, color) in [(15000, [255, 35, 35]), (30000, [255, 170, 0])] {
        let view = edit(
            &mut manual,
            json!({"kind":"add-scale","target":arrows,"signal":level,"stops":[
                {"value_milli":0,"color":color},{"value_milli":100000,"color":color}
            ]}),
        )
        .unwrap();
        let id = &view["layers"].as_array().unwrap().last().unwrap()["id"];
        let mut rows = vec![json!({"signal_id":"plug","op":"is-off"})];
        if top == 30000 {
            rows.push(json!({"signal_id":level,"op":"gte","value_milli":15000}));
        }
        rows.push(json!({"signal_id":level,"op":"lt","value_milli":top}));
        edit(
            &mut manual,
            json!({"kind":"layer","id":id,"change":{"kind":"set-conditions",
            "group":{"match":"all","conditions":rows}}}),
        )
        .unwrap();
    }
    for level in [
        None,
        Some(0),
        Some(1499),
        Some(1500),
        Some(2999),
        Some(3000),
        Some(10000),
    ] {
        for charging in [None, Some(0), Some(10000)] {
            let frame = battery_frame(&mut starter, level, charging);
            assert_eq!(frame, battery_frame(&mut manual, level, charging));
            let expected = match (level, charging) {
                (Some(_), Some(10000)) => Some([0, 255, 0]),
                (Some(0..=1499), Some(0)) => Some([255, 35, 35]),
                (Some(1500..=2999), Some(0)) => Some([255, 170, 0]),
                _ => None,
            };
            let lit: Vec<_> = frame
                .as_array()
                .unwrap()
                .iter()
                .filter(|v| **v != json!([0, 0, 0]))
                .collect();
            assert_eq!(lit.len(), if expected.is_some() { 4 } else { 0 });
            if let Some(color) = expected {
                assert!(lit.iter().all(|v| **v == json!(color)));
            }
        }
    }
}

#[test]
fn battery_status_reuses_only_matching_inputs_and_undo_restores_the_overlay() {
    let mut editor = Editor::new().unwrap();
    weather(&mut editor);
    edit(
        &mut editor,
        json!({"kind":"create-signal","metric":"cpu.usage","name":"CPU",
        "min_bp":0,"max_bp":10000,"destination":{"kind":"meter","keys":["F1","F2"]}}),
    )
    .unwrap();
    let level = |name: &str, min, destination: Value| {
        json!({"kind":"create-signal","metric":"battery.level",
        "name":name,"min_bp":min,"max_bp":10000,"destination":destination})
    };
    let single = json!({"kind":"standalone"});
    edit(&mut editor, level("Battery level", 500, single.clone())).unwrap();
    let target =
        json!({"kind":"selection","keys":["ArrowDown","ArrowUp","ArrowLeft","ArrowRight"]});
    let v = edit(
        &mut editor,
        level(
            "Main battery",
            0,
            json!({"kind":"signal-pulse","target":target}),
        ),
    )
    .unwrap();
    let pulse = &v["layers"][0]["id"];
    let used = &v["layers"][0]["visualization"]["signal"];
    edit(&mut editor, level("Other", 0, single)).unwrap();
    let v = edit(
        &mut editor,
        json!({"kind":"simulate","id":used,"value_bp":2200}),
    )
    .unwrap();
    let doc = editor.draft.doc.clone();
    let add = json!({"kind":"battery-status","new_setup":false,"replace":pulse,"level":used});
    for request in [
        json!({"kind":"battery-status","new_setup":false}),
        json!({"kind":"battery-status","new_setup":false,"level":doc.signals[1].id}),
        json!({"kind":"battery-status","new_setup":false,"level":used,"replace":"scale-1"}),
        json!({"kind":"battery-status","new_setup":false,"level":used,"charging":"bad","replace":pulse}),
    ] {
        assert!(edit(&mut editor, request).is_err());
        assert_eq!(json!(editor.draft.view()), v);
    }
    let after = edit(&mut editor, add).unwrap();
    assert_eq!(after["overrides"], v["overrides"]);
    assert_eq!(editor.draft.doc.layers[..2], doc.layers[..2]);
    assert_eq!(editor.draft.doc.signals[..doc.signals.len()], doc.signals);
    assert_eq!(editor.draft.doc.signals.len(), doc.signals.len() + 1);
    assert_eq!(editor.draft.doc.layers.len(), 5);
    for l in &editor.draft.doc.layers[2..] {
        assert_eq!(l.renderer.signal_id(), used.as_str());
    }
    let restored = edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(editor.draft.doc, doc);
    assert_eq!(restored["overrides"], v["overrides"]);
}

#[test]
fn starter_limits_reject_the_whole_edit_before_history_changes() {
    let original: SetupDocument =
        serde_json::from_str(include_str!("../../../../examples/cpu-meter.json")).unwrap();
    for (signals, layers) in [(15, 1), (1, 62)] {
        let mut doc = original.clone();
        for index in 1..signals {
            let mut s = doc.signals[0].clone();
            s.id = format!("signal-{index}");
            s.name = format!("CPU {index}");
            doc.signals.push(s);
        }
        for index in 1..layers {
            let mut l = doc.layers[0].clone();
            l.id = format!("layer-{index}");
            doc.layers.push(l);
        }
        let mut editor = Editor::new().unwrap();
        editor.install(compile(&doc, &editor.info).unwrap());
        editor.draft.doc = doc.clone();
        let before = json!(editor.draft.view());
        assert!(
            edit(
                &mut editor,
                json!({"kind":"battery-status","new_setup":false})
            )
            .is_err()
        );
        assert_eq!(editor.draft.doc, doc);
        assert_eq!(json!(editor.draft.view()), before);
    }
}

#[test]
fn editing_any_with_two_new_inputs_is_atomic_and_clear_keeps_the_signals() {
    let mut editor = Editor::new().unwrap();
    let view = weather(&mut editor);
    let original = editor.draft.doc.clone();
    let change = |value: Value| json!({"kind":"layer","id":view["layers"][0]["id"],"change":value});
    let request = change(
        json!({"kind":"set-conditions","group":{"match":"any","conditions":[
        {"signal_id":"level","op":"lt","value_milli":15000},{"signal_id":"power","op":"is-on"}
    ]},"create":[{"id":"power","name":"Charging","metric":"battery.charging"},
                {"id":"level","name":"Level","metric":"battery.level"}]}),
    );
    let mut invalid = request.clone();
    invalid["change"]["group"]["conditions"][1]["signal_id"] = json!("invalid");
    assert!(edit(&mut editor, invalid).is_err());
    assert_eq!(editor.draft.doc, original);
    let after = edit(&mut editor, request.clone()).unwrap();
    assert_eq!(after["layers"][0]["show_when"], request["change"]["group"]);
    assert_eq!(after["signals"].as_array().unwrap().len(), 2);
    for (level, charging, visible) in [
        (Some(2000), Some(0), false),
        (Some(1499), None, true),
        (None, Some(10000), true),
        (None, Some(0), false),
    ] {
        let rgb = battery_frame(&mut editor, level, charging);
        assert_eq!(rgb[0] != json!([0, 0, 0]), visible);
    }
    let clear = edit(&mut editor, change(json!({"kind":"clear-condition"}))).unwrap();
    assert_eq!(clear["signals"], after["signals"]);
    assert!(clear["layers"][0].get("show_when").is_none());
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(editor.draft.doc, original);
}

#[test]
fn battery_batch_is_private_atomic_and_missing_overrides_real_zero() {
    let doc: SetupDocument =
        serde_json::from_str(include_str!("../../../../examples/battery-context.json")).unwrap();
    let origin: Origin = serde_json::from_value(json!({
        "generation":"test","id":doc.id,"revision":doc.revision.to_string(),"library_revision":"2"
    }))
    .unwrap();
    let mut editor = Editor::new().unwrap();
    editor.draft.replace(origin.clone(), doc.clone());
    editor.install(compile(&doc, &editor.info).unwrap());
    let original = json!(editor.draft.view());
    let state = |level: Value, charging: Value| {
        json!({"kind":"simulate-batch","inputs":[
            {"id":"charge","value":level},{"id":"charging","value":charging}
        ]})
    };
    let bp = |value| json!({"kind":"system","value_bp":value});
    let missing = json!({"kind":"unavailable"});
    let render = |editor: &mut Editor| {
        json!(
            editor
                .frame(
                    editor.draft.view().generation,
                    Values {
                        level: Some(0),
                        charging: Some(0),
                        steady_pulses: true,
                        ..Default::default()
                    },
                    255
                )
                .unwrap()
        )
    };
    let stale = editor.draft.view().generation;
    let off = edit(&mut editor, state(bp(1000), bp(0))).unwrap();
    assert_eq!(
        off["generation"],
        (stale.parse::<u64>().unwrap() + 1).to_string()
    );
    assert_eq!(off["overrides"], json!({"charge":1000,"charging":0}));
    assert_eq!(
        render(&mut editor)["visualizations"]["battery-critical"]["active"],
        true
    );
    for invalid in [
        state(bp(0), bp(1)),
        state(bp(10001), bp(0)),
        state(bp(0), json!({"kind":"field","value_milli":1})),
        state(bp(0), json!({"kind":"unavailable","value_bp":0})),
        json!({"kind":"simulate-batch","inputs":[]}),
        json!({"kind":"simulate-batch","inputs":[{"id":"charge","value":missing},{"id":"charge","value":bp(0)}]}),
        json!({"kind":"simulate-batch","inputs":[{"id":"charge","value":missing},{"id":"gone","value":missing}]}),
    ] {
        assert!(edit(&mut editor, invalid).is_err());
        assert_eq!(json!(editor.draft.view()), off);
    }
    let before = editor.draft.view().generation;
    edit(&mut editor, state(bp(1000), bp(10000))).unwrap();
    assert!(editor.frame(before, Values::default(), 255).is_err());
    let charging = render(&mut editor);
    assert_eq!(
        charging["visualizations"]["battery-charging"]["active"],
        true
    );
    assert_eq!(
        charging["visualizations"]["battery-critical"]["active"],
        false
    );
    let absent = edit(&mut editor, state(missing.clone(), missing)).unwrap();
    assert_eq!(absent["overrides"], json!({"charge":null,"charging":null}));
    let frame = render(&mut editor);
    for id in ["battery-charging", "battery-critical", "battery-low"] {
        let layer = &frame["visualizations"][id];
        assert_eq!(layer["active"], false);
        assert_eq!(layer["health"], "unavailable");
        assert_eq!(layer["show_when"]["result"], "unknown");
        for row in layer["show_when"]["rows"].as_array().unwrap() {
            assert_eq!(row["health"], "unavailable");
            assert_eq!(row["result"], "unknown");
            assert!(row["value_milli"].is_null());
        }
    }
    assert_eq!(absent["dirty"], original["dirty"]);
    assert_eq!(absent["undo"], original["undo"]);
    assert!(editor.draft.resume_base(&origin).is_err());
    let (_, copy) = editor
        .draft
        .prepare_save(&origin, Some("Test copy".into()))
        .unwrap();
    assert_eq!(copy.layers, doc.layers);
    assert_eq!(copy.signals, doc.signals);
    assert_eq!(editor.draft.doc, doc);
    edit(&mut editor, json!({"kind":"all-live"})).unwrap();
    assert!(editor.draft.resume_base(&origin).is_ok());
    let live = render(&mut editor);
    assert_eq!(live["visualizations"]["battery-critical"]["active"], true);
    assert_eq!(
        live["visualizations"]["battery-low"]["show_when"]["rows"][1]["value_milli"],
        0
    );
}

#[test]
fn simulation_batch_distinguishes_aliases_and_preserves_unrelated_overrides() {
    let mut editor = Editor::new().unwrap();
    let view = weather(&mut editor);
    let field = &view["api_signals"][0]["id"];
    let mut ids = vec![];
    for name in ["Primary", "Other"] {
        let view=edit(&mut editor,json!({"kind":"create-signal","metric":"battery.level","name":name,
            "min_bp":0,"max_bp":10000,"destination":{"kind":"meter","keys":[name.chars().next().unwrap().to_string()]}})).unwrap();
        ids.push(view["layers"][0]["visualization"]["signal"].clone());
    }
    let initial = json!(editor.draft.view());
    let batch = |system: Value, field_value: Value| {
        json!({"kind":"simulate-batch","inputs":[
            {"id":ids[0],"value":system},{"id":field,"value":field_value}
        ]})
    };
    let unavailable = json!({"kind":"unavailable"});
    assert!(
        edit(
            &mut editor,
            batch(unavailable.clone(), json!({"kind":"system","value_bp":1}))
        )
        .is_err()
    );
    assert_eq!(json!(editor.draft.view()), initial);
    let v = edit(
        &mut editor,
        batch(
            unavailable.clone(),
            json!({"kind":"field","value_milli":-1250}),
        ),
    )
    .unwrap();
    assert_eq!(v["overrides"][field.as_str().unwrap()], -1250);
    assert!(editor.draft.sample(ids[1].as_str().unwrap()).is_none());
    let live = json!({"kind":"live"});
    edit(&mut editor, batch(live, unavailable)).unwrap();
    assert!(editor.draft.sample(ids[0].as_str().unwrap()).is_none());
    assert_eq!(
        frame(&mut editor, 255)["visualizations"]["scale-1"]["health"],
        "unavailable"
    );
    edit(&mut editor, json!({"kind":"all-live"})).unwrap();
    assert!(editor.draft.live());
}

#[test]
fn grouped_v10_draft_preserves_metadata_and_rejects_partial_target_edits() {
    let doc: SetupDocument = serde_json::from_str(include_str!(
        "../../../../docs/phase-12/battery-status.v10.json"
    ))
    .unwrap();
    let origin: Origin = serde_json::from_value(json!({
        "generation":"test","id":doc.id,"revision":doc.revision.to_string(),"library_revision":"2"
    }))
    .unwrap();
    let mut editor = Editor::new().unwrap();
    editor.draft.replace(origin.clone(), doc.clone());
    editor.install(compile(&doc, &editor.info).unwrap());
    let before = json!(editor.draft.view());
    let original = battery_frame(&mut editor, Some(2200), Some(0));
    let change = |change: Value| json!({"kind":"layer","id":"battery-low","change":change});
    let result = edit(
        &mut editor,
        change(json!({"kind":"set-target","target":{"kind":"selection","keys":["LightBar"]}})),
    );
    assert!(result.unwrap_err().contains("shared target"));
    assert_eq!(json!(editor.draft.view()), before);
    assert_eq!(battery_frame(&mut editor, Some(2200), Some(0)), original);
    let view = edit(
        &mut editor,
        change(json!({"kind":"name","name":"Travel warning"})),
    )
    .unwrap();
    assert_eq!(view["schema_version"], 10);
    let (_, saved) = editor
        .draft
        .prepare_save(&origin, Some("Travel".into()))
        .unwrap();
    assert_ne!(saved.id, doc.id);
    assert_eq!(saved.layer_groups, doc.layer_groups);
    assert_eq!(saved.layers[0].name, "Travel warning");
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(editor.draft.doc, doc);
}

#[test]
fn custom_group_edits_are_atomic_and_undo_restores_flat_v9() {
    let mut editor = Editor::new().unwrap();
    edit(
        &mut editor,
        json!({"kind":"battery-status","new_setup":true}),
    )
    .unwrap();
    let flat = edit(
        &mut editor,
        json!({"kind":"group","id":"group-1","change":{"kind":"ungroup"}}),
    )
    .unwrap();
    let members = flat["layers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["id"].clone())
        .collect::<Vec<_>>();
    let create = |ids: Value| json!({"kind":"create-group","members":ids,"name":"Warnings"});
    for ids in [
        json!([members[0], members[2]]),
        json!([members[0], members[0]]),
        json!([]),
    ] {
        assert!(edit(&mut editor, create(ids)).is_err());
        assert_eq!(json!(editor.draft.view()), flat);
    }
    let start = editor.start;
    let grouped = edit(&mut editor, create(json!(members))).unwrap();
    let group = |change: Value| json!({"kind":"group","id":grouped["layer_groups"][0]["id"],"change":change});
    let layer = |i: usize, change: Value| json!({"kind":"layer","id":members[i],"change":change});
    let undo = json!({"kind":"undo"});
    assert_eq!(grouped["schema_version"], 10);
    assert_eq!(grouped["layers"], flat["layers"]);
    assert_eq!(editor.start, start);
    assert!(edit(&mut editor, create(json!(members))).is_err());
    let rename = group(json!({"kind":"name","name":"Charge"}));
    let renamed = edit(&mut editor, rename.clone()).unwrap();
    assert_eq!(editor.start, start);
    assert!(
        editor
            .edit(
                grouped["generation"].as_str().unwrap(),
                serde_json::from_value(rename).unwrap(),
                None
            )
            .is_err()
    );
    let target =
        |keys: Value| group(json!({"kind":"set-target","target":{"kind":"selection","keys":keys}}));
    for keys in [json!([]), json!(["F1", "f1"]), json!(["NoSuchKey"])] {
        assert!(edit(&mut editor, target(keys)).is_err());
        assert_eq!(json!(editor.draft.view()), renamed);
    }
    let partial = edit(&mut editor, target(json!(["LightBar1", "LightBar7"]))).unwrap();
    assert!(
        partial["layers"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["target"]["keys"] == json!(["LightBar1", "LightBar7"]))
    );
    edit(&mut editor, undo.clone()).unwrap();
    let changed = edit(&mut editor, target(json!(["LightBar"]))).unwrap();
    assert!(
        changed["layers"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["target"]["keys"] == json!(["LightBar"]))
    );
    let restored = edit(&mut editor, undo.clone()).unwrap();
    assert_eq!(restored["layers"], flat["layers"]);
    let mixed = edit(
        &mut editor,
        layer(0, json!({"kind":"enable","enabled":false})),
    )
    .unwrap();
    let disabled = edit(&mut editor, group(json!({"kind":"enable","enabled":false}))).unwrap();
    assert!(
        disabled["layers"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["enabled"] == false)
    );
    assert_eq!(
        edit(&mut editor, undo.clone()).unwrap()["layers"],
        mixed["layers"]
    );
    edit(&mut editor, undo.clone()).unwrap();
    let ungrouped = edit(&mut editor, group(json!({"kind":"ungroup"}))).unwrap();
    assert_eq!(ungrouped["schema_version"], 9);
    assert_eq!(ungrouped["layers"], flat["layers"]);
    edit(&mut editor, undo).unwrap();
    edit(&mut editor, layer(1, json!({"kind":"remove"}))).unwrap();
    let last = edit(&mut editor, layer(0, json!({"kind":"remove"}))).unwrap();
    assert_eq!(last["layer_groups"], json!([]));
    assert_eq!(last["signals"], flat["signals"]);
    assert_eq!(last["layers"], json!([flat["layers"][2]]));
}

#[test]
fn dashboard_group_requires_keys_and_restores_mixed_targets() {
    let mut editor = Editor::new().unwrap();
    let flat = edit(&mut editor, json!({"kind":"dashboard"})).unwrap();
    let ids: Vec<_> = flat["layers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["id"].clone())
        .collect();
    let grouped = edit(
        &mut editor,
        json!({"kind":"create-group","name":"Meters","members":ids}),
    )
    .unwrap();
    let target = |target: Value| json!({"kind":"group","id":grouped["layer_groups"][0]["id"],"change":{"kind":"set-target","target":target}});
    assert!(edit(&mut editor, target(json!({"kind":"whole"}))).is_err());
    assert_eq!(json!(editor.draft.view()), grouped);
    let keys = json!({"kind":"selection","keys":["F3","F1","F2"]});
    let view = edit(&mut editor, target(keys.clone())).unwrap();
    assert!(
        view["layers"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["target"] == keys)
    );
    assert_eq!(
        edit(&mut editor, json!({"kind":"undo"})).unwrap()["layers"],
        flat["layers"]
    );
}

#[test]
fn light_bar_dashboard_is_editable_and_isolates_independent_readings() {
    let mut editor = Editor::new().unwrap();
    let old = editor.draft.doc.clone();
    let view = edit(&mut editor, json!({"kind":"light-bar-dashboard"})).unwrap();
    assert_eq!(view["name"], "Light bar dashboard");
    assert_eq!(view["layers"].as_array().unwrap().len(), 4);
    let doc = &editor.draft.doc;
    assert_eq!(
        SetupDocument::from_toml(&doc.to_toml().unwrap()).unwrap(),
        *doc
    );
    let mut sample = |cpu, charging| {
        editor
            .frame(
                editor.draft.view().generation,
                Values {
                    cpu: Some(cpu),
                    memory: Some(5000),
                    charging,
                    ..Default::default()
                },
                255,
            )
            .unwrap()
    };
    let low = sample(2500, None);
    assert_eq!(low.rgb, vec![[0; 3]; 86]);
    let colors = low.light_bar_leds.unwrap();
    assert_eq!(colors[0], [45, 212, 191]);
    assert_eq!(colors[1..4], [[0; 3]; 3]);
    assert_eq!(colors[4], [56, 189, 248]);
    assert_ne!(colors[5], [0; 3]);
    assert_eq!(colors[6..], [[0; 3]; 4]);
    let high = sample(8500, Some(10000)).light_bar_leds.unwrap();
    assert_eq!(high[4..8], colors[4..8]);
    assert_eq!(high[8], [52, 211, 106]);
    assert_eq!(high[9], [255, 65, 80]);
    let id = &view["layers"][0]["id"];
    let target = |keys| json!({"kind":"layer","id":id,"change":{"kind":"set-target","target":{"kind":"selection","keys":keys}}});
    for bad in [
        "LightBar0",
        "LightBar01",
        "LightBar11",
        "LightBar+1",
        "LightBar 1",
    ] {
        assert!(edit(&mut editor, target(json!([bad]))).is_err());
    }
    assert!(edit(&mut editor, target(json!(["LightBar", "LightBar2"]))).is_err());
    edit(
        &mut editor,
        target(json!(["LightBar10", "lightbar2", "LightBar1"])),
    )
    .unwrap();
    let pixels = editor
        .frame(
            editor.draft.view().generation,
            Values {
                cpu: Some(6700),
                ..Default::default()
            },
            255,
        )
        .unwrap()
        .light_bar_leds
        .unwrap();
    assert_eq!(pixels[0], [45, 212, 191]);
    assert_ne!(pixels[1], [0; 3]);
    assert_eq!(pixels[9], [0; 3]);
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(editor.draft.doc, old);
}

#[test]
fn individual_solids_overlay_whole_bar_and_release_on_undo() {
    let mut editor = Editor::new().unwrap();
    edit(
        &mut editor,
        json!({"kind":"add-solid","keys":["LightBar"],"color":[10,20,30]}),
    )
    .unwrap();
    let view = edit(
        &mut editor,
        json!({"kind":"add-solid","keys":["LightBar3","LightBar10"],"color":[90,80,70]}),
    )
    .unwrap();
    assert_eq!(view["layers"][0]["solid"], json!([90, 80, 70]));
    let mut expected = [[10, 20, 30]; 10];
    expected[2] = [90, 80, 70];
    expected[9] = [90, 80, 70];
    assert_eq!(frame(&mut editor, 255)["light_bar_leds"], json!(expected));
    edit(&mut editor,json!({"kind":"layer","id":view["layers"][0]["id"],"change":{"kind":"set-solid","color":[0,0,0]}})).unwrap();
    assert_eq!(
        frame(&mut editor, 255)["light_bar_leds"][9],
        json!([0, 0, 0])
    );
    for _ in 0..3 {
        edit(&mut editor, json!({"kind":"undo"})).unwrap();
    }
    assert!(frame(&mut editor, 255)["light_bar_leds"].is_null());
}

#[test]
fn whole_bar_meter_has_ten_steps_and_releases_only_when_inactive() {
    let mut editor = Editor::new().unwrap();
    edit(
        &mut editor,
        json!({"kind":"create-signal","name":"CPU","metric":"cpu.usage",
        "min_bp":0,"max_bp":10000,"destination":{"kind":"meter","keys":["LightBar"]}}),
    )
    .unwrap();
    for n in 0..=10 {
        let frame = editor
            .frame(
                editor.draft.view().generation,
                Values {
                    cpu: Some(n * 1000),
                    ..Default::default()
                },
                255,
            )
            .unwrap();
        let pixels = frame.light_bar_leds.unwrap();
        assert_eq!(
            pixels.iter().take_while(|c| **c != [0; 3]).count(),
            usize::from(n)
        );
        assert!(pixels[usize::from(n)..].iter().all(|c| *c == [0; 3]));
    }
    assert!(frame(&mut editor, 255)["light_bar_leds"].is_null());
}
