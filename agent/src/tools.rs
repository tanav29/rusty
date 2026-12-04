use serde_json::{Value, json};

// Tool definitions : sent to the LLM as JSON schema
pub(crate) fn get_tools() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "run_command",
                "description": "Run a command.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "command": {"type": "string",  "description": "The command to run."}
                    },
                    "required": ["command"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "search_web",
                "description": "Search the web for information",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string", "description": "Search query"}
                    },
                    "required": ["query"]
                }
            }
        }),
    ]
}

pub(crate) fn execute_tool(name: &str, args: &Value) -> String {
    match name {
        "run_command" => {
            let command = args["command"].as_str().unwrap_or("");
            format!(
                "{{'command': '{}', 'stdout': 'its demo', 'stderr': 'its demo'}}",
                command
            )
        }
        "search_web" => {
            let query = args["query"].as_str().unwrap_or("");
            format!("{{'query': '{}', 'links': 'its demo'}}", query)
        }
        _ => format!("Unknown tool: {}", name),
    }
}
