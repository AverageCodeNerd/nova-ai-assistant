//! Request bodies and response parsing for tool calling, one pair per API.
//!
//! These are pure functions so the wire formats can be tested without a
//! server. The providers send the bodies in their `chat_with_tools`.

use crate::errors::ProviderError;
use crate::types::{AgentMessage, AgentRole, ToolCall, ToolChatRequest, ToolChatResponse};
use serde_json::{json, Map, Value};

fn require_conversation(request: &ToolChatRequest) -> Result<(), ProviderError> {
    if request.model.trim().is_empty() {
        return Err(ProviderError::InvalidRequest("empty model name".into()));
    }
    if !request
        .messages
        .iter()
        .any(|m| m.role != AgentRole::System)
    {
        return Err(ProviderError::InvalidRequest(
            "a conversation needs at least one user message".into(),
        ));
    }
    Ok(())
}

fn role_name(role: AgentRole) -> &'static str {
    match role {
        AgentRole::System => "system",
        AgentRole::User => "user",
        AgentRole::Assistant => "assistant",
        AgentRole::Tool => "tool",
    }
}

/// Tool arguments must be a JSON object. Models sometimes send nothing or a
/// string; treat those as an empty object or parse the string.
fn arguments_object(value: Option<&Value>) -> Result<Value, ProviderError> {
    match value {
        None | Some(Value::Null) => Ok(Value::Object(Map::new())),
        Some(Value::Object(_)) => Ok(value.cloned().unwrap_or_default()),
        Some(Value::String(text)) if text.trim().is_empty() => Ok(Value::Object(Map::new())),
        Some(Value::String(text)) => match serde_json::from_str::<Value>(text) {
            Ok(parsed @ Value::Object(_)) => Ok(parsed),
            _ => Err(ProviderError::Stream(
                "the model sent tool arguments that are not a JSON object".into(),
            )),
        },
        Some(_) => Err(ProviderError::Stream(
            "the model sent tool arguments that are not a JSON object".into(),
        )),
    }
}

// ---- Ollama (/api/chat) ----

pub fn ollama_body(request: &ToolChatRequest) -> Result<Value, ProviderError> {
    require_conversation(request)?;
    let messages: Vec<Value> = request
        .messages
        .iter()
        .map(|m| {
            let mut out = json!({ "role": role_name(m.role), "content": m.content });
            if !m.tool_calls.is_empty() {
                out["tool_calls"] = m
                    .tool_calls
                    .iter()
                    .map(|c| json!({ "function": { "name": c.name, "arguments": c.arguments } }))
                    .collect();
            }
            out
        })
        .collect();
    let tools: Vec<Value> = request
        .tools
        .iter()
        .map(|t| {
            json!({
                "type": "function",
                "function": {
                    "name": t.name,
                    "description": t.description,
                    "parameters": t.parameters,
                }
            })
        })
        .collect();
    Ok(json!({
        "model": request.model,
        "messages": messages,
        "tools": tools,
        "stream": false,
    }))
}

pub fn parse_ollama(value: &Value) -> Result<ToolChatResponse, ProviderError> {
    if let Some(error) = value.get("error").and_then(Value::as_str) {
        return Err(ProviderError::Stream(error.to_string()));
    }
    let message = value
        .get("message")
        .ok_or_else(|| ProviderError::Stream("reply from Ollama had no message".into()))?;
    let content = message
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let mut tool_calls = Vec::new();
    for (index, call) in message
        .get("tool_calls")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let function = call.get("function").unwrap_or(call);
        let Some(name) = function.get("name").and_then(Value::as_str) else {
            continue;
        };
        // Older Ollama versions send no call id; make one up so results can
        // be matched to calls inside NOVA.
        let id = call
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("call_{index}"));
        tool_calls.push(ToolCall {
            id,
            name: name.to_string(),
            arguments: arguments_object(function.get("arguments"))?,
        });
    }
    Ok(ToolChatResponse {
        content,
        tool_calls,
    })
}

// ---- OpenAI and compatible (/chat/completions) ----

pub fn openai_body(request: &ToolChatRequest) -> Result<Value, ProviderError> {
    require_conversation(request)?;
    let messages: Vec<Value> = request
        .messages
        .iter()
        .map(|m| match m.role {
            AgentRole::Tool => json!({
                "role": "tool",
                "tool_call_id": m.tool_call_id.clone().unwrap_or_default(),
                "content": m.content,
            }),
            AgentRole::Assistant if !m.tool_calls.is_empty() => json!({
                "role": "assistant",
                "content": if m.content.is_empty() { Value::Null } else { Value::String(m.content.clone()) },
                "tool_calls": m.tool_calls.iter().map(|c| json!({
                    "id": c.id,
                    "type": "function",
                    "function": { "name": c.name, "arguments": c.arguments.to_string() },
                })).collect::<Vec<_>>(),
            }),
            role => json!({ "role": role_name(role), "content": m.content }),
        })
        .collect();
    let tools: Vec<Value> = request
        .tools
        .iter()
        .map(|t| {
            json!({
                "type": "function",
                "function": {
                    "name": t.name,
                    "description": t.description,
                    "parameters": t.parameters,
                }
            })
        })
        .collect();
    Ok(json!({
        "model": request.model,
        "messages": messages,
        "tools": tools,
        "stream": false,
    }))
}

pub fn parse_openai(value: &Value) -> Result<ToolChatResponse, ProviderError> {
    if let Some(error) = value.get("error") {
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("provider reported an error");
        return Err(ProviderError::Stream(message.to_string()));
    }
    let message = value
        .pointer("/choices/0/message")
        .ok_or_else(|| ProviderError::Stream("reply from provider had no message".into()))?;
    let content = message
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let mut tool_calls = Vec::new();
    for (index, call) in message
        .get("tool_calls")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let Some(name) = call.pointer("/function/name").and_then(Value::as_str) else {
            continue;
        };
        let id = call
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("call_{index}"));
        tool_calls.push(ToolCall {
            id,
            name: name.to_string(),
            arguments: arguments_object(call.pointer("/function/arguments"))?,
        });
    }
    Ok(ToolChatResponse {
        content,
        tool_calls,
    })
}

// ---- Anthropic (/v1/messages) ----

/// Anthropic needs alternating user/assistant turns. Tool results become
/// `tool_result` blocks in a user turn, and consecutive user-side messages are
/// merged into one turn.
pub fn anthropic_body(request: &ToolChatRequest, max_tokens: u32) -> Result<Value, ProviderError> {
    require_conversation(request)?;
    let system: Vec<&str> = request
        .messages
        .iter()
        .filter(|m| m.role == AgentRole::System)
        .map(|m| m.content.as_str())
        .collect();

    let mut turns: Vec<(&'static str, Vec<Value>)> = Vec::new();
    for m in request
        .messages
        .iter()
        .filter(|m| m.role != AgentRole::System)
    {
        let (role, blocks) = anthropic_blocks(m);
        if blocks.is_empty() {
            continue;
        }
        match turns.last_mut() {
            Some((last, existing)) if *last == role => existing.extend(blocks),
            _ => turns.push((role, blocks)),
        }
    }
    let messages: Vec<Value> = turns
        .into_iter()
        .map(|(role, content)| json!({ "role": role, "content": content }))
        .collect();
    let tools: Vec<Value> = request
        .tools
        .iter()
        .map(|t| {
            json!({
                "name": t.name,
                "description": t.description,
                "input_schema": t.parameters,
            })
        })
        .collect();
    let mut body = json!({
        "model": request.model,
        "max_tokens": max_tokens,
        "messages": messages,
        "tools": tools,
    });
    if !system.is_empty() {
        body["system"] = Value::String(system.join("\n\n"));
    }
    Ok(body)
}

fn anthropic_blocks(m: &AgentMessage) -> (&'static str, Vec<Value>) {
    match m.role {
        AgentRole::Tool => (
            "user",
            vec![json!({
                "type": "tool_result",
                "tool_use_id": m.tool_call_id.clone().unwrap_or_default(),
                "content": m.content,
            })],
        ),
        AgentRole::Assistant => {
            let mut blocks = Vec::new();
            if !m.content.trim().is_empty() {
                blocks.push(json!({ "type": "text", "text": m.content }));
            }
            for c in &m.tool_calls {
                blocks.push(json!({
                    "type": "tool_use",
                    "id": c.id,
                    "name": c.name,
                    "input": c.arguments,
                }));
            }
            ("assistant", blocks)
        }
        _ => {
            if m.content.trim().is_empty() {
                ("user", Vec::new())
            } else {
                ("user", vec![json!({ "type": "text", "text": m.content })])
            }
        }
    }
}

pub fn parse_anthropic(value: &Value) -> Result<ToolChatResponse, ProviderError> {
    if value.get("type").and_then(Value::as_str) == Some("error") {
        let message = value
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or("provider reported an error");
        return Err(ProviderError::Stream(message.to_string()));
    }
    let blocks = value
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| ProviderError::Stream("reply from provider had no content".into()))?;
    let mut text = Vec::new();
    let mut tool_calls = Vec::new();
    for block in blocks {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(t) = block.get("text").and_then(Value::as_str) {
                    text.push(t.to_string());
                }
            }
            Some("tool_use") => {
                let (Some(id), Some(name)) = (
                    block.get("id").and_then(Value::as_str),
                    block.get("name").and_then(Value::as_str),
                ) else {
                    continue;
                };
                tool_calls.push(ToolCall {
                    id: id.to_string(),
                    name: name.to_string(),
                    arguments: arguments_object(block.get("input"))?,
                });
            }
            _ => {}
        }
    }
    Ok(ToolChatResponse {
        content: text.join("\n\n"),
        tool_calls,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ToolSpec;

    fn request() -> ToolChatRequest {
        let call = ToolCall {
            id: "toolu_1".into(),
            name: "read_file".into(),
            arguments: json!({ "path": "/tmp/a.txt" }),
        };
        ToolChatRequest {
            model: "m".into(),
            messages: vec![
                AgentMessage::system("rules"),
                AgentMessage::user("read a.txt"),
                AgentMessage::assistant("", vec![call]),
                AgentMessage::tool_result("toolu_1", "hello"),
            ],
            tools: vec![ToolSpec {
                name: "read_file".into(),
                description: "Read a file".into(),
                parameters: json!({ "type": "object" }),
            }],
        }
    }

    #[test]
    fn ollama_round_trip() {
        let body = ollama_body(&request()).unwrap();
        assert_eq!(body["stream"], false);
        assert_eq!(body["tools"][0]["function"]["name"], "read_file");
        assert_eq!(
            body["messages"][2]["tool_calls"][0]["function"]["arguments"]["path"],
            "/tmp/a.txt"
        );
        assert_eq!(body["messages"][3]["role"], "tool");

        let reply = json!({ "message": { "role": "assistant", "content": "",
            "tool_calls": [{ "function": { "name": "list_directory", "arguments": { "path": "/x" } } }] } });
        let parsed = parse_ollama(&reply).unwrap();
        assert_eq!(parsed.tool_calls.len(), 1);
        assert_eq!(parsed.tool_calls[0].id, "call_0");
        assert_eq!(parsed.tool_calls[0].arguments["path"], "/x");
    }

    #[test]
    fn openai_round_trip() {
        let body = openai_body(&request()).unwrap();
        let assistant = &body["messages"][2];
        assert!(assistant["content"].is_null());
        assert_eq!(assistant["tool_calls"][0]["id"], "toolu_1");
        // OpenAI wants the arguments as a JSON string.
        assert!(assistant["tool_calls"][0]["function"]["arguments"].is_string());
        assert_eq!(body["messages"][3]["tool_call_id"], "toolu_1");

        let reply = json!({ "choices": [{ "message": { "content": null, "tool_calls": [
            { "id": "call_a", "type": "function",
              "function": { "name": "read_file", "arguments": "{\"path\":\"/y\"}" } }
        ] } }] });
        let parsed = parse_openai(&reply).unwrap();
        assert_eq!(parsed.content, "");
        assert_eq!(parsed.tool_calls[0].id, "call_a");
        assert_eq!(parsed.tool_calls[0].arguments["path"], "/y");
    }

    #[test]
    fn openai_rejects_non_object_arguments() {
        let reply = json!({ "choices": [{ "message": { "tool_calls": [
            { "id": "c", "function": { "name": "read_file", "arguments": "[1,2]" } }
        ] } }] });
        assert!(parse_openai(&reply).is_err());
    }

    #[test]
    fn anthropic_round_trip() {
        let body = anthropic_body(&request(), 1024).unwrap();
        assert_eq!(body["system"], "rules");
        assert_eq!(body["tools"][0]["input_schema"]["type"], "object");
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[1]["role"], "assistant");
        assert_eq!(messages[1]["content"][0]["type"], "tool_use");
        assert_eq!(messages[2]["role"], "user");
        assert_eq!(messages[2]["content"][0]["type"], "tool_result");
        assert_eq!(messages[2]["content"][0]["tool_use_id"], "toolu_1");

        let reply = json!({ "type": "message", "content": [
            { "type": "text", "text": "Let me look." },
            { "type": "tool_use", "id": "toolu_2", "name": "stat", "input": { "path": "/z" } }
        ], "stop_reason": "tool_use" });
        let parsed = parse_anthropic(&reply).unwrap();
        assert_eq!(parsed.content, "Let me look.");
        assert_eq!(parsed.tool_calls[0].name, "stat");
    }

    #[test]
    fn anthropic_merges_consecutive_tool_results() {
        let mut req = request();
        req.messages.push(AgentMessage::tool_result("toolu_9", "second"));
        req.messages.push(AgentMessage::user("thanks"));
        let body = anthropic_body(&req, 1024).unwrap();
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[2]["content"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn needs_a_user_message() {
        let req = ToolChatRequest {
            model: "m".into(),
            messages: vec![AgentMessage::system("only system")],
            tools: Vec::new(),
        };
        assert!(ollama_body(&req).is_err());
        assert!(openai_body(&req).is_err());
        assert!(anthropic_body(&req, 10).is_err());
    }
}
