//! Local stdio adapter. The engine still owns the saved library and the keyboard.
pub(crate) mod cli;
mod preview;
mod tools;

use serde_json::{Value, json};
use std::io::{self, BufRead, Read, Write};

const PROTOCOL: &str = "2026-07-28";
const LEGACY_PROTOCOL: &str = "2025-11-25";
const LEGACY_VERSIONS: [&str; 4] = [LEGACY_PROTOCOL, "2025-06-18", "2025-03-26", "2024-11-05"];
const PROTOCOL_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const CLIENT_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";
const INSTRUCTIONS: &str = "Use list_setups to find saved setups and the current setup ID. Use get_setup to list all layers in a setup. Propose and preview edits, then call save_setup_copy only when the user asks to save the reviewed proposal. Use inspect_engine to discover persistent engine controls and change_engine for requested mutations.";
const CATALOG_TTL_MS: u32 = 300_000;
const MAX_MESSAGE: u64 = 1024 * 1024;

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut tools = tools::Session::new(underglow::control::state_dir()?);
    let mut legacy_version = None;
    Ok(serve_lines(
        io::stdin().lock(),
        io::stdout().lock(),
        |request| dispatch(&mut tools, &mut legacy_version, request),
        |message| error(Value::Null, -32700, message),
        "MCP message exceeds 1 MiB",
    )?)
}

fn serve_lines(
    mut input: impl BufRead,
    mut output: impl Write,
    mut handle: impl FnMut(Value) -> Option<Value>,
    invalid_input: impl Fn(&str) -> Value,
    oversize_message: &str,
) -> io::Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        if (&mut input)
            .take(MAX_MESSAGE + 1)
            .read_until(b'\n', &mut line)?
            == 0
        {
            return Ok(());
        }
        if line.len() as u64 > MAX_MESSAGE {
            send(&mut output, &invalid_input(oversize_message))?;
            return Ok(());
        }
        let reply = match serde_json::from_slice::<Value>(&line) {
            Ok(request) => handle(request),
            Err(_) => Some(invalid_input("Invalid JSON")),
        };
        if let Some(reply) = reply {
            send(&mut output, &reply)?;
        }
    }
}

fn send(output: &mut impl Write, reply: &Value) -> io::Result<()> {
    serde_json::to_writer(&mut *output, reply)?;
    output.write_all(b"\n")?;
    output.flush()
}

fn dispatch(
    tools: &mut tools::Session,
    legacy_version: &mut Option<&'static str>,
    request: Value,
) -> Option<Value> {
    let method = request["method"].as_str();
    let id = request.get("id");
    if id.is_some_and(|id| !(id.is_string() || id.as_i64().is_some() || id.as_u64().is_some())) {
        return Some(error(Value::Null, -32600, "Invalid request ID"));
    }
    if request["jsonrpc"] != "2.0" || method.is_none() {
        return Some(error(
            id.cloned().unwrap_or(Value::Null),
            -32600,
            "Invalid request",
        ));
    }
    let id = id?.clone(); // Notifications have no reply.
    let method = method.expect("method validated");
    let params = &request["params"];
    let metadata = &params["_meta"];
    let current = method == "server/discover"
        || metadata.get(PROTOCOL_VERSION).is_some()
        || metadata.get(CLIENT_CAPABILITIES).is_some();
    if current {
        let Some(version) = metadata[PROTOCOL_VERSION].as_str() else {
            return Some(error(
                id,
                -32602,
                "Expected a protocol version in params._meta",
            ));
        };
        if version != PROTOCOL {
            return Some(json!({"jsonrpc": "2.0", "id": id, "error": {
                "code": -32022, "message": "Unsupported protocol version",
                "data": {"supported": supported_versions(), "requested": version}
            }}));
        }
        if !metadata[CLIENT_CAPABILITIES].is_object() {
            return Some(error(
                id,
                -32602,
                "Expected client capabilities in params._meta",
            ));
        }
    } else if method == "initialize" {
        let Some(requested) = params["protocolVersion"].as_str() else {
            return Some(error(id, -32602, "Expected a protocolVersion"));
        };
        let version = LEGACY_VERSIONS
            .iter()
            .copied()
            .find(|version| *version == requested)
            .unwrap_or(LEGACY_PROTOCOL);
        *legacy_version = Some(version);
        return Some(success(
            id,
            json!({
                "protocolVersion": version, "serverInfo": server_info(),
                "capabilities": {"tools": {}}, "instructions": INSTRUCTIONS
            }),
        ));
    } else if method == "ping" {
        return Some(success(id, json!({})));
    } else if legacy_version.is_none() {
        return Some(error(
            id,
            -32602,
            "Initialize MCP or supply per-request protocol metadata",
        ));
    }

    let mut result = match method {
        "server/discover" => json!({
            "supportedVersions": supported_versions(),
            "capabilities": {"tools": {}}, "instructions": INSTRUCTIONS
        }),
        "tools/list" if current && params.get("cursor").is_some() => {
            return Some(error(id, -32602, "Invalid cursor"));
        }
        "tools/list" => json!({"tools": tools::list()}),
        "tools/call" => {
            let Some(name) = params["name"].as_str() else {
                return Some(error(id, -32602, "Expected a tool name"));
            };
            if !tools::NAMES.contains(&name) {
                return Some(error(id, -32602, "Unknown Underglow tool"));
            }
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            if current && !arguments.is_object() {
                return Some(error(id, -32602, "Expected tool arguments to be an object"));
            }
            match tools.call(name, arguments) {
                Ok(result) => result,
                Err(failure) => tool_error(&failure),
            }
        }
        _ => return Some(error(id, -32601, "Method not found")),
    };
    if current {
        result["resultType"] = json!("complete");
        result["_meta"] = json!({SERVER_INFO: server_info()});
        if matches!(method, "server/discover" | "tools/list") {
            result["ttlMs"] = json!(CATALOG_TTL_MS);
            result["cacheScope"] = json!("public");
        }
    } else if matches!(*legacy_version, Some("2024-11-05" | "2025-03-26")) {
        // Earlier clients get the same tool data through the text content block.
        result
            .as_object_mut()
            .expect("MCP result object")
            .remove("structuredContent");
    }
    Some(success(id, result))
}

fn tool_error(failure: &str) -> Value {
    json!({"isError": true, "content": [{"type": "text", "text": failure}]})
}

fn supported_versions() -> Vec<&'static str> {
    std::iter::once(PROTOCOL).chain(LEGACY_VERSIONS).collect()
}

fn server_info() -> Value {
    json!({"name": "underglow", "version": env!("CARGO_PKG_VERSION")})
}

fn success(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn error(id: Value, code: i32, message: &str) -> Value {
    let mut response = json!({"jsonrpc": "2.0", "error": {"code": code, "message": message}});
    if !id.is_null() {
        response["id"] = id;
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_discovery_and_tools_require_metadata_on_each_request() {
        let mut tools = tools::Session::new(Default::default());
        let mut legacy = None;
        let mut request = |method: &str, params: Value| {
            dispatch(
                &mut tools,
                &mut legacy,
                json!({"jsonrpc": "2.0", "id": "request", "method": method, "params": params}),
            )
            .unwrap()
        };
        let metadata = json!({PROTOCOL_VERSION: PROTOCOL, CLIENT_CAPABILITIES: {}});
        // Discovery is optional, so listing tools is also valid as the first request.
        for method in ["tools/list", "server/discover"] {
            let response = request(method, json!({"_meta": metadata}));
            assert_eq!(response["id"], "request");
            let result = &response["result"];
            assert_eq!(result["resultType"], "complete");
            assert_eq!(result["_meta"][SERVER_INFO], server_info());
            assert_eq!(result["ttlMs"], CATALOG_TTL_MS);
            assert_eq!(result["cacheScope"], "public");
            if method == "tools/list" {
                assert_eq!(result["tools"], json!(tools::list()));
            } else {
                assert_eq!(result["supportedVersions"], json!(supported_versions()));
                assert_eq!(result["capabilities"], json!({"tools": {}}));
                assert_eq!(result["instructions"], INSTRUCTIONS);
            }
        }
        let result = request(
            "tools/call",
            json!({"_meta": metadata, "name": "get_capabilities"}),
        );
        assert_eq!(result["result"]["resultType"], "complete");
        assert_eq!(result["result"]["structuredContent"]["layout"], "80HE ANSI");

        let unsupported = "2099-01-01";
        let mismatch = request(
            "tools/list",
            json!({"_meta": {
                PROTOCOL_VERSION: unsupported, CLIENT_CAPABILITIES: {}
            }}),
        );
        assert_eq!(mismatch["error"]["code"], -32022);
        assert_eq!(
            mismatch["error"]["data"],
            json!({
                "supported": supported_versions(), "requested": unsupported
            })
        );
        assert_eq!(request("tools/list", json!({}))["error"]["code"], -32602);
        for params in [
            json!({"_meta": {CLIENT_CAPABILITIES: {}}}),
            json!({"_meta": {PROTOCOL_VERSION: PROTOCOL}}),
            json!({"_meta": {PROTOCOL_VERSION: PROTOCOL, CLIENT_CAPABILITIES: []}}),
        ] {
            assert_eq!(request("tools/list", params)["error"]["code"], -32602);
        }
        assert_eq!(
            request("ping", json!({"_meta": metadata}))["error"]["code"],
            -32601
        );
        let malformed = request(
            "tools/call",
            json!({
                "_meta": metadata, "name": "save_setup_copy", "arguments": []
            }),
        );
        assert_eq!(malformed["error"]["code"], -32602);

        // The handshake path still works and uses the historical result shape.
        let init = request("initialize", json!({"protocolVersion": LEGACY_PROTOCOL}));
        assert_eq!(init["result"]["protocolVersion"], LEGACY_PROTOCOL);
        assert_eq!(request("ping", json!({}))["result"], json!({}));
        let list = request("tools/list", json!({}));
        assert_eq!(list["result"], json!({"tools": tools::list()}));
        assert_eq!(
            request("tools/list", json!({"_meta": metadata}))["result"]["resultType"],
            "complete"
        );
    }

    #[test]
    fn invalid_envelopes_preserve_only_valid_request_ids() {
        let mut tools = tools::Session::new(Default::default());
        let mut legacy = None;
        for id in [json!("known"), Value::Null] {
            let response =
                dispatch(&mut tools, &mut legacy, json!({"jsonrpc": "2.0", "id": id})).unwrap();
            assert_eq!(response["error"]["code"], -32600);
            if id.is_null() {
                assert!(response.get("id").is_none());
            } else {
                assert_eq!(response["id"], id);
            }
        }
    }

    #[test]
    fn clients_get_the_same_text_data_with_or_without_structured_content() {
        for version in LEGACY_VERSIONS {
            let mut tools = tools::Session::new(Default::default());
            let mut protocol = None;
            let init = dispatch(
                &mut tools,
                &mut protocol,
                json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                       "params": {"protocolVersion": version}}),
            )
            .unwrap();
            assert_eq!(init["result"]["protocolVersion"], version);
            assert!(
                dispatch(
                    &mut tools,
                    &mut protocol,
                    json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
                )
                .is_none()
            );
            let call = dispatch(
                &mut tools,
                &mut protocol,
                json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                       "params": {"name": "get_capabilities"}}),
            )
            .unwrap();
            let result = &call["result"];
            let text: Value =
                serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
            assert_eq!(text["layout"], "80HE ANSI");
            if version >= "2025-06-18" {
                assert_eq!(result["structuredContent"], text);
            } else {
                assert!(result.get("structuredContent").is_none());
            }
        }
    }

    #[test]
    fn inspection_returns_layers_when_the_full_document_is_incompatible() {
        use std::fs;
        use std::io::BufReader;
        use std::os::unix::net::UnixListener;
        use underglow::control::{Action, Request, SCHEMA_VERSION};

        let dir = std::path::PathBuf::from(format!("/tmp/ug-mcp-inventory-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let listener = UnixListener::bind(dir.join("control.sock")).unwrap();
        let engine = std::thread::spawn(move || {
            let mut document: Value =
                serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
            document["layers"].as_array_mut().unwrap().push(json!({
                "id": "future", "name": "Future renderer", "enabled": false,
                "renderer": {"kind": "future-renderer"}, "target": {"kind": "whole"}
            }));
            let response = json!({"ok": true, "status": {"schema_version": SCHEMA_VERSION},
                "library": {"revision": 3, "current_id": "cpu-meter", "setups": [],
                            "document": document}});
            for stream in listener.incoming().take(2) {
                let mut stream = stream.unwrap();
                let mut line = String::new();
                BufReader::new(&mut stream).read_line(&mut line).unwrap();
                let request: Request = serde_json::from_str(&line).unwrap();
                assert!(matches!(request.action, Action::LibraryGet { id } if id == "cpu-meter"));
                send(&mut stream, &response).unwrap();
            }
        });
        let mut session = tools::Session::new(dir.clone());
        let mut call = |name, arguments| {
            dispatch(
                &mut session,
                &mut None,
                json!({
                    "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
                        "_meta": {PROTOCOL_VERSION: PROTOCOL, CLIENT_CAPABILITIES: {}},
                        "name": name, "arguments": arguments
                    }
                }),
            )
            .unwrap()
        };
        let inspected = call("get_setup", json!({"setup_id": "cpu-meter"}));
        let proposal = call(
            "propose_edit",
            json!({"setup_id": "cpu-meter",
                "revision_token": "cpu-meter:3:0", "edits": [{"layer_id": "meter", "brightness": 50}]
            }),
        );
        engine.join().unwrap();
        fs::remove_dir_all(dir).unwrap();

        let data = &inspected["result"]["structuredContent"];
        assert_eq!(data["layers"][0]["layer_id"], "meter", "{inspected}");
        assert_eq!(
            data["layers"][1],
            json!({"layer_id": "future", "name": "Future renderer",
            "enabled": false, "kind": "future-renderer", "target": {"kind": "whole"}})
        );
        assert_eq!(data["meters"], json!([]));
        assert!(data.get("revision_token").is_none());
        assert!(data["edit_unavailable_reason"].is_string());
        assert_eq!(proposal["result"]["isError"], true);
        assert_eq!(
            proposal["result"]["content"][0]["text"],
            data["edit_unavailable_reason"]
        );
    }

    #[test]
    fn delete_setup_surfaces_an_engine_revision_conflict() {
        use std::fs;
        use std::io::BufReader;
        use std::os::unix::net::UnixListener;
        use underglow::control::{Action, Request, SCHEMA_VERSION};
        use underglow::setup_library::LibraryMutation;

        let dir = std::path::PathBuf::from(format!("/tmp/ug-mcp-delete-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let listener = UnixListener::bind(dir.join("control.sock")).unwrap();
        let conflict = "setup library revision conflict; refresh and retry";
        let engine = std::thread::spawn(move || {
            let receive = || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(&mut stream).read_line(&mut line).unwrap();
                (
                    stream,
                    serde_json::from_str::<Request>(&line).unwrap().action,
                )
            };
            let (mut stream, action) = receive();
            assert!(matches!(action, Action::LibraryList));
            send(
                &mut stream,
                &json!({
                    "ok": true, "status": {"schema_version": SCHEMA_VERSION},
                    "library": {"revision": 17, "current_id": "active", "setups": [
                        {"id": "active", "name": "Active", "layers": 1},
                        {"id": "inactive", "name": "Inactive", "layers": 1}
                    ], "document": null}
                }),
            )
            .unwrap();

            // A concurrent switch changes the revision after the list response.
            let (mut stream, action) = receive();
            assert!(matches!(action, Action::LibraryUpdate {
                expected_revision: 17, mutation: LibraryMutation::Delete { id }
            } if id == "inactive"));
            send(
                &mut stream,
                &json!({
                    "ok": false, "status": {"schema_version": SCHEMA_VERSION}, "error": conflict
                }),
            )
            .unwrap();
        });
        let response = dispatch(
            &mut tools::Session::new(dir.clone()),
            &mut None,
            json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
                    "_meta": {PROTOCOL_VERSION: PROTOCOL, CLIENT_CAPABILITIES: {}},
                    "name": "delete_setup", "arguments": {"setup_id": "inactive"}
                }
            }),
        )
        .unwrap();
        assert_eq!(response["result"]["isError"], true, "{response}");
        assert_eq!(response["result"]["content"][0]["text"], conflict);
        engine.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
}
