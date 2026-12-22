//! Instantiate the v9 layers and attach validated Battery status roles.
use super::*;
use underglow::{setup::MAX_LAYERS, visualizations::Slot};

fn arrow_pulse(doc: &SetupDocument, layer: &Layer) -> bool {
    let Renderer::SignalPulse { signal_id, .. } = &layer.renderer else {
        return false;
    };
    let Target::Selection {
        keys,
        zones,
        groups,
    } = &layer.target
    else {
        return false;
    };
    zones.is_empty()
        && groups.is_empty()
        && keys.len() == 4
        && ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"]
            .iter()
            .all(|arrow| keys.iter().any(|key| key.eq_ignore_ascii_case(arrow)))
        && doc
            .signals
            .iter()
            .any(|s| s.id == *signal_id && s.metric == Metric::BatteryLevel)
}

pub(super) fn insert(
    doc: &mut SetupDocument,
    level: Option<&str>,
    charging: Option<&str>,
    replace: Option<&str>,
) -> Result<(), String> {
    let template: SetupDocument =
        serde_json::from_str(include_str!("../../../../examples/battery-context.json"))
            .map_err(|_| "Invalid Battery status template.")?;
    if let Some(id) = replace {
        if groups::parent(doc, id).is_some() {
            return Err("Ungroup the pulse before replacing it.".into());
        }
        let index = doc
            .layers
            .iter()
            .position(|l| l.id == id && arrow_pulse(doc, l))
            .ok_or("Select a battery level pulse on just the four arrow keys to replace it.")?;
        doc.layers.remove(index);
    }
    if doc.layers.len() + template.layers.len() > MAX_LAYERS {
        return Err("Battery status would exceed the 64-layer limit.".into());
    }
    let mut bindings = BTreeMap::new();
    for input in template.signals {
        let choice = match input.metric {
            Metric::BatteryLevel => level,
            Metric::BatteryCharging => charging,
            _ => return Err("Unexpected Battery status input.".into()),
        };
        bindings.insert(input.id.clone(), Slot::resolve_system(doc, input, choice)?);
    }
    let bind = |id: &mut String| -> Result<(), String> {
        *id = bindings
            .get(id)
            .ok_or("Unknown Battery status input.")?
            .clone();
        Ok(())
    };
    let mut ids = Vec::new();
    for mut layer in template.layers {
        layer.id = fresh(&layer.id, |id| {
            doc.layers.iter().any(|l| l.id == id) || replace == Some(id)
        })
        .0;
        match &mut layer.renderer {
            Renderer::ColorScale { signal_id, .. } | Renderer::SignalPulse { signal_id, .. } => {
                bind(signal_id)?
            }
            _ => return Err("Unexpected Battery status layer.".into()),
        }
        let group = layer
            .show_when
            .as_mut()
            .ok_or("Missing Battery status condition.")?;
        for row in &mut group.conditions {
            bind(&mut row.signal_id)?;
        }
        ids.push(layer.id.clone());
        doc.layers.push(layer);
    }
    groups::group_battery(doc, "Battery status", &ids, None)
}

#[derive(Serialize)]
pub(super) struct Candidate {
    ids: Vec<String>,
    problem: Option<String>,
}

// Offer a review for potential trios only. The edit resolves the submitted
// IDs again on the generation-checked candidate before adding metadata.
pub(super) fn candidates(doc: &SetupDocument) -> Vec<Candidate> {
    doc.layers
        .windows(3)
        .filter(|layers| {
            layers.iter().all(|l| {
                doc.signals.iter().any(|s| {
                    s.metric == Metric::BatteryLevel
                        && Some(s.id.as_str()) == l.renderer.signal_id()
                })
            })
        })
        .map(|layers| Candidate {
            ids: layers.iter().map(|l| l.id.clone()).collect(),
            problem: groups::recognize_battery(doc, layers).err(),
        })
        .collect()
}
