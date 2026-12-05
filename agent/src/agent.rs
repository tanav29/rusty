use std::path::Path;

use colored::Colorize;
use serde_json::{Value, json};

use crate::tools::{execute_tool, get_tools};
use crate::ui::{Markdown, Spinner};

pub(crate) async fn run_agent(
    messages: &mut Vec<Value>,
    working_directory: &Path,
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
            let result = execute_tool(function_name, &args, working_directory).await;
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

            // Print a single-line summary of the call: the command for run_command,
            // the path for file tools, the query for search and the url for fetch_url.
            let prefix = format!("• {name}");
            let width = crossterm::terminal::size()
                .map(|(cols, _)| cols as usize)
                .unwrap_or(120);
            let available = width
                .saturating_sub(function_name.chars().count() + 4)
                .max(16);
            let detail = truncate_line(&tool_detail(function_name, &args), available);

            if detail.is_empty() {
                println!("{prefix}");
            } else {
                println!("{prefix} ({detail})");
            }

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

/// Pick the argument that best describes a tool call and flatten it to one line.
fn tool_detail(name: &str, args: &Value) -> String {
    let keys: &[&str] = match name {
        "run_command" => &["command"],
        "read_file" | "write_file" | "edit_file" => &["path", "name"],
        "fetch_url" => &["url"],
        "search_web" => &["query"],
        _ => &["command", "path", "url", "query", "name"],
    };

    let text = keys
        .iter()
        .find_map(|key| args.get(*key).and_then(Value::as_str))
        .unwrap_or("");

    // Commands and file paths are relative to the directory the CLI was started in.
    let text = if matches!(name, "fetch_url" | "search_web") {
        text.to_string()
    } else {
        relativize(text)
    };

    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Show paths relative to the directory the CLI was started in, so callers see
/// `src/main.rs` instead of an absolute path under the current working directory.
fn relativize(text: &str) -> String {
    let Ok(cwd) = std::env::current_dir() else {
        return text.to_string();
    };
    let native = cwd.to_string_lossy().to_string();
    let mut prefixes = vec![native.clone(), native.replace('\\', "/")];
    prefixes.sort();
    prefixes.dedup();

    let mut out = text.to_string();
    for prefix in &prefixes {
        if prefix.is_empty() {
            continue;
        }
        // Drop the separator too, so the remainder is already relative.
        out = out
            .replace(&format!("{prefix}/"), "")
            .replace(&format!("{prefix}\\"), "");
        // A bare reference to the directory itself becomes ".".
        out = out.replace(prefix.as_str(), ".");
    }
    out
}

/// Cap a string to `max_chars`, appending an ellipsis when it is shortened.
fn truncate_line(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }

    let mut truncated: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    truncated.push('…');
    truncated
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relativizes_file_paths() {
        let cwd = std::env::current_dir().unwrap();
        let path = cwd.join("src").join("main.rs");
        let detail = tool_detail("read_file", &json!({ "path": path.to_string_lossy() }));
        let expected = format!("src{}main.rs", std::path::MAIN_SEPARATOR);
        assert_eq!(detail, expected);
    }

    #[test]
    fn relativizes_commands() {
        let cwd = std::env::current_dir().unwrap();
        let command = format!("cd {} && cargo test", cwd.display());
        let detail = tool_detail("run_command", &json!({ "command": command }));
        assert_eq!(detail, "cd . && cargo test");
    }

    #[test]
    fn leaves_urls_and_queries_untouched() {
        let url = "https://example.com/a?b=c";
        assert_eq!(tool_detail("fetch_url", &json!({ "url": url })), url);

        let query = "rust async runtime";
        assert_eq!(tool_detail("search_web", &json!({ "query": query })), query);
    }
}
