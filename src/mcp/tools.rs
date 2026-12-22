use clap::{Parser, error::ErrorKind};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::PathBuf;
use underglow::control::{self, Action};
use underglow::key_targets;
use underglow::layer_runtime::CompiledSetup;
use underglow::setup::{Layer, Renderer, SetupDocument, Target};
use underglow::setup_edits::{self, LayerEdit, LayerPatch};
use underglow::setup_library::{self, LibraryMutation, SetupSummary};

pub const NAMES: [&str; 9] = [
    "list_setups",
    "get_setup",
    "get_capabilities",
    "propose_edit",
    "preview_setup",
    "save_setup_copy",
    "delete_setup",
    "inspect_engine",
    "change_engine",
];
const MAX_PROPOSALS: usize = 16;
const MAX_EDITS: usize = 32;
const INCOMPATIBLE_LIBRARY: &str =
    "The engine returned an incompatible setup library. Start a matching Underglow build.";

pub fn list() -> Vec<Value> {
    let id = json!({"type": "string", "minLength": 1, "maxLength": 128});
    let byte = json!({"type": "integer", "minimum": 0, "maximum": 255});
    let rgb = json!({"type": "array", "minItems": 3, "maxItems": 3, "items": byte});
    vec![
        tool(
            NAMES[0],
            "List saved lighting setups, layer counts, and the current setup ID. Pass an ID to get_setup to list that setup's layers.",
            json!({}),
            &[],
            ToolEffect::ReadOnly,
        ),
        tool(
            NAMES[1],
            "Inspect a saved setup by ID. Lists all layers in saved order, including disabled and read-only layers. Also returns editable system meters, system signals, and a revision token when supported.",
            json!({"setup_id": id}),
            &["setup_id"],
            ToolEffect::ReadOnly,
        ),
        tool(
            NAMES[2],
            "List the 80HE ANSI named keys and supported edit and simulation operations.",
            json!({}),
            &[],
            ToolEffect::ReadOnly,
        ),
        tool(
            NAMES[3],
            "Create a private proposal from a saved setup. A new proposal replaces the requested fields on the saved base. Send the full batch of desired edits together.",
            json!({
                "setup_id": id,
                "revision_token": {"type": "string"},
                "edits": {"type": "array", "minItems": 1, "maxItems": MAX_EDITS,
                    "items": schema(json!({
                        "layer_id": id,
                        "keys": {"type": "array", "minItems": 1, "maxItems": underglow::setup::MAX_KEYS,
                                 "items": {"type": "string"}},
                        "colors": {"type": "array", "minItems": 3, "maxItems": 3, "items": rgb,
                                   "description": "Three RGB triples in low, middle, high order."},
                        "brightness": byte
                    }), &["layer_id"])
                }
            }),
            &["setup_id", "revision_token", "edits"],
            ToolEffect::ReadOnly,
        ),
        tool(
            NAMES[4],
            "Render the proposed setup with one simulated system signal. Returns PNG and the actual lit keys. A value of 7500 means 75 percent.",
            json!({"proposal_id": id, "signal_id": id,
                   "value_bp": {"type": "integer", "minimum": 0, "maximum": 10000}}),
            &["proposal_id", "signal_id", "value_bp"],
            ToolEffect::ReadOnly,
        ),
        tool(
            NAMES[5],
            "Save the reviewed proposal as one new setup in the library. Call only on an explicit save request. The current setup and lighting stay as they are.",
            json!({"proposal_id": id, "name": id}),
            &["proposal_id", "name"],
            ToolEffect::IdempotentWrite,
        ),
        tool(
            NAMES[6],
            "Delete one inactive saved lighting setup by exact ID. Call only when the user explicitly asks to delete that setup. The active setup is protected.",
            json!({"setup_id": id}),
            &["setup_id"],
            ToolEffect::Delete,
        ),
        tool(
            NAMES[7],
            "Run a read-only Underglow engine command. Pass the arguments after 'underglow control' as separate strings. Use [\"--help\"] to discover commands or [\"library\", \"--help\"] for a group. Examples include [\"status\"] and [\"setup\", \"show\"].",
            engine_arguments(),
            &["arguments"],
            ToolEffect::ReadOnly,
        ),
        tool(
            NAMES[8],
            "Run an engine command the user requested, such as pausing or resuming lighting, changing settings, or editing the library. Pass arguments after 'underglow control' as separate strings and provide a JSON payload for commands that take JSON on stdin. Review the target and intended changes before destructive operations. Prefer delete_setup for deletion.",
            engine_arguments(),
            &["arguments"],
            ToolEffect::EngineMutation,
        ),
    ]
}

fn engine_arguments() -> Value {
    json!({
        "arguments": {"type": "array", "minItems": 1, "items": {"type": "string"}},
        "payload": {"description": "Engine command's JSON stdin, when required."}
    })
}

fn schema(properties: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false})
}

enum ToolEffect {
    ReadOnly,
    IdempotentWrite,
    Delete,
    EngineMutation,
}

fn tool(
    name: &str,
    description: &str,
    properties: Value,
    required: &[&str],
    effect: ToolEffect,
) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": schema(properties, required),
        "annotations": {"readOnlyHint": matches!(effect, ToolEffect::ReadOnly),
                        "destructiveHint": matches!(effect, ToolEffect::Delete | ToolEffect::EngineMutation),
                        "idempotentHint": matches!(effect, ToolEffect::IdempotentWrite),
                        "openWorldHint": matches!(effect, ToolEffect::EngineMutation)}
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetupId {
    setup_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EngineCommand {
    arguments: Vec<String>,
    payload: Option<Value>,
}

#[derive(Parser)]
#[command(name = "underglow control")]
struct ControlInvocation {
    #[command(flatten)]
    options: crate::engine::ControlOptions,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Propose {
    setup_id: String,
    revision_token: String,
    edits: Vec<MeterEdit>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MeterEdit {
    layer_id: String,
    keys: Option<Vec<String>>,
    colors: Option<[[u8; 3]; 3]>,
    brightness: Option<u8>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    proposal_id: String,
    name: String,
}

#[derive(Deserialize)]
struct Library<D> {
    revision: u64,
    current_id: Option<String>,
    setups: Vec<SetupSummary>,
    document: Option<D>,
}

// The inventory reads just the stable fields of the engine's document. Full
// decoding is still required to propose or save edits without dropping data.
#[derive(Deserialize)]
struct SetupInventory {
    id: String,
    name: String,
    layers: Vec<LayerInventory>,
}

#[derive(Deserialize)]
struct LayerInventory {
    id: String,
    name: String,
    enabled: bool,
    renderer: RendererInventory,
    target: Value,
}

#[derive(Deserialize)]
struct RendererInventory {
    kind: String,
}

struct Proposal {
    id: String,
    library_revision: u64,
    document: SetupDocument,
}

#[derive(Debug, Serialize)]
struct Meter<'a> {
    layer_id: &'a str,
    name: &'a str,
    enabled: bool,
    signal_id: &'a str,
    keys: &'a [String],
    colors: [[u8; 3]; 3],
    brightness: u8,
}

fn editable<'a>(document: &SetupDocument, layer: &'a Layer) -> Option<Meter<'a>> {
    // Single-meter edits cannot review shared controls or visibility rules.
    if layer.show_when.is_some()
        || document
            .layer_groups
            .iter()
            .any(|group| group.member_ids().contains(&layer.id.as_str()))
    {
        return None;
    }
    let Renderer::GradientMeter { signal_id, colors } = &layer.renderer else {
        return None;
    };
    let Target::Selection { keys, .. } = &layer.target else {
        return None;
    };
    document
        .signals
        .iter()
        .any(|signal| signal.id == *signal_id)
        .then_some(Meter {
            layer_id: &layer.id,
            name: &layer.name,
            enabled: layer.enabled,
            signal_id,
            keys,
            colors: *colors,
            brightness: layer.brightness,
        })
}

pub struct Session {
    dir: PathBuf,
    proposals: VecDeque<Proposal>,
}

impl Session {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            proposals: VecDeque::new(),
        }
    }

    pub fn call(&mut self, name: &str, arguments: Value) -> Result<Value, String> {
        let value = match name {
            "list_setups" => {
                arguments_as::<Empty>(arguments)?;
                let library = self.library::<SetupDocument>(None)?;
                json!({"current_setup_id": library.current_id, "setups": library.setups,
                       "supported_edits": "Use get_setup to discover editable system gradient meters."})
            }
            "get_setup" => self.inspect(arguments_as(arguments)?)?,
            "get_capabilities" => {
                arguments_as::<Empty>(arguments)?;
                json!({"layout": "80HE ANSI", "named_keys": key_targets::names(),
                       "editable_layer": "system gradient meter",
                       "editable_fields": ["keys", "colors", "brightness"],
                       "simulated_system_values_bp": {"min": 0, "max": 10000,
                           "battery.charging": [0, 10000]}})
            }
            "propose_edit" => self.propose(arguments_as(arguments)?)?,
            "preview_setup" => {
                let args: super::preview::Preview = arguments_as(arguments)?;
                let proposal = self.proposal(&args.proposal_id)?;
                return super::preview::result(&proposal.document, args);
            }
            "save_setup_copy" => self.save(arguments_as(arguments)?)?,
            "delete_setup" => self.delete(arguments_as(arguments)?)?,
            "inspect_engine" | "change_engine" => {
                self.engine_command(arguments_as(arguments)?, name == "inspect_engine")?
            }
            _ => unreachable!("tool name validated by dispatcher"),
        };
        Ok(result(value))
    }

    fn engine_command(&self, args: EngineCommand, read_only: bool) -> Result<Value, String> {
        let options = match ControlInvocation::try_parse_from(
            std::iter::once("underglow control".to_owned()).chain(args.arguments),
        ) {
            Ok(command) => command.options,
            Err(error) if error.kind() == ErrorKind::DisplayHelp => {
                return Ok(json!({"help": error.to_string()}));
            }
            Err(error) => return Err(error.to_string()),
        };
        let payload = args
            .payload
            .map(|value| serde_json::to_vec(&value).map_err(|error| error.to_string()))
            .transpose()?
            .unwrap_or_default();
        let action = options
            .action_for_tool(&self.dir, payload.as_slice(), read_only)
            .map_err(|error| error.to_string())?;
        self.request(action)
    }

    fn request(&self, action: Action) -> Result<Value, String> {
        let reply = control::request(&self.dir, action).map_err(|err| match err {
            control::ControlError::Unavailable(_) => {
                "The local Underglow engine is unavailable. Start it for the same state directory and retry.".into()
            }
            other => format!("Underglow engine request failed: {other}"),
        })?;
        if reply["status"]["schema_version"] != control::SCHEMA_VERSION {
            return Err(
                "Incompatible Underglow engine response. Run a matching engine and CLI build."
                    .into(),
            );
        }
        if reply["ok"] != true {
            return Err(reply["error"]
                .as_str()
                .unwrap_or("The Underglow engine rejected the request.")
                .into());
        }
        Ok(reply)
    }

    fn library<D: DeserializeOwned>(&self, id: Option<String>) -> Result<Library<D>, String> {
        let action = match id {
            Some(id) => Action::LibraryGet { id },
            None => Action::LibraryList,
        };
        let mut reply = self.request(action)?;
        serde_json::from_value(reply["library"].take()).map_err(|_| INCOMPATIBLE_LIBRARY.into())
    }

    fn inspect(&self, args: SetupId) -> Result<Value, String> {
        let library = self.library::<Value>(Some(args.setup_id))?;
        let document = library
            .document
            .ok_or("The engine did not return the requested setup.")?;
        let inventory = SetupInventory::deserialize(&document).map_err(|_| INCOMPATIBLE_LIBRARY)?;
        let layers = inventory
            .layers
            .into_iter()
            .map(|layer| {
                json!({"layer_id": layer.id, "name": layer.name, "kind": layer.renderer.kind,
                   "enabled": layer.enabled, "target": layer.target})
            })
            .collect::<Vec<_>>();
        let mut result = json!({"setup_id": inventory.id, "name": inventory.name,
                               "layers": layers, "meters": [], "system_signals": []});
        let Ok(document) = serde_json::from_value::<SetupDocument>(document) else {
            result["edit_unavailable_reason"] = json!(INCOMPATIBLE_LIBRARY);
            return Ok(result);
        };
        let meters = document
            .layers
            .iter()
            .filter_map(|layer| editable(&document, layer))
            .collect::<Vec<_>>();
        result["revision_token"] = json!(revision_token(library.revision, &document));
        result["meters"] = json!(meters);
        result["system_signals"] = json!(document.signals);
        if !document.layer_groups.is_empty() {
            result["read_only_layer_groups"] = json!(document.layer_groups);
        }
        let conditions: Vec<_> = document.layers.iter().filter_map(|layer| {
            let group = layer.show_when.as_ref()?;
            Some(json!({"layer_id": layer.id, "name": layer.name, "enabled": layer.enabled,
                "signal_id": layer.renderer.signal_id(), "target": layer.target, "show_when": group}))
        }).collect();
        if !conditions.is_empty() {
            result["read_only_signal_conditions"] = json!(conditions);
        }
        let scales: Vec<_> = document
            .layers
            .iter()
            .filter_map(|layer| {
                let Renderer::ColorScale { signal_id, stops } = &layer.renderer else {
                    return None;
                };
                Some(
                    json!({"layer_id": layer.id, "name": layer.name, "enabled": layer.enabled,
                "signal_id": signal_id, "stops": stops, "target": layer.target}),
                )
            })
            .collect();
        if !scales.is_empty() {
            result["read_only_color_scales"] = json!(scales);
        }
        let indicators: Vec<_> = document
            .layers
            .iter()
            .filter_map(|layer| {
                let Renderer::ThresholdIndicator {
                    signal_id,
                    threshold,
                } = &layer.renderer
                else {
                    return None;
                };
                Some(
                    json!({"layer_id":layer.id,"name":layer.name,"enabled":layer.enabled,
                        "signal_id":signal_id,"threshold":threshold,"target":layer.target}),
                )
            })
            .collect();
        if !indicators.is_empty() {
            result["read_only_threshold_indicators"] = json!(indicators);
        }
        let pulses: Vec<_> = document
            .layers
            .iter()
            .filter_map(|layer| {
                let Renderer::SignalPulse { signal_id, pulse } = &layer.renderer else {
                    return None;
                };
                Some(
                    json!({"layer_id":layer.id,"name":layer.name,"enabled":layer.enabled,
                "signal_id":signal_id,"pulse":pulse,"target":layer.target}),
                )
            })
            .collect();
        if !pulses.is_empty() {
            result["read_only_signal_pulses"] = json!(pulses);
        }
        Ok(result)
    }

    fn propose(&mut self, args: Propose) -> Result<Value, String> {
        if !(1..=MAX_EDITS).contains(&args.edits.len()) {
            return Err(format!("Supply 1 to {MAX_EDITS} meter edits."));
        }
        let library = self.library::<SetupDocument>(Some(args.setup_id))?;
        let base = library
            .document
            .ok_or("The engine did not return the requested setup.")?;
        if revision_token(library.revision, &base) != args.revision_token {
            return Err(conflict().into());
        }

        let mut edits = Vec::new();
        let mut layer_ids = Vec::new();
        for edit in args.edits {
            if layer_ids.contains(&edit.layer_id) {
                return Err("Combine changes to the same layer into one edit.".into());
            }
            let before = meter(&base, &edit.layer_id)?;
            if edit.keys.is_none() && edit.colors.is_none() && edit.brightness.is_none() {
                return Err("Each meter edit needs keys, colors, or brightness.".into());
            }
            let patch = LayerPatch {
                target: edit.keys.map(|keys| Target::Selection {
                    keys,
                    zones: vec![],
                    groups: vec![],
                }),
                renderer: edit.colors.map(|colors| Renderer::GradientMeter {
                    signal_id: before.signal_id.into(),
                    colors,
                }),
                brightness: edit.brightness,
                ..Default::default()
            };
            edits.push(LayerEdit::Update {
                id: edit.layer_id.clone(),
                patch,
            });
            layer_ids.push(edit.layer_id);
        }
        let candidate = setup_edits::apply_edits(&base, base.revision, &edits)?;
        CompiledSetup::compile(&candidate)?;
        let changes = layer_ids.iter().map(|id| {
            Ok(json!({"layer_id": id, "before": meter(&base, id)?, "after": meter(&candidate, id)?}))
        }).collect::<Result<Vec<_>, String>>()?;

        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|e| format!("Could not create a proposal ID: {e}"))?;
        let id = format!("mcp-{:032x}", u128::from_be_bytes(bytes));
        let reply = json!({"proposal_id": id, "setup_id": base.id, "changes": changes});
        if self.proposals.len() == MAX_PROPOSALS {
            self.proposals.pop_front();
        }
        self.proposals.push_back(Proposal {
            id,
            library_revision: library.revision,
            document: candidate,
        });
        Ok(reply)
    }

    fn proposal(&self, id: &str) -> Result<&Proposal, String> {
        self.proposals.iter().find(|p| p.id == id).ok_or_else(|| {
            "Unknown or expired proposal. Inspect the saved setup and propose the edit again."
                .into()
        })
    }

    fn save(&self, args: Save) -> Result<Value, String> {
        let proposal = self.proposal(&args.proposal_id)?;
        let mut document = proposal.document.clone();
        // Use the same fresh ID on retry, including after an uncertain IPC acknowledgement.
        document.id.clone_from(&proposal.id);
        document.name = args.name.trim().into();
        document.revision = 0;
        document.validate()?;

        let library = self.library::<SetupDocument>(None)?;
        if library.setups.iter().any(|entry| entry.id == document.id) {
            let existing = self
                .library::<SetupDocument>(Some(document.id.clone()))?
                .document
                .ok_or("The engine did not return the saved copy.")?;
            if setup_library::same_content(&existing, &document) {
                return Ok(
                    json!({"setup_id": document.id, "name": document.name, "already_saved": true}),
                );
            }
            return Err("This proposal ID is already in the library. Make a new proposal to save another copy.".into());
        }
        if library.revision != proposal.library_revision {
            return Err(conflict().into());
        }

        self.request(Action::LibraryUpdate {
            expected_revision: proposal.library_revision,
            mutation: LibraryMutation::Store {
                document: document.clone(),
            },
        })
        .map_err(|error| {
            if error.contains("revision conflict") {
                conflict().into()
            } else {
                error
            }
        })?;
        Ok(json!({"setup_id": document.id, "name": document.name, "already_saved": false}))
    }

    fn delete(&self, args: SetupId) -> Result<Value, String> {
        let setup_id = args.setup_id;
        let library = self.library::<SetupDocument>(None)?;
        if library.current_id.as_deref() == Some(setup_id.as_str()) {
            return Err(format!("Cannot delete the active setup {setup_id:?}."));
        }
        if !library.setups.iter().any(|entry| entry.id == setup_id) {
            return Err(format!("Unknown saved setup {setup_id:?}."));
        }

        self.request(Action::LibraryUpdate {
            expected_revision: library.revision,
            mutation: LibraryMutation::Delete {
                id: setup_id.clone(),
            },
        })?;
        Ok(json!({"setup_id": setup_id, "deleted": true}))
    }
}

fn meter<'a>(document: &'a SetupDocument, layer_id: &str) -> Result<Meter<'a>, String> {
    document
        .layers
        .iter()
        .find(|layer| layer.id == layer_id)
        .and_then(|layer| editable(document, layer))
        .ok_or_else(|| {
            format!("Layer {layer_id:?} is not an editable system gradient meter. Use get_setup.")
        })
}

fn revision_token(revision: u64, doc: &SetupDocument) -> String {
    format!("{}:{revision}:{}", doc.id, doc.revision)
}

fn conflict() -> &'static str {
    "The setup library changed. Use get_setup to reload the saved setup, then propose and preview the edit again."
}

fn arguments_as<T: DeserializeOwned>(arguments: Value) -> Result<T, String> {
    serde_json::from_value(arguments).map_err(|error| format!("Invalid tool arguments: {error}"))
}

pub(super) fn result(value: Value) -> Value {
    json!({"structuredContent": value, "content": [{"type": "text", "text": value.to_string()}]})
}
