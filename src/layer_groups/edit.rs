//! Mutate a draft candidate only. The caller recomputes the minimum schema
//! and compiles the complete result before publishing it.
use super::{
    BatteryMembers, ComparisonRef, LayerGroup, MAX_LAYERS, SetupDocument, label, thresholds,
};
use crate::setup::{Renderer, Target};
use serde::Deserialize;
use std::{collections::BTreeMap, ops::Range};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum GroupChange {
    LinkThresholds {
        name: String,
        signal_id: String,
        comparisons: Vec<ComparisonRef>,
        value_milli: Option<i64>,
    },
    UpdateThreshold {
        parameter_id: String,
        name: String,
        value_milli: i64,
    },
    UnlinkThreshold {
        parameter_id: String,
    },
    Name {
        name: String,
    },
    Move {
        up: bool,
    },
    Enable {
        enabled: bool,
    },
    SetTarget {
        target: Target,
    },
    Duplicate,
    Ungroup,
    Remove,
}

pub fn parent(doc: &SetupDocument, id: &str) -> Option<usize> {
    doc.layer_groups
        .iter()
        .position(|g| g.member_ids().contains(&id))
}

fn bounds(doc: &SetupDocument, group: usize) -> Range<usize> {
    let ids = doc.layer_groups[group].member_ids();
    let start = doc
        .layers
        .iter()
        .position(|l| l.id == ids[0])
        .expect("validated group");
    start..start + ids.len()
}

fn sort_groups(doc: &mut SetupDocument) {
    doc.layer_groups.sort_by_cached_key(|g| {
        let first = g.member_ids()[0];
        doc.layers.iter().position(|l| l.id == first)
    });
}

fn fresh_id(doc: &SetupDocument) -> String {
    (1..)
        .map(|n| format!("group-{n}"))
        .find(|id| doc.layer_groups.iter().all(|g| g.id() != id))
        .unwrap()
}

fn display_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if !label(name) {
        return Err("Enter a group name up to 128 bytes without control characters.".into());
    }
    Ok(name.into())
}

/// Recognize by stack order and validated behavior. Never rebuild the
/// layers from the template or infer a role from a display name.
pub fn recognize_battery(
    doc: &SetupDocument,
    layers: &[crate::setup::Layer],
) -> Result<BatteryMembers, String> {
    super::validate_battery(doc, layers)?;
    Ok(BatteryMembers {
        low: layers[0].id.clone(),
        critical: layers[1].id.clone(),
        charging: layers[2].id.clone(),
    })
}

pub fn group_battery(
    doc: &mut SetupDocument,
    name: &str,
    ids: &[String],
    custom_id: Option<&str>,
) -> Result<(), String> {
    let layers = doc
        .layers
        .windows(3)
        .find(|layers| ids.len() == 3 && layers.iter().all(|l| ids.contains(&l.id)))
        .ok_or("Choose three adjacent battery layers.")?;
    let members = recognize_battery(doc, layers)?;
    let name = display_name(name)?;
    if let Some(id) = custom_id {
        let original = doc
            .layer_groups
            .iter_mut()
            .find(|g| g.id() == id)
            .ok_or("Group no longer exists.")?;
        if !matches!(original,LayerGroup::Custom{members,..} if members.len()==3 && members.iter().all(|m|ids.contains(m)))
        {
            return Err("Review the three members of this custom group again.".into());
        }
        *original = LayerGroup::BatteryStatus {
            id: id.into(),
            name,
            members,
        };
    } else {
        if ids.iter().any(|id| parent(doc, id).is_some()) {
            return Err("These layers already belong to a group.".into());
        }
        doc.layer_groups.push(LayerGroup::BatteryStatus {
            id: fresh_id(doc),
            name,
            members,
        });
        sort_groups(doc);
    }
    Ok(())
}

/// Accept a checklist in any order. Never rearrange the layers to make it fit.
pub fn create(doc: &mut SetupDocument, name: &str, ids: &[String]) -> Result<(), String> {
    if !(2..=MAX_LAYERS).contains(&ids.len()) {
        return Err("Choose at least two adjacent layers.".into());
    }
    let members: Vec<_> = doc
        .layers
        .iter()
        .enumerate()
        .filter(|(_, l)| ids.contains(&l.id))
        .collect();
    if members.len() != ids.len()
        || members.last().unwrap().0 - members[0].0 + 1 != ids.len()
        || members
            .iter()
            .any(|(_, l)| l.renderer.signal_id().is_none() || parent(doc, &l.id).is_some())
    {
        return Err("Choose adjacent, editable layers outside existing groups.".into());
    }
    doc.layer_groups.push(LayerGroup::Custom {
        id: fresh_id(doc),
        name: display_name(name)?,
        members: members.into_iter().map(|(_, l)| l.id.clone()).collect(),
        parameters: vec![],
    });
    sort_groups(doc);
    Ok(())
}

// The stack is stored bottom first. Rotate the two adjoining blocks together.
fn move_block(doc: &mut SetupDocument, block: Range<usize>, up: bool) -> Result<(), String> {
    let adjacent = if up {
        Some(block.end)
    } else {
        block.start.checked_sub(1)
    }
    .and_then(|i| doc.layers.get(i))
    .ok_or("Already at the edge of the stack.")?;
    let size = parent(doc, &adjacent.id).map_or(1, |g| bounds(doc, g).len());
    if up {
        doc.layers[block.start..block.end + size].rotate_left(block.len());
    } else {
        doc.layers[block.start - size..block.end].rotate_right(block.len());
    }
    sort_groups(doc);
    Ok(())
}

fn duplicate(doc: &mut SetupDocument, group: usize, block: Range<usize>) -> Result<(), String> {
    if doc.layers.len() + block.len() > MAX_LAYERS {
        return Err(format!("Duplicating would exceed {MAX_LAYERS} layers."));
    }
    let mut copy = doc.layer_groups[group].clone();
    let mut layers = doc.layers[block.clone()].to_vec();
    let mut name = copy.name().to_owned();
    while name.len() + " copy".len() > 128 {
        name.pop();
    }
    name.push_str(" copy");
    reidentify(doc, &mut copy, &mut layers, name);
    doc.layers.splice(block.end..block.end, layers);
    doc.layer_groups.insert(group + 1, copy);
    Ok(())
}

/// Remap a validated block, including every parameter reference, into a new ID space.
pub(crate) fn reidentify(
    doc: &SetupDocument,
    copy: &mut LayerGroup,
    layers: &mut [crate::setup::Layer],
    name: String,
) {
    let mut ids = BTreeMap::new();
    let mut available = (1..)
        .map(|n| format!("layer-{n}"))
        .filter(|id| doc.layers.iter().all(|l| l.id != *id));
    for layer in layers {
        let id = available.next().unwrap();
        ids.insert(layer.id.clone(), id.clone());
        layer.id = id;
    }
    match copy {
        LayerGroup::Custom {
            id,
            name: title,
            members,
            parameters,
        } => {
            *id = fresh_id(doc);
            *title = name;
            for member in members {
                *member = ids[member].clone();
            }
            for link in parameters.iter_mut().flat_map(|p| &mut p.comparisons) {
                link.layer_id = ids[&link.layer_id].clone();
            }
        }
        LayerGroup::BatteryStatus {
            id,
            name: title,
            members,
        } => {
            *id = fresh_id(doc);
            *title = name;
            for role in [
                &mut members.low,
                &mut members.critical,
                &mut members.charging,
            ] {
                *role = ids[role].clone();
            }
        }
    }
}

pub fn change(doc: &mut SetupDocument, id: &str, change: &GroupChange) -> Result<(), String> {
    let group = doc
        .layer_groups
        .iter()
        .position(|g| g.id() == id)
        .ok_or("Group no longer exists.")?;
    let block = bounds(doc, group);
    match change {
        GroupChange::LinkThresholds {
            name,
            signal_id,
            comparisons,
            value_milli,
        } => thresholds::link(doc, group, name, signal_id, comparisons, *value_milli)?,
        GroupChange::UpdateThreshold {
            parameter_id,
            name,
            value_milli,
        } => thresholds::update(doc, group, parameter_id, name, *value_milli)?,
        GroupChange::UnlinkThreshold { parameter_id } => {
            thresholds::unlink(doc, group, parameter_id)?
        }
        GroupChange::Name { name } => match &mut doc.layer_groups[group] {
            LayerGroup::Custom { name: title, .. }
            | LayerGroup::BatteryStatus { name: title, .. } => *title = display_name(name)?,
        },
        GroupChange::Move { up } => move_block(doc, block, *up)?,
        GroupChange::Enable { enabled } => {
            for member in &mut doc.layers[block] {
                member.enabled = *enabled;
            }
        }
        GroupChange::SetTarget { target } => {
            if matches!(target, Target::Whole {})
                && let Some(meter) = doc.layers[block.clone()]
                    .iter()
                    .find(|l| matches!(l.renderer, Renderer::GradientMeter { .. }))
            {
                return Err(format!("{} needs an ordered key selection.", meter.name));
            }
            for member in &mut doc.layers[block] {
                member.target.clone_from(target);
            }
        }
        GroupChange::Duplicate => duplicate(doc, group, block)?,
        GroupChange::Ungroup => {
            doc.layer_groups.remove(group);
        }
        GroupChange::Remove => {
            doc.layers.drain(block);
            doc.layer_groups.remove(group);
        }
    }
    Ok(())
}

const ROLE_LOCK: &str = "Ungroup Battery status before changing the roles or their order.";

pub enum Direction {
    Up,
    Down,
    Bottom,
}

pub fn move_layer(doc: &mut SetupDocument, i: usize, direction: Direction) -> Result<(), String> {
    let layer = doc.layers.get(i).ok_or("Layer no longer exists.")?;
    let Some(group) = parent(doc, &layer.id) else {
        return match direction {
            Direction::Bottom => {
                doc.layers[..=i].rotate_right(1);
                Ok(())
            }
            _ => move_block(doc, i..i + 1, matches!(direction, Direction::Up)),
        };
    };
    let block = bounds(doc, group);
    let LayerGroup::Custom { members, .. } = &mut doc.layer_groups[group] else {
        return Err(ROLE_LOCK.into());
    };
    let offset = i - block.start;
    match direction {
        Direction::Bottom => {
            members[..=offset].rotate_right(1);
            doc.layers[block.start..=i].rotate_right(1);
        }
        _ => {
            let j = if matches!(direction, Direction::Up) {
                i + 1
            } else {
                i.saturating_sub(1)
            };
            if i == j || !block.contains(&j) {
                return Err("Move the entire group to cross its boundary.".into());
            }
            members.swap(offset, j - block.start);
            doc.layers.swap(i, j);
        }
    }
    Ok(())
}

pub fn remove_layer(doc: &mut SetupDocument, i: usize) -> Result<(), String> {
    let id = &doc.layers.get(i).ok_or("Layer no longer exists.")?.id;
    if let Some(group) = parent(doc, id) {
        let LayerGroup::Custom {
            members,
            parameters,
            ..
        } = &mut doc.layer_groups[group]
        else {
            return Err(ROLE_LOCK.into());
        };
        if parameters
            .iter()
            .flat_map(|p| &p.comparisons)
            .any(|link| link.layer_id == *id)
        {
            return Err("Review the linked thresholds before removing this layer.".into());
        }
        members.retain(|member| member != id);
        if members.len() < 2 {
            doc.layer_groups.remove(group);
        }
    }
    doc.layers.remove(i);
    Ok(())
}
