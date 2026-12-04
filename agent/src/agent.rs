use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::tools::{execute_tool, get_tools};

#[derive(Serialize, Deserialize)]
struct Message {
    role: String,
    content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

async fn run_agent(goal: &str) -> Result<String, Box<dyn std::error::Error>> {
    let client = reqwest::Client::new();
    let api_key = std::env::var("OPENAI_API_KEY").unwrap_or_else(|_| "hello".to_string());

    let mut messages: Vec<Value> = vec![
        json!({"role": "system", "content": "You are a helpful assistant. Use tools when needed."}),
        json!({"role": "user", "content": goal}),
    ];

    let max_iterations = 10; // loop count

    for iteration in 0..max_iterations {
        // Call the LLM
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
            .await?
            .json::<Value>()
            .await?;

        let choice = &response["choices"][0];
        let message = &choice["message"];
        let finish_reason = choice["finish_reason"].as_str().unwrap_or("");

        // Add the assistant's response to history
        messages.push(message.clone());

        // If no tool calls : we're done
        if finish_reason == "stop" || message["tool_calls"].is_null() {
            let content = message["content"].as_str().unwrap_or("").to_string();
            return Ok(content);
        }

        // Execute tool calls
        let tool_calls = message["tool_calls"].as_array().unwrap();

        for tool_call in tool_calls {
            let tool_call_id = tool_call["id"].as_str().unwrap_or("");
            let function_name = tool_call["function"]["name"].as_str().unwrap_or("");
            let args_str = tool_call["function"]["arguments"].as_str().unwrap_or("{}");
            let args: Value = serde_json::from_str(args_str)?;

            println!(
                "[Iteration {}] Calling tool: {}({:?})",
                iteration + 1,
                function_name,
                args
            );

            let result = execute_tool(function_name, &args);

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
