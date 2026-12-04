use colored::Colorize;
use serde_json::{Value, json};

use crate::tools::{execute_tool, get_tools};
use crate::ui::Spinner;

pub(crate) async fn run_agent(
    messages: &mut Vec<Value>,
) -> Result<String, Box<dyn std::error::Error>> {
    let client = reqwest::Client::new();
    let api_key = std::env::var("OPENAI_API_KEY").unwrap_or_else(|_| "local".to_string());

    let max_iterations = 20; // loop count

    for _iteration in 0..max_iterations {
        // Call the LLM
        let spinner = Spinner::start("thinking");
        let response = client
            .post("http://localhost:9931/v1/chat/completions")
            .bearer_auth(&api_key)
            .json(&json!({
                "model": "ggml-org/gemma-4-E2B-it-GGUF:Q8_0",
                "messages": messages,
                "tools": get_tools(),
                "tool_choice": "auto",
            }))
            .send()
            .await?;

        let status = response.status();
        let response = response.json::<Value>().await?;
        spinner.stop();

        if !status.is_success() {
            let detail = response["error"]["message"]
                .as_str()
                .or_else(|| response["error"].as_str())
                .map(str::to_owned)
                .unwrap_or_else(|| response.to_string());
            return Err(format!("API request failed ({status}): {detail}").into());
        }

        let choice = response["choices"]
            .get(0)
            .ok_or("API response contained no choices")?;
        let message = &choice["message"];

        // Add the assistant's response to history
        messages.push(message.clone());

        // If there are no tool calls, we're done
        let tool_calls = message["tool_calls"].as_array();
        if tool_calls.is_none_or(|calls| calls.is_empty()) {
            let content = message["content"].as_str().unwrap_or("").to_string();
            return Ok(content);
        }

        // Execute tool calls
        for tool_call in tool_calls.unwrap() {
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
