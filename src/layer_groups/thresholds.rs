//! Shared controls refer to literal Show when operands. Resolve them anew for
//! every candidate so row order, copies and duplicate names never select a row.
use super::{ComparisonRef, LayerGroup, LinkedParameter, MAX_PARAMETERS, label, resolve, rows};
use crate::{
    setup::{Layer, SetupDocument, Target},
    signal_condition::{Comparison, ConditionGroup, Operator},
};
use std::collections::BTreeSet;

fn custom(group: &mut LayerGroup) -> Result<&mut Vec<LinkedParameter>, String> {
    match group {
        LayerGroup::Custom { parameters, .. } => Ok(parameters),
        _ => Err("Battery status has its own shared cutoffs.".into()),
    }
}

fn title(name: &str) -> Result<String, String> {
    let name = name.trim();
    if !label(name) {
        return Err("Enter a threshold name up to 128 bytes without control characters.".into());
    }
    Ok(name.into())
}

struct Patch {
    layer: usize,
    row: usize,
    comparison: Comparison,
}

fn resolve_patch(
    layers: &[Layer],
    link: &ComparisonRef,
    signal: &str,
    replacement: Option<i64>,
) -> Result<(Patch, i64), String> {
    let index = layers
        .iter()
        .position(|l| l.id == link.layer_id)
        .ok_or("Layer no longer exists.")?;
    let layer = &layers[index];
    let (row, value) = resolve(rows(layer), signal, link.op)
        .map_err(|reason| format!("{} · {reason}", layer.name))?;
    let comparison = rows(layer)[row]
        .comparison
        .with_value(replacement.unwrap_or(value))?;
    Ok((
        Patch {
            layer: index,
            row,
            comparison,
        },
        value,
    ))
}

fn apply(doc: &mut SetupDocument, patches: Vec<Patch>) {
    for patch in patches {
        let rule = doc.layers[patch.layer]
            .show_when
            .as_mut()
            .expect("resolved condition");
        rule.conditions[patch.row].comparison = patch.comparison;
    }
}

pub(super) fn link(
    doc: &mut SetupDocument,
    group: usize,
    name: &str,
    signal: &str,
    links: &[ComparisonRef],
    replacement: Option<i64>,
) -> Result<(), String> {
    let LayerGroup::Custom {
        members,
        parameters,
        ..
    } = &doc.layer_groups[group]
    else {
        return Err("Select a custom group.".into());
    };
    if parameters.len() >= MAX_PARAMETERS || !(2..=64).contains(&links.len()) {
        return Err("Choose 2–64 comparisons. Each group supports up to eight controls.".into());
    }
    let mut seen = BTreeSet::new();
    let mut existing = None;
    let mut patches = Vec::new();
    for link in links {
        if !members.contains(&link.layer_id) || !seen.insert((&link.layer_id, link.op)) {
            return Err("Select distinct comparisons on members of this group.".into());
        }
        if let Some(p) = parameters
            .iter()
            .find(|p| p.signal_id == signal && p.comparisons.contains(link))
        {
            return Err(format!("Already linked to {}.", p.name));
        }
        let (patch, value) = resolve_patch(&doc.layers, link, signal, replacement)?;
        if replacement.is_none()
            && existing
                .replace(value)
                .is_some_and(|previous| previous != value)
        {
            return Err("These values differ. Enter one replacement threshold.".into());
        }
        patches.push(patch);
    }
    let id = (1..)
        .map(|i| format!("threshold-{i}"))
        .find(|id| parameters.iter().all(|p| p.id != *id))
        .unwrap();
    let parameter = LinkedParameter {
        id,
        name: title(name)?,
        signal_id: signal.into(),
        comparisons: links.to_vec(),
    };
    custom(&mut doc.layer_groups[group])?.push(parameter);
    apply(doc, patches);
    Ok(())
}

pub(super) fn update(
    doc: &mut SetupDocument,
    group: usize,
    id: &str,
    name: &str,
    value: i64,
) -> Result<(), String> {
    let parameters = custom(&mut doc.layer_groups[group])?;
    let index = parameters
        .iter()
        .position(|p| p.id == id)
        .ok_or("Threshold no longer exists.")?;
    let parameter = &parameters[index];
    let patches = parameter
        .comparisons
        .iter()
        .map(|link| {
            resolve_patch(&doc.layers, link, &parameter.signal_id, Some(value)).map(|v| v.0)
        })
        .collect::<Result<Vec<_>, _>>()?;
    parameters[index].name = title(name)?;
    apply(doc, patches);
    Ok(())
}

pub(super) fn unlink(doc: &mut SetupDocument, group: usize, id: &str) -> Result<(), String> {
    let parameters = custom(&mut doc.layer_groups[group])?;
    let index = parameters
        .iter()
        .position(|p| p.id == id)
        .ok_or("Threshold no longer exists.")?;
    parameters.remove(index);
    Ok(())
}

/// Update the pair together so either boundary can cross its previous neighbor.
pub fn battery(
    doc: &mut SetupDocument,
    id: &str,
    critical: i64,
    warning: i64,
    target: Option<&Target>,
) -> Result<(), String> {
    let Some(LayerGroup::BatteryStatus { members, .. }) =
        doc.layer_groups.iter().find(|g| g.id() == id)
    else {
        return Err("Select a Battery status group.".into());
    };
    if critical <= 0
        || critical >= warning
        || warning > 100_000
        || critical % 10 != 0
        || warning % 10 != 0
    {
        return Err("Use 0 < critical < warning ≤ 100% with up to two decimal places.".into());
    }
    let level = doc
        .layers
        .iter()
        .find(|l| l.id == members.low)
        .and_then(|l| l.renderer.signal_id())
        .ok_or("Missing battery level.")?;
    let mut patches = Vec::new();
    for (layer_id, op, value) in [
        (&members.low, Operator::Gte, critical),
        (&members.critical, Operator::Lt, critical),
        (&members.low, Operator::Lt, warning),
    ] {
        patches.push(
            resolve_patch(
                &doc.layers,
                &ComparisonRef {
                    layer_id: layer_id.clone(),
                    op,
                },
                level,
                Some(value),
            )?
            .0,
        );
    }
    if let Some(target) = target {
        for layer in &mut doc.layers {
            if layer.id == members.low
                || layer.id == members.critical
                || layer.id == members.charging
            {
                layer.target.clone_from(target);
            }
        }
    }
    apply(doc, patches);
    Ok(())
}

fn affected(parameter: &LinkedParameter, layer: &Layer, next: Option<&ConditionGroup>) -> bool {
    let after = next.map_or(&[][..], |g| g.conditions.as_slice());
    parameter.comparisons.iter().any(|link| {
        link.layer_id == layer.id
            && resolve(rows(layer), &parameter.signal_id, link.op).map(|v| v.1)
                != resolve(after, &parameter.signal_id, link.op).map(|v| v.1)
    })
}

pub fn check_conditions(
    doc: &SetupDocument,
    layer: &Layer,
    next: &ConditionGroup,
) -> Result<(), String> {
    if let Some(i) = super::edit::parent(doc, &layer.id)
        && let LayerGroup::Custom { parameters, .. } = &doc.layer_groups[i]
        && let Some(p) = parameters.iter().find(|p| affected(p, layer, Some(next)))
    {
        return Err(format!("Edit {} or review unlinking it first.", p.name));
    }
    Ok(())
}

/// A reviewed individual edit may detach only the controls it actually breaks.
/// The caller applies the requested condition edit or removal to this same candidate.
pub fn prepare_member_edit(
    doc: &mut SetupDocument,
    layer_id: &str,
    group_id: &str,
    next: Option<&ConditionGroup>,
    unlink: &[String],
    convert: bool,
) -> Result<(), String> {
    let index = super::edit::parent(doc, layer_id).ok_or("Layer is no longer grouped.")?;
    let group = &mut doc.layer_groups[index];
    if group.id() != group_id {
        return Err("Group changed. Review the edit again.".into());
    }
    match group {
        LayerGroup::BatteryStatus { .. } if convert && unlink.is_empty() => {
            *group = LayerGroup::Custom {
                id: group.id().into(),
                name: group.name().into(),
                members: group.member_ids().into_iter().map(String::from).collect(),
                parameters: vec![],
            };
        }
        LayerGroup::Custom { parameters, .. } if !convert => {
            let before = doc
                .layers
                .iter()
                .find(|l| l.id == layer_id)
                .ok_or("Layer no longer exists.")?;
            let affected: Vec<_> = parameters
                .iter()
                .filter(|p| affected(p, before, next))
                .map(|p| p.id.as_str())
                .collect();
            if affected.is_empty()
                || affected.len() != unlink.len()
                || affected.iter().any(|id| !unlink.iter().any(|u| u == id))
            {
                return Err("Review exactly the controls affected by this edit.".into());
            }
            parameters.retain(|p| !unlink.contains(&p.id));
        }
        _ => return Err("Review the group controls before applying this change.".into()),
    }
    Ok(())
}
