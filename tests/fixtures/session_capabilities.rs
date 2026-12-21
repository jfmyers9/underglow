use underglow::connection_registry::{Connection, ConnectionRegistry};
use underglow::source_capabilities::{CapabilityRegistry, SourceDescriptor};

pub fn pi_descriptor() -> SourceDescriptor {
    SourceDescriptor::from_toml(include_str!("session_capabilities.toml")).unwrap()
}

#[allow(dead_code)]
pub fn connections() -> ConnectionRegistry {
    ConnectionRegistry {
        connections: vec![Connection {
            descriptor: pi_descriptor(),
            producer: None,
        }],
        ..Default::default()
    }
}

#[allow(dead_code)]
pub fn capabilities() -> CapabilityRegistry {
    connections().capability_registry().unwrap()
}
