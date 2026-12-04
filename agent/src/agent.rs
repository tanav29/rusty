use colored::Colorize;
use serde_json::{Value, json};

use crate::tools::{execute_tool, get_tools};
use crate::ui::{Markdown, Spinner};

pub(crate) async fn run_agent(
    messages: &mut Vec<Value>,
) -> Result<String, Box<dyn std::error::Error>> {
    let client = reqwest::Client::new();
    let api_key = std::env::var("OPENAI_API_KEY").unwrap_or_else(|_| "local".to_string());

    let max_iterations = 20; // loop count

    for _iteration in 0..max_iterations {
        // Call the LLM with streaming enabled
        let mut spinner = Some(Spinner::start("thinking"));
        let mut response = client
            .post("http://localhost:9931/v1/chat/completions")
            .bearer_auth(&api_key)
            .json(&json!({
                "model": "ggml-org/gemma-4-E2B-it-GGUF:Q8_0",
                "messages": messages,
                "tools": get_tools(),
                "tool_choice": "auto",
                "stream": true,
            }))
            .send()
            .await?;

        let status = response.status();
        if !status.is_success() {
            if let Some(spinner) = spinner.take() {
                spinner.stop();
            }
            let response = response.json::<Value>().await?;
            let detail = response["error"]["message"]
                .as_str()
                .or_else(|| response["error"].as_str())
                .map(str::to_owned)
                .unwrap_or_else(|| response.to_string());
            return Err(format!("API request failed ({status}): {detail}").into());
        }

        let mut content = String::new();
        let mut tool_calls: Vec<Value> = Vec::new();
        let mut markdown = Markdown::new();
        let mut buffer: Vec<u8> = Vec::new();
        let mut done = false;

        loop {
            let chunk = response.chunk().await?;
            match &chunk {
                Some(bytes) => buffer.extend_from_slice(bytes),
                None => buffer.push(b'\n'),
            }

            while let Some(index) = buffer.iter().position(|&byte| byte == b'\n') {
                let line: Vec<u8> = buffer.drain(..=index).collect();
                let line = String::from_utf8_lossy(&line);
                let Some(data) = line.trim().strip_prefix("data:") else {
                    continue;
                };
                let data = data.trim();
                if data == "[DONE]" {
                    done = true;
                    break;
                }
                let Ok(value) = serde_json::from_str::<Value>(data) else {
                    continue;
                };
                let Some(delta) = value["choices"].get(0).map(|choice| &choice["delta"]) else {
                    continue;
                };

                if let Some(text) = delta["content"].as_str() {
                    if !text.is_empty() {
                        if let Some(spinner) = spinner.take() {
                            spinner.stop();
                        }
                        content.push_str(text);
                        markdown.push(text);
                    }
                }

                if let Some(calls) = delta["tool_calls"].as_array() {
                    for call in calls {
                        let index =
                            call["index"].as_u64().unwrap_or(tool_calls.len() as u64) as usize;
                        while tool_calls.len() <= index {
                            tool_calls.push(json!({
                                "id": "",
                                "type": "function",
                                "function": {"name": "", "arguments": ""},
                            }));
                        }
                        let slot = &mut tool_calls[index];
                        if let Some(id) = call["id"].as_str() {
                            slot["id"] = json!(id);
                        }
                        if let Some(name) = call["function"]["name"].as_str() {
                            slot["function"]["name"] = json!(name);
                        }
                        if let Some(args) = call["function"]["arguments"].as_str() {
                            let existing =
                                slot["function"]["arguments"].as_str().unwrap_or("").to_string();
                            slot["function"]["arguments"] = json!(format!("{existing}{args}"));
                        }
                    }
                }
            }

            if done || chunk.is_none() {
                break;
            }
        }

        markdown.finish();
        if let Some(spinner) = spinner.take() {
            spinner.stop();
        }

        // Add the assistant's response to history
        let mut message = json!({"role": "assistant", "content": content});
        let has_tool_calls = !tool_calls.is_empty();
        if has_tool_calls {
            message["tool_calls"] = Value::Array(tool_calls.clone());
        }
        messages.push(message);

        // If there are no tool calls, we're done (the answer was already streamed)
        if !has_tool_calls {
            return Ok(String::new());
        }

        // Execute tool calls
        for tool_call in &tool_calls {
            let tool_call_id = tool_call["id"].as_str().unwrap_or("");
            let function_name = tool_call["function"]["name"].as_str().unwrap_or("");
            let args_str = tool_call["function"]["arguments"].as_str().unwrap_or("{}");

            let args: Value = match serde_json::from_str(args_str) {
                Ok(args) => args,
                Err(err) => {
                    messages.push(json!({
                        "role": "tool",
                        "tool_call_id": tool_call_id,
                        "content": json!({"error": format!("invalid tool arguments: {err}")}).to_string(),
                    }));
                    continue;
                }
            };

            let spinner = Spinner::start(function_name.to_string());
            let result = execute_tool(function_name, &args).await;
            spinner.stop();

            let failed = serde_json::from_str::<Value>(&result)
                .ok()
                .is_some_and(|value| {
                    value.get("error").is_some()
                        || value
                            .get("exit_code")
                            .and_then(Value::as_i64)
                            .is_some_and(|code| code != 0)
                });
            let name = if failed {
                function_name.red().bold()
            } else {
                function_name.green().bold()
            };

            println!(
                "• {name} ({:?})",
                args, // on the few options like query, command, path
            );

            // Add tool result to message history
            messages.push(json!({
                "role": "tool",
                "tool_call_id": tool_call_id,
                "content": result,
            }));
        }
    }

    Err("Agent exceeded maximum iterations".into())
}
