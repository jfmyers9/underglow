//! v10 groups describe existing layers. The renderer must see the same inputs and stack.
use serde_json::{Value, json};
use underglow::{
    layer_runtime::CompiledSetup,
    setup::{LAYER_GROUPS_SCHEMA_VERSION, SetupDocument},
};

const GROUPED: &str = include_str!("../docs/phase-12/battery-status.v10.json");
const FLAT: &str = include_str!("../examples/battery-context.json");

fn document() -> SetupDocument {
    serde_json::from_str(GROUPED).unwrap()
}

#[test]
fn grouped_and_flat_round_trip_without_changing_children() {
    let mut doc = document();
    let flat: SetupDocument = serde_json::from_str(FLAT).unwrap();
    doc.validate().unwrap();
    assert_eq!(doc.minimum_schema_version(), LAYER_GROUPS_SCHEMA_VERSION);
    let encoded = serde_json::to_string(&doc).unwrap();
    assert_eq!(
        serde_json::from_str::<SetupDocument>(&encoded).unwrap(),
        doc
    );
    assert_eq!(
        SetupDocument::from_toml(&doc.to_toml().unwrap()).unwrap(),
        doc
    );
    doc.layer_groups.clear();
    doc.schema_version = doc.minimum_schema_version();
    assert_eq!(doc, flat);
    assert!(
        serde_json::to_value(&doc)
            .unwrap()
            .get("layer_groups")
            .is_none()
    );
    assert!(!doc.to_toml().unwrap().contains("layer_groups"));
}

fn wire() -> Value {
    serde_json::from_str(GROUPED).unwrap()
}

fn valid(value: Value) -> SetupDocument {
    let doc: SetupDocument = serde_json::from_value(value).unwrap();
    doc.validate().unwrap();
    CompiledSetup::compile(&doc).unwrap();
    doc
}

fn reject(value: Value) {
    if let Ok(doc) = serde_json::from_value::<SetupDocument>(value) {
        assert!(doc.validate().is_err(), "unexpectedly accepted {doc:?}");
        assert!(CompiledSetup::compile(&doc).is_err());
    }
}

fn custom() -> Value {
    let mut v = wire();
    v["layer_groups"][0] = json!({
        "kind":"custom","id":"warnings","name":"Warnings",
        "members":["battery-low","battery-critical"],
        "parameters":[{"id":"cutoff","name":"Critical below","signal_id":"charge",
            "comparisons":[{"layer_id":"battery-low","op":"gte"},{"layer_id":"battery-critical","op":"lt"}]}]
    });
    v
}

#[test]
fn strict_group_wire_and_minimum_version() {
    for (key, value) in [
        ("schema_version", json!(9)),
        ("schema_version", json!(11)),
        ("layer_groups", json!(null)),
        ("layer_groups", json!([])),
        ("layer_groups", json!({})),
    ] {
        let mut doc = wire();
        doc[key] = value;
        reject(doc);
    }
    let mut doc = wire();
    doc.as_object_mut().unwrap().remove("layer_groups");
    reject(doc);
    for (key, value) in [
        ("name", json!(" ")),
        ("id", json!("bad id")),
        ("kind", json!("unknown")),
        ("parameters", json!([])),
        ("enabled", json!(true)),
    ] {
        let mut doc = wire();
        doc["layer_groups"][0][key] = value;
        reject(doc);
    }
    let mut doc = wire();
    doc["layer_groups"][0]["members"]["other"] = json!("battery-low");
    reject(doc);

    // No conditions or pulse are needed to reach v10.
    let mut doc = custom();
    doc["layer_groups"][0]
        .as_object_mut()
        .unwrap()
        .remove("parameters");
    doc["layers"].as_array_mut().unwrap().pop();
    for l in doc["layers"].as_array_mut().unwrap() {
        l.as_object_mut().unwrap().remove("show_when");
    }
    doc["groups"] = json!({"warnings":["ArrowUp"]});
    let mut doc = valid(doc);
    doc.layer_groups.clear();
    assert_eq!(doc.minimum_schema_version(), 6);
    assert_eq!(doc.groups["warnings"], ["ArrowUp"]);
}

#[test]
fn membership_requires_disjoint_adjacent_blocks_in_stack_order() {
    for ids in [
        json!([]),
        json!(["battery-low"]),
        json!(["battery-low", "battery-low"]),
        json!(["battery-critical", "battery-low"]),
        json!(["battery-low", "unknown"]),
        json!(["battery-low", "battery-charging"]),
        json!(["battery-low", "warnings"]),
    ] {
        let mut v = custom();
        v["layer_groups"][0]
            .as_object_mut()
            .unwrap()
            .remove("parameters");
        v["layer_groups"][0]["members"] = ids;
        reject(v);
    }
    let mut doc = custom();
    let mut last = doc["layers"][2].clone();
    last["id"] = json!("another");
    doc["layers"].as_array_mut().unwrap().push(last);
    doc["layer_groups"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"second","name":"Warnings","kind":"custom",
        "members":["battery-charging","another"]}));
    valid(doc.clone());
    let mut reordered = doc.clone();
    reordered["layer_groups"].as_array_mut().unwrap().reverse();
    reject(reordered);
    let mut duplicate = doc.clone();
    duplicate["layer_groups"][1]["id"] = json!("warnings");
    reject(duplicate);
    let mut overlap = doc.clone();
    overlap["layer_groups"][1]["members"] = json!(["battery-critical", "battery-charging"]);
    reject(overlap);
    doc["layers"][3]["renderer"] = json!({"kind":"solid","color":[0,0,0]});
    doc["layers"][3]
        .as_object_mut()
        .unwrap()
        .remove("show_when");
    reject(doc);
}

#[test]
fn custom_links_require_unique_equal_numeric_rows_on_members() {
    let mut v = custom();
    v["layers"][0]["show_when"]["conditions"]
        .as_array_mut()
        .unwrap()
        .reverse();
    let doc = valid(v.clone());
    assert_eq!(
        SetupDocument::from_toml(&doc.to_toml().unwrap()).unwrap(),
        doc
    );
    let parameter = &v["layer_groups"][0]["parameters"][0];
    for (key, value) in [
        ("id", json!("")),
        ("name", json!("\n")),
        ("signal_id", json!("other")),
        ("extra", json!(1)),
        ("comparisons", json!([parameter["comparisons"][0]])),
        (
            "comparisons",
            json!([parameter["comparisons"][0], parameter["comparisons"][0]]),
        ),
    ] {
        let mut invalid = v.clone();
        invalid["layer_groups"][0]["parameters"][0][key] = value;
        reject(invalid);
    }
    for (key, value) in [
        ("layer_id", "battery-charging"),
        ("op", "lt"),
        ("op", "unknown"),
    ] {
        let mut invalid = v.clone();
        invalid["layer_groups"][0]["parameters"][0]["comparisons"][0][key] = json!(value);
        reject(invalid);
    }
    let mut duplicate = v.clone();
    duplicate["layer_groups"][0]["parameters"]
        .as_array_mut()
        .unwrap()
        .push(parameter.clone());
    duplicate["layer_groups"][0]["parameters"][1]["id"] = json!("different");
    reject(duplicate);
    let mut ambiguous = v.clone();
    ambiguous["layers"][0]["show_when"]["conditions"]
        .as_array_mut()
        .unwrap()
        .push(json!({"signal_id":"charge","op":"gte","value_milli":15000}));
    reject(ambiguous);
    let p = &mut v["layer_groups"][0]["parameters"][0];
    p["signal_id"] = json!("charging");
    for r in p["comparisons"].as_array_mut().unwrap() {
        r["op"] = json!("is-off");
    }
    reject(v);
}

#[test]
fn battery_roles_are_structural_even_when_disabled() {
    let mut base = wire();
    for l in base["layers"].as_array_mut().unwrap() {
        l["name"] = json!("Renamed");
        l["enabled"] = json!(false);
        l["show_when"]["conditions"]
            .as_array_mut()
            .unwrap()
            .reverse();
    }
    valid(base.clone());
    for (path, value) in [
        ("/signals/0/max_bp", json!(9000)),
        ("/signals/0/metric", json!("cpu.usage")),
        ("/layers/0/renderer/stops/0/color", json!([1, 2, 3])),
        ("/layers/0/renderer/stops/1/value_milli", json!(99999)),
        ("/layers/1/target/keys", json!(["Escape"])),
        ("/layers/2/renderer", base["layers"][0]["renderer"].clone()),
        ("/layers/0/show_when/match", json!("any")),
        ("/layers/1/show_when/conditions/0/value_milli", json!(20000)),
        ("/layers/2/show_when/conditions/0/op", json!("is-off")),
        ("/layer_groups/0/members/charging", json!("battery-low")),
    ] {
        let mut invalid = base.clone();
        *invalid.pointer_mut(path).unwrap() = value;
        reject(invalid);
    }
    for (key, value) in [
        ("brightness", json!(254)),
        ("opacity", json!(0)),
        ("activation", json!({"kind":"while-state","source":"test"})),
    ] {
        let mut invalid = base.clone();
        invalid["layers"][1][key] = value;
        reject(invalid);
    }
    let mut extra = base.clone();
    extra["layers"][0]["show_when"]["conditions"]
        .as_array_mut()
        .unwrap()
        .push(base["layers"][0]["show_when"]["conditions"][0].clone());
    reject(extra);
}

#[test]
fn inconsistent_child_patch_cannot_break_an_existing_group() {
    use underglow::setup_edits::{LayerEdit, apply_edits};
    let doc = document();
    let edit = LayerEdit::Remove {
        id: "battery-critical".into(),
    };
    assert!(apply_edits(&doc, 0, &[edit]).is_err());
    let updated = apply_edits(
        &doc,
        0,
        &[LayerEdit::Enable {
            id: "battery-low".into(),
            enabled: false,
        }],
    )
    .unwrap();
    assert_eq!(updated.layer_groups, doc.layer_groups);
    assert_eq!(updated.schema_version, 10);
    assert_eq!(doc, document());
}

#[test]
fn maximum_stack_allows_32_independent_pairs_with_local_parameter_ids() {
    let mut v = custom();
    let pair = v["layers"].clone();
    let group = v["layer_groups"][0].clone();
    let mut layers = Vec::new();
    let mut groups = Vec::new();
    for n in 0..32 {
        let mut next = group.clone();
        next["id"] = json!(format!("group-{n}"));
        for i in 0..2 {
            let mut child = pair[i].clone();
            let id = json!(format!("layer-{n}-{i}"));
            child["id"] = id.clone();
            next["members"][i] = id.clone();
            next["parameters"][0]["comparisons"][i]["layer_id"] = id;
            layers.push(child);
        }
        groups.push(next);
    }
    v["layers"] = Value::Array(layers);
    v["layer_groups"] = Value::Array(groups);
    let doc = valid(v);
    assert_eq!(doc.layers.len(), 64);
    assert_eq!(doc.layer_groups.len(), 32);
    assert_eq!(
        SetupDocument::from_toml(&doc.to_toml().unwrap()).unwrap(),
        doc
    );
}

#[test]
fn battery_thresholds_have_exact_percentage_precision_and_a_nonempty_warning_band() {
    for (critical, warning, ok) in [
        (10, 100000, true),
        (20000, 35000, true),
        (0, 30000, false),
        (15000, 15000, false),
        (20000, 15000, false),
        (15001, 30000, false),
        (15000, 100010, false),
    ] {
        let mut v = wire();
        v["layers"][0]["show_when"]["conditions"][1]["value_milli"] = json!(critical);
        v["layers"][0]["show_when"]["conditions"][2]["value_milli"] = json!(warning);
        v["layers"][1]["show_when"]["conditions"][1]["value_milli"] = json!(critical);
        if ok {
            valid(v);
        } else {
            reject(v);
        }
    }
}

use underglow::layer_groups::edit::{self, Direction, GroupChange};

#[test]
fn move_swaps_whole_blocks_and_keeps_linked_ids_attached() {
    let mut doc = valid(custom());
    let original = doc.clone();
    edit::change(&mut doc, "warnings", &GroupChange::Duplicate).unwrap();
    doc.validate().unwrap();
    let duplicate = doc.layer_groups[1].id().to_owned();
    assert_ne!(duplicate, "warnings");
    let cloned = doc.layers[2..4].to_vec();
    let parameters = json!(&doc.layer_groups[1])["parameters"].clone();
    for (i, layer) in cloned.iter().enumerate() {
        assert_ne!(layer.id, original.layers[i].id);
        assert_eq!(parameters[0]["comparisons"][i]["layer_id"], layer.id);
        assert_eq!(layer.renderer, original.layers[i].renderer);
    }
    assert_eq!(doc.signals, original.signals);
    edit::change(&mut doc, &duplicate, &GroupChange::Move { up: false }).unwrap();
    assert_eq!(doc.layers[..2], cloned);
    assert_eq!(doc.layer_groups[0].id(), duplicate);
    edit::move_layer(&mut doc, 4, Direction::Down).unwrap();
    assert_eq!(doc.layers[2].id, "battery-charging");
    edit::move_layer(&mut doc, 2, Direction::Down).unwrap();
    assert_eq!(doc.layers[0].id, "battery-charging");
    edit::move_layer(&mut doc, 0, Direction::Up).unwrap();
    edit::change(&mut doc, "warnings", &GroupChange::Move { up: false }).unwrap();
    doc.validate().unwrap();
    assert_eq!(doc.layers[4].id, "battery-charging");
    edit::move_layer(&mut doc, 0, Direction::Up).unwrap();
    assert_eq!(doc.layer_groups[0].member_ids()[1], cloned[0].id);
    doc.validate().unwrap();
    assert!(edit::move_layer(&mut doc, 1, Direction::Up).is_err());
    assert!(edit::remove_layer(&mut doc, 0).is_err());
    edit::change(&mut doc, &duplicate, &GroupChange::Remove).unwrap();
    assert_eq!(doc, original);
}

#[test]
fn duplicate_battery_roles_are_independent_and_respect_layer_limit() {
    let mut doc = document();
    assert!(edit::move_layer(&mut doc, 1, Direction::Up).is_err());
    assert!(edit::remove_layer(&mut doc, 1).is_err());
    for _ in 1..21 {
        edit::change(&mut doc, "battery-status", &GroupChange::Duplicate).unwrap();
        doc.validate().unwrap();
    }
    let full = doc.clone();
    assert!(edit::change(&mut doc, "battery-status", &GroupChange::Duplicate).is_err());
    assert_eq!(doc, full);
}

#[test]
fn recognize_customized_battery_trio_by_behavior_and_reject_mismatched_limits() {
    let mut data: Value = serde_json::from_str(FLAT).unwrap();
    for (i, l) in data["layers"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        l["name"] = json!(format!("Travel {i}"));
        l["id"] = json!(format!("custom-{i}"));
        l["show_when"]["conditions"]
            .as_array_mut()
            .unwrap()
            .reverse();
        l["target"] = json!({"kind":"selection","keys":["LightBar"]});
    }
    data["layers"][0]["enabled"] = json!(false);
    for stop in data["layers"][0]["renderer"]["stops"]
        .as_array_mut()
        .unwrap()
    {
        stop["color"] = json!([35, 190, 155]);
    }
    data["layers"][2]["renderer"]["pulse"]["period_at_max_ms"] = json!(8500);
    let original = valid(data.clone());
    let mut doc = original.clone();
    let ids = ["custom-1".into(), "custom-2".into(), "custom-0".into()];
    edit::group_battery(&mut doc, "Travel", &ids, None).unwrap();
    doc.schema_version = doc.minimum_schema_version();
    doc.validate().unwrap();
    assert_eq!(doc.layers, original.layers);
    assert_eq!(doc.signals, original.signals);
    assert_eq!(
        doc.layer_groups[0].member_ids(),
        ["custom-0", "custom-1", "custom-2"]
    );
    assert!(edit::group_battery(&mut doc, "Twice", &ids, None).is_err());
    data["layers"][1]["show_when"]["conditions"][0]["value_milli"] = json!(20000);
    let mut mismatch = valid(data);
    let before = mismatch.clone();
    let err = edit::group_battery(&mut mismatch, "Wrong", &ids, None).unwrap_err();
    assert!(err.contains("15%") && err.contains("20%"), "{err}");
    assert_eq!(mismatch, before);
}

#[test]
fn reviewing_custom_conversion_preserves_ids_and_rejects_partial_groups() {
    let mut doc: SetupDocument = serde_json::from_str(FLAT).unwrap();
    let ids: Vec<_> = doc.layers.iter().map(|l| l.id.clone()).collect();
    edit::create(&mut doc, "Alerts", &ids).unwrap();
    doc.schema_version = doc.minimum_schema_version();
    let original = doc.clone();
    for (selected, existing) in [
        (&ids[..2], Some("group-1")),
        (&ids[..], None),
        (&ids[..], Some("missing")),
    ] {
        assert!(edit::group_battery(&mut doc, "Bad", selected, existing).is_err());
        assert_eq!(doc, original);
    }
    edit::group_battery(&mut doc, "Alerts", &ids, Some("group-1")).unwrap();
    doc.validate().unwrap();
    assert_eq!(doc.layers, original.layers);
    assert_eq!(doc.layer_groups[0].id(), "group-1");
    assert_eq!(json!(&doc.layer_groups[0])["kind"], "battery-status");
}

#[test]
fn saved_battery_reuses_only_exact_inputs_and_inserts_independent_blocks() {
    use underglow::{setup::Target, visualizations::Item};
    let doc = document();
    let item = Item::capture(
        &doc,
        "battery-status",
        "travel".into(),
        "Travel battery".into(),
    )
    .unwrap();
    let mut dest: SetupDocument =
        serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
    dest.layers[0].id = "layer-1".into();
    dest.signals.push(doc.signals[0].clone());
    dest.signals[1].min_bp = 500;
    dest.signals[1].id = "signal-1".into();
    dest.schema_version = dest.minimum_schema_version();
    dest.validate().unwrap();
    let first = item.insert(&dest, &Default::default(), None).unwrap();
    assert_eq!(first.signals.len(), 4);
    assert_eq!(first.signals[1], dest.signals[1]);
    assert_eq!(first.layers[0], dest.layers[0]);
    let bar: Target =
        serde_json::from_value(json!({"kind":"selection","keys":["LightBar"]})).unwrap();
    let mut both = item
        .insert(&first, &Default::default(), Some(&bar))
        .unwrap();
    assert_eq!(both.signals, first.signals);
    assert_eq!(both.layers[..4], first.layers);
    assert_eq!(both.layer_groups[0], first.layer_groups[0]);
    assert_eq!(both.layer_groups[1].name(), "Travel battery");
    assert!(both.layers[4..].iter().all(|l| l.target == bar));
    both.layers[4].enabled = false;
    both.validate().unwrap();
    assert!(both.layers[1].enabled && item.layers[0].enabled);
    CompiledSetup::compile(&both).unwrap();
    let mut duplicate = doc.signals[0].clone();
    duplicate.id = "duplicate".into();
    both.signals.push(duplicate);
    assert!(item.insert(&both, &Default::default(), None).is_err());
    let slot = item.slots[0].id.clone();
    let bad = [(slot.clone(), "signal-1".to_owned())].into();
    assert!(item.insert(&both, &bad, None).is_err());
    let chosen = [(slot, "duplicate".to_owned())].into();
    let resolved = item.insert(&both, &chosen, None).unwrap();
    for layer in &resolved.layers[7..] {
        assert_eq!(layer.renderer.signal_id(), Some("duplicate"));
    }
    let first_row = &resolved.layers[7].show_when.as_ref().unwrap().conditions[1];
    assert_eq!(first_row.signal_id, "duplicate");
}

#[test]
fn custom_preset_rewrites_links_and_explicit_condition_only_fields_without_source_identity() {
    use underglow::{layer_groups::LayerGroup, meter::FieldProvider, visualizations::Item};
    let mut source = custom();
    source["signals"].as_array_mut().unwrap().extend([
        json!({"id":"origin-api","name":"Weather","source":"api","unit":"°C","min_milli":-20000,"max_milli":50000,
            "connection_id":"private-connection","field_id":"private-selector"}),
        json!({"id":"origin-cmd","name":"Disk","source":"command","unit":"%","min_milli":0,"max_milli":100000,
            "connection_id":"private-command","field_id":"private-output"}),
    ]);
    source["layer_groups"][0]["parameters"][0]["signal_id"] = json!("origin-api");
    for i in 0..2 {
        source["layers"][i]["show_when"]["conditions"][1]["signal_id"] = json!("origin-api");
    }
    source["layers"][0]["enabled"] = json!(false);
    source["layers"][0]["show_when"]["conditions"][0] =
        json!({"signal_id":"origin-cmd","op":"gt","value_milli":10000});
    let doc: SetupDocument = serde_json::from_value(source).unwrap();
    let item = Item::capture(&doc, "warnings", "saved".into(), "Warnings".into()).unwrap();
    let json = serde_json::to_string(&item).unwrap();
    for secret in [
        "connection_id",
        "field_id",
        "origin-",
        "private-",
        "battery-low",
        "battery-critical",
    ] {
        assert!(!json.contains(secret));
    }
    assert_eq!(item.slots.len(), 4);
    let mut dest = document();
    dest.field_signals = doc.field_signals.clone();
    for field in &mut dest.field_signals {
        field.id = field.name.clone();
        field.connection_id = "new-source".into();
        field.field_id = "new-field".into();
    }
    let mut choices = std::collections::BTreeMap::new();
    for slot in &item.slots {
        if matches!(slot.input, underglow::visualizations::Input::Field { .. }) {
            assert!(item.insert(&dest, &choices, None).is_err());
            choices.insert(slot.id.clone(), slot.name.clone());
        }
    }
    let next = item.insert(&dest, &choices, None).unwrap();
    assert_eq!(next.field_signals, dest.field_signals);
    assert_eq!(next.required_fields(FieldProvider::Api).count(), 1);
    assert_eq!(next.required_fields(FieldProvider::Command).count(), 0);
    assert!(!next.layers[3].enabled);
    let LayerGroup::Custom { parameters, .. } = &next.layer_groups[1] else {
        panic!()
    };
    assert_eq!(parameters[0].signal_id, "Weather");
    for (i, link) in parameters[0].comparisons.iter().enumerate() {
        assert_eq!(link.layer_id, next.layers[3 + i].id);
    }
    for key in ["provider", "unit", "bounds"] {
        let mut incompatible = dest.clone();
        let field = &mut incompatible.field_signals[0];
        match key {
            "provider" => field.provider = FieldProvider::Command,
            "unit" => field.unit = "°F".into(),
            _ => field.range = dest.field_signals[1].range,
        }
        assert!(item.insert(&incompatible, &choices, None).is_err());
    }
}

#[test]
fn capture_rejects_external_activation_and_nonportable_payloads() {
    use underglow::{setup::Activation, visualizations::Item};
    let mut doc: SetupDocument = serde_json::from_value(custom()).unwrap();
    let capture =
        |d: &SetupDocument| Item::capture(d, "warnings", "saved".into(), "Warnings".into());
    let mut item = capture(&doc).unwrap();
    assert_eq!(item.layers.len(), 2);
    let mut wire = json!(item);
    wire["slots"][0]["input"]["connection_id"] = json!("bad");
    assert!(serde_json::from_value::<Item>(wire).is_err());
    let mut extra = item.slots[0].clone();
    extra.id = "extra".into();
    item.slots.push(extra);
    assert!(item.validate().is_err());
    doc.layers[1].enabled = false;
    doc.layers[1].activation = Activation::WhileState {
        source: "external".into(),
        instance: None,
        state: None,
    };
    assert!(capture(&doc).unwrap_err().contains("Critical battery"));
}
