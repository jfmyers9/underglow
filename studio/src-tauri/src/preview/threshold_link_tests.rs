use super::{scale_tests::edit, *};
use serde_json::{Value, json};

fn editor_with(doc: SetupDocument) -> Editor {
    let mut editor = Editor::new().unwrap();
    editor.install(compile(&doc, &editor.info).unwrap());
    editor.draft.doc = doc;
    editor
}

fn custom() -> Editor {
    let mut editor = editor_with(
        serde_json::from_str(include_str!("../../../../examples/battery-context.json")).unwrap(),
    );
    edit(&mut editor,json!({"kind":"create-group","members":["battery-low","battery-critical"],"name":"Warnings"})).unwrap();
    editor
}

fn group(change: Value) -> Value {
    json!({"kind":"group","id":"group-1","change":change})
}

fn link() -> Value {
    group(
        json!({"kind":"link-thresholds","name":"Critical below","signal_id":"charge","comparisons":[
            {"layer_id":"battery-low","op":"gte"},{"layer_id":"battery-critical","op":"lt"}
        ]}),
    )
}

fn update(n: i64) -> Value {
    group(
        json!({"kind":"update-threshold","parameter_id":"threshold-1","name":"Critical","value_milli":n}),
    )
}

fn reject(editor: &mut Editor, request: Value) {
    let before = json!(editor.draft.view());
    let doc = editor.draft.doc.clone();
    assert!(edit(editor, request.clone()).is_err(), "{request}");
    assert_eq!(json!(editor.draft.view()), before);
    assert_eq!(editor.draft.doc, doc);
}

#[test]
fn shared_cutoff_is_one_history_entry_preserves_simulation_and_survives_reordering() {
    let mut editor = custom();
    edit(
        &mut editor,
        json!({"kind":"simulate","id":"charge","value_bp":1750}),
    )
    .unwrap();
    let before = editor.draft.doc.clone();
    let linked = edit(&mut editor, link()).unwrap();
    assert_eq!(before.layers, editor.draft.doc.layers);
    reject(&mut editor, link());
    let mut rule = linked["layers"][2]["show_when"].clone();
    rule["conditions"].as_array_mut().unwrap().reverse();
    let set = |rule: &Value| json!({"kind":"layer","id":"battery-low","change":{"kind":"set-conditions","group":rule}});
    edit(&mut editor, set(&rule)).unwrap();
    assert!(
        editor
            .edit(
                linked["generation"].as_str().unwrap(),
                serde_json::from_value(update(20000)).unwrap(),
                None
            )
            .is_err()
    );
    let original = editor.draft.doc.clone();
    for n in [-1, 100010, 20001] {
        reject(&mut editor, update(n));
    }
    let changed = edit(&mut editor, update(20000)).unwrap();
    assert_eq!(changed["overrides"], linked["overrides"]);
    let layers = &changed["layers"];
    assert_eq!(
        layers[1]["show_when"]["conditions"][1]["value_milli"],
        20000
    );
    assert_eq!(
        layers[2]["show_when"]["conditions"][1]["value_milli"],
        20000
    );
    assert_eq!(
        layers[2]["show_when"]["conditions"][0]["value_milli"],
        30000
    );
    let persisted: SetupDocument = serde_json::from_value(json!(editor.draft.doc)).unwrap();
    assert_eq!(persisted, editor.draft.doc);
    let mut reopened = editor_with(persisted.clone());
    edit(
        &mut reopened,
        group(json!({"kind":"unlink-threshold","parameter_id":"threshold-1"})),
    )
    .unwrap();
    assert_eq!(reopened.draft.doc.layers, persisted.layers);
    edit(&mut reopened, json!({"kind":"undo"})).unwrap();
    assert_eq!(reopened.draft.doc, persisted);
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(editor.draft.doc, original);
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(editor.draft.doc, before);
}

#[test]
fn reject_ambiguous_outside_boolean_and_unequal_links_until_reviewed() {
    let mut editor = custom();
    for (signal, layer, op) in [
        ("charge", "battery-low", "gte"),
        ("charge", "battery-charging", "lt"),
        ("charge", "battery-critical", "gt"),
        ("charging", "battery-critical", "is-off"),
    ] {
        let mut bad = link();
        bad["change"]["signal_id"] = json!(signal);
        bad["change"]["comparisons"][1] = json!({"layer_id":layer,"op":op});
        if signal == "charging" {
            bad["change"]["comparisons"][0]["op"] = json!("is-off");
        }
        reject(&mut editor, bad);
    }
    let mut rule = json!(editor.draft.doc.layers[0].show_when);
    let same = rule["conditions"][1].clone();
    rule["conditions"].as_array_mut().unwrap().push(same);
    edit(
        &mut editor,
        json!({"kind":"layer","id":"battery-low","change":{"kind":"set-conditions","group":rule}}),
    )
    .unwrap();
    reject(&mut editor, link());
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    let mut unequal = link();
    unequal["change"]["comparisons"][0]["op"] = json!("lt");
    reject(&mut editor, unequal.clone());
    unequal["change"]["value_milli"] = json!(21000);
    let changed = edit(&mut editor, unequal).unwrap();
    assert_eq!(
        changed["layers"][1]["show_when"]["conditions"][1]["value_milli"],
        21000
    );
    assert_eq!(
        changed["layers"][2]["show_when"]["conditions"][2]["value_milli"],
        21000
    );
}

#[test]
fn explicit_conflict_resolution_detaches_only_affected_controls_in_one_edit() {
    let mut editor = custom();
    edit(&mut editor, link()).unwrap();
    let original = editor.draft.doc.clone();
    for change in [json!({"kind":"clear-condition"}), json!({"kind":"remove"})] {
        reject(
            &mut editor,
            json!({"kind":"layer","id":"battery-low","change":change}),
        );
        let mut request = json!({"kind":"resolve-layer","id":"battery-low","group_id":"group-1",
            "unlink":["wrong"],"convert_battery":false,"change":change});
        reject(&mut editor, request.clone());
        request["unlink"] = json!(["threshold-1"]);
        let view = edit(&mut editor, request).unwrap();
        assert!(view["layer_groups"][0]["parameters"].is_null());
        assert_eq!(
            original.layers[1],
            editor.draft.doc.layers[usize::from(change["kind"] == "clear-condition")]
        );
        edit(&mut editor, json!({"kind":"undo"})).unwrap();
        assert_eq!(editor.draft.doc, original);
    }
}

#[test]
fn battery_pair_uses_validated_boundaries_and_conversion_is_reversible() {
    let doc: SetupDocument = serde_json::from_str(include_str!(
        "../../../../docs/phase-12/battery-status.v10.json"
    ))
    .unwrap();
    let mut editor = editor_with(doc.clone());
    let fixture: Value =
        serde_json::from_str(include_str!("../../../../docs/phase-12/battery-edits.json")).unwrap();
    for invalid in fixture["reject_edits"].as_array().unwrap() {
        let mut request = fixture["edit"].clone();
        request
            .as_object_mut()
            .unwrap()
            .extend(invalid.as_object().unwrap().clone());
        reject(&mut editor, request);
    }
    let view = edit(&mut editor, fixture["edit"].clone()).unwrap();
    assert_eq!(
        view["layers"][2]["show_when"]["conditions"][1]["value_milli"],
        20000
    );
    assert_eq!(
        view["layers"][1]["show_when"]["conditions"][1]["value_milli"],
        20000
    );
    assert_eq!(
        view["layers"][2]["show_when"]["conditions"][2]["value_milli"],
        35000
    );
    assert!(
        view["layers"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["target"]["keys"] == json!(["LightBar"]))
    );
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(doc, editor.draft.doc);
    let view = edit(
        &mut editor,
        json!({"kind":"resolve-layer","group_id":"battery-status","id":"battery-critical",
        "unlink":[],"convert_battery":true,"change":{"kind":"clear-condition"}}),
    )
    .unwrap();
    assert_eq!(view["layer_groups"][0]["kind"], "custom");
    assert!(editor.draft.doc.layers[1].show_when.is_none());
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(doc, editor.draft.doc);
}

#[test]
fn field_links_keep_signed_raw_thousandths_outside_the_display_range() {
    let mut editor = custom();
    let weather: SetupDocument =
        serde_json::from_str(include_str!("../../../../examples/temperature-wash.json")).unwrap();
    editor.draft.doc.field_signals = weather.field_signals;
    for (id, op) in [("battery-low", "gte"), ("battery-critical", "lt")] {
        edit(
            &mut editor,
            json!({"kind":"layer","id":id,"change":{"kind":"set-conditions","group":{"match":"all",
            "conditions":[{"signal_id":"temperature","op":op,"value_milli":-1000}]}}}),
        )
        .unwrap();
    }
    let mut request = link();
    request["change"]["signal_id"] = json!("temperature");
    edit(&mut editor, request).unwrap();
    reject(&mut editor, update(1_000_000_000_001));
    let view = edit(&mut editor, update(-51234)).unwrap();
    for i in [1, 2] {
        assert_eq!(
            view["layers"][i]["show_when"]["conditions"][0]["value_milli"],
            -51234
        );
    }
}

#[test]
fn changing_both_rows_on_one_layer_cannot_bypass_a_shared_control() {
    let mut editor = custom();
    let mut request = link();
    request["change"]["comparisons"][1]["layer_id"] = json!("battery-low");
    request["change"]["value_milli"] = json!(15000);
    edit(&mut editor, request).unwrap();
    let mut rule = json!(editor.draft.doc.layers[0].show_when);
    for index in [1, 2] {
        rule["conditions"][index]["value_milli"] = json!(17000);
    }
    reject(
        &mut editor,
        json!({"kind":"layer","id":"battery-low","change":{"kind":"set-conditions","group":rule}}),
    );
    edit(&mut editor, update(17000)).unwrap();
    assert_eq!(rule, json!(editor.draft.doc.layers[0].show_when));
}

#[test]
fn flat_battery_recognition_is_opt_in_atomic_and_rechecks_the_review() {
    let flat: SetupDocument =
        serde_json::from_str(include_str!("../../../../examples/battery-context.json")).unwrap();
    let mut editor = editor_with(flat.clone());
    let view = json!(editor.draft.view());
    assert_eq!(view["schema_version"], 9);
    assert_eq!(view["layer_groups"], json!([]));
    assert!(view["battery_candidates"][0]["problem"].is_null());
    let request = json!({"kind":"group-battery-status","name":"Alerts","members":view["battery_candidates"][0]["ids"]});
    let reviewed = view["generation"].as_str().unwrap();
    let mut rule = view["layers"][1]["show_when"].clone();
    rule["conditions"][1]["value_milli"] = json!(20000);
    let mismatch = edit(
        &mut editor,
        json!({"kind":"layer","id":"battery-critical",
        "change":{"kind":"set-conditions","group":rule}}),
    )
    .unwrap();
    assert!(
        mismatch["battery_candidates"][0]["problem"]
            .as_str()
            .unwrap()
            .contains("20%")
    );
    assert!(
        editor
            .edit(
                reviewed,
                serde_json::from_value(request.clone()).unwrap(),
                None
            )
            .is_err()
    );
    reject(&mut editor, request.clone());
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    let clock = editor.start;
    let grouped = edit(&mut editor, request.clone()).unwrap();
    assert_eq!(grouped["schema_version"], 10);
    assert_eq!(grouped["layer_groups"][0]["kind"], "battery-status");
    assert_eq!(grouped["layers"], view["layers"]);
    assert_eq!(editor.start, clock);
    reject(&mut editor, request);
    edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(editor.draft.doc, flat);
}

#[test]
fn repeated_starters_and_upgraded_custom_links_have_independent_controls() {
    let mut editor = Editor::new().unwrap();
    let add = |new_setup| json!({"kind":"battery-status","new_setup":new_setup});
    edit(&mut editor, add(true)).unwrap();
    let both = edit(&mut editor, add(false)).unwrap();
    assert_eq!(both["signals"].as_array().unwrap().len(), 2);
    let groups = &both["layer_groups"];
    assert_eq!(groups.as_array().unwrap().len(), 2);
    assert_ne!(groups[0]["id"], groups[1]["id"]);
    let edited=edit(&mut editor,json!({"kind":"edit-battery-status","id":groups[1]["id"],"critical_milli":20000,"warning_milli":35000})).unwrap();
    assert_eq!(
        edited["layers"][1]["show_when"]["conditions"][1]["value_milli"],
        20000
    );
    assert_eq!(
        edited["layers"][4]["show_when"]["conditions"][1]["value_milli"],
        15000
    );
    let id = groups[1]["id"].clone();
    edit(
        &mut editor,
        json!({"kind":"group","id":id,"change":{"kind":"ungroup"}}),
    )
    .unwrap();
    let ids: Vec<_> = editor.draft.doc.layers[3..]
        .iter()
        .map(|l| l.id.clone())
        .collect();
    let custom = edit(
        &mut editor,
        json!({"kind":"create-group","members":ids,"name":"Custom"}),
    )
    .unwrap();
    let id = &custom["layer_groups"][1]["id"];
    let linked=edit(&mut editor,json!({"kind":"group","id":id,"change":{"kind":"link-thresholds","name":"Red",
        "signal_id":custom["layers"][1]["visualization"]["signal"],"comparisons":[{"layer_id":ids[0],"op":"gte"},
        {"layer_id":ids[1],"op":"lt"}]}})).unwrap();
    let converted = edit(
        &mut editor,
        json!({"kind":"group-battery-status","members":ids,"custom_id":id,"name":"Custom"}),
    )
    .unwrap();
    assert_eq!(linked["layers"], converted["layers"]);
    assert_eq!(converted["layer_groups"][1]["kind"], "battery-status");
    let undone = edit(&mut editor, json!({"kind":"undo"})).unwrap();
    assert_eq!(undone["layer_groups"], linked["layer_groups"]);
}
