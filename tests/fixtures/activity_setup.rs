//! Test data representing a previously saved setup with external activity.
use underglow::setup::{Activation, BehaviorVariant, Layer, Renderer, Target};

pub fn pi_status_layer(id: String, target: Target, instance: Option<String>) -> Layer {
    Layer {
        transition: Default::default(),
        opacity: 255,
        blend: Default::default(),
        id,
        name: "Pi status".into(),
        enabled: true,
        renderer: Renderer::Solid { color: [0, 36, 48] },
        brightness: underglow::DEFAULT_BRIGHTNESS,
        target,
        activation: Activation::WhileState {
            source: "pi".into(),
            instance: instance.clone(),
            state: None,
        },
        show_when: None,
        variants: vec![
            BehaviorVariant {
                id: "working".into(),
                name: "Working".into(),
                enabled: true,
                activation: Activation::WhileState {
                    source: "pi".into(),
                    instance: instance.clone(),
                    state: Some("working".into()),
                },
                renderer: Renderer::Sweep {
                    background: Default::default(),
                    color: [0, 100, 255],
                    period_ms: 1300,
                },
                brightness: None,
            },
            BehaviorVariant {
                id: "finished".into(),
                name: "Finished (settled, not success)".into(),
                enabled: true,
                activation: Activation::OnEvent {
                    source: "pi".into(),
                    instance,
                    event: "finished".into(),
                    duration_ms: 2000,
                },
                renderer: Renderer::Sweep {
                    background: Default::default(),
                    color: [0, 255, 80],
                    period_ms: 1300,
                },
                brightness: None,
            },
        ],
    }
}

pub fn setup(id: String, name: String) -> Result<underglow::setup::SetupDocument, String> {
    use underglow::setup::TargetZone;
    use underglow::setup_library::{Starter, starter};

    let mut doc = starter(Starter::Matrix, id, name)?;
    doc.layers.push(pi_status_layer(
        "pi-status".into(),
        Target::Selection {
            zones: vec![TargetZone::Function],
            keys: vec![],
            groups: vec![],
        },
        None,
    ));
    Ok(doc)
}
