use std::path::Path;
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use serde_json::{Value, json};

#[cfg(windows)]
pub(crate) const COMMAND_SHELL: &str = "cmd.exe";
#[cfg(not(windows))]
pub(crate) const COMMAND_SHELL: &str = "sh";

const MAX_OUTPUT: usize = 20_000;

// Tool definitions : sent to the LLM as JSON schema
pub(crate) fn get_tools() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "run_command",
                "description": format!("Run a {COMMAND_SHELL} command from the directory where the agent was launched and return its stdout, stderr and exit code."),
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
                "name": "edit_file",
                "description": "Replace the first occurrence of old_text in an existing file with new_text.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string",  "description": "Path of the file to edit."},
                        "old_text": {"type": "string",  "description": "Text to be replaced."},
                        "new_text": {"type": "string",  "description": "Text to replace the old text with."}
                    },
                    "required": ["path", "old_text", "new_text"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "write_file",
                "description": "Create a new file, or overwrite an existing one.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string",  "description": "Path of the file to write."},
                        "text": {"type": "string",  "description": "Text to write to the file."}
                    },
                    "required": ["path", "text"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "read_file",
                "description": "Read a file, optionally limited to a range of lines.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string",  "description": "Path of the file to read."},
                        "start_line": {"type": "integer",  "description": "First line to read (1-based). Defaults to 1."},
                        "end_line": {"type": "integer",  "description": "Last line to read (inclusive). Defaults to the end of the file."}
                    },
                    "required": ["path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "fetch_url",
                "description": "Fetch a webpage and return its text content.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "url": {"type": "string",  "description": "URL to the page."}
                    },
                    "required": ["url"]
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

pub(crate) async fn execute_tool(name: &str, args: &Value, working_directory: &Path) -> String {
    match name {
        "run_command" => run_command(args, working_directory),
        "read_file" => read_file(args),
        "write_file" => write_file(args),
        "edit_file" => edit_file(args),
        "fetch_url" => fetch_url(args).await,
        "search_web" => search_web(args).await,
        _ => error(format!("Unknown tool: {name}")),
    }
}

fn error(message: impl Into<String>) -> String {
    json!({ "error": message.into() }).to_string()
}

fn arg<'a>(args: &'a Value, names: &[&str]) -> Option<&'a str> {
    names
        .iter()
        .find_map(|name| args.get(*name).and_then(Value::as_str))
}

fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }

    let mut truncated: String = text.chars().take(limit).collect();
    truncated.push_str("\n... [output truncated]");
    truncated
}

fn run_command(args: &Value, working_directory: &Path) -> String {
    let command = arg(args, &["command"]).unwrap_or("");
    if command.trim().is_empty() {
        return error("missing required argument: command");
    }

    let mut shell = Command::new(COMMAND_SHELL);
    shell.current_dir(working_directory);

    // cmd.exe uses its own quoting rules. /S removes the outer quotes so
    // the command's inner quotes reach the shell intact. /D disables AutoRun.
    #[cfg(windows)]
    shell
        .args(["/D", "/S", "/C"])
        .raw_arg(format!("\"{command}\""));
    #[cfg(not(windows))]
    shell.args(["-c", command]);

    match shell.output() {
        Ok(output) => json!({
            "command": command,
            "exit_code": output.status.code(),
            "stdout": truncate(&String::from_utf8_lossy(&output.stdout), MAX_OUTPUT),
            "stderr": truncate(&String::from_utf8_lossy(&output.stderr), MAX_OUTPUT),
        })
        .to_string(),
        Err(err) => error(format!(
            "failed to run {COMMAND_SHELL} in {}: {err}",
            working_directory.display()
        )),
    }
}

fn read_file(args: &Value) -> String {
    let Some(path) = arg(args, &["path", "name"]) else {
        return error("missing required argument: path");
    };

    let content = match std::fs::read_to_string(path) {
        Ok(content) => content,
        Err(err) => return error(format!("failed to read {path}: {err}")),
    };

    let start = args["start_line"].as_u64().unwrap_or(1).max(1) as usize;
    let end = args["end_line"]
        .as_u64()
        .map(|line| line as usize)
        .unwrap_or(usize::MAX);

    let selected: Vec<String> = content
        .lines()
        .enumerate()
        .filter(|(index, _)| {
            let line = index + 1;
            line >= start && line <= end
        })
        .map(|(index, line)| format!("{}: {line}", index + 1))
        .collect();

    truncate(&selected.join("\n"), MAX_OUTPUT)
}

fn write_file(args: &Value) -> String {
    let Some(path) = arg(args, &["path", "name"]) else {
        return error("missing required argument: path");
    };
    let text = arg(args, &["text", "content"]).unwrap_or("");

    if let Some(parent) = Path::new(path).parent()
        && !parent.as_os_str().is_empty()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        return error(format!("failed to create {}: {err}", parent.display()));
    }

    match std::fs::write(path, text) {
        Ok(()) => json!({
            "path": path,
            "bytes": text.len(),
            "status": "written",
        })
        .to_string(),
        Err(err) => error(format!("failed to write {path}: {err}")),
    }
}

fn edit_file(args: &Value) -> String {
    let Some(path) = arg(args, &["path", "name"]) else {
        return error("missing required argument: path");
    };
    let Some(old_text) = arg(args, &["old_text"]) else {
        return error("missing required argument: old_text");
    };
    let new_text = arg(args, &["new_text"]).unwrap_or("");

    if old_text.is_empty() {
        return error("old_text must not be empty");
    }

    let content = match std::fs::read_to_string(path) {
        Ok(content) => content,
        Err(err) => return error(format!("failed to read {path}: {err}")),
    };

    let Some(position) = content.find(old_text) else {
        return error(format!("old_text was not found in {path}"));
    };

    let mut updated = String::with_capacity(content.len() + new_text.len());
    updated.push_str(&content[..position]);
    updated.push_str(new_text);
    updated.push_str(&content[position + old_text.len()..]);

    match std::fs::write(path, updated) {
        Ok(()) => json!({
            "path": path,
            "status": "edited",
        })
        .to_string(),
        Err(err) => error(format!("failed to write {path}: {err}")),
    }
}

async fn fetch_url(args: &Value) -> String {
    let Some(url) = arg(args, &["url"]) else {
        return error("missing required argument: url");
    };

    let response = match reqwest::get(url).await {
        Ok(response) => response,
        Err(err) => return error(format!("failed to fetch {url}: {err}")),
    };

    let status = response.status();
    let body = match response.text().await {
        Ok(body) => body,
        Err(err) => return error(format!("failed to read response from {url}: {err}")),
    };

    if !status.is_success() {
        return error(format!(
            "request to {url} failed with status {status}: {}",
            truncate(&body, 500)
        ));
    }

    truncate(&body, MAX_OUTPUT)
}

async fn search_web(args: &Value) -> String {
    let Some(query) = arg(args, &["query"]) else {
        return error("missing required argument: query");
    };

    let response = match reqwest::Client::new()
        .get("https://api.duckduckgo.com/")
        .query(&[
            ("q", query),
            ("format", "json"),
            ("no_html", "1"),
            ("skip_disambig", "1"),
        ])
        .send()
        .await
    {
        Ok(response) => response,
        Err(err) => return error(format!("search failed: {err}")),
    };

    let data: Value = match response.json().await {
        Ok(data) => data,
        Err(err) => return error(format!("invalid search response: {err}")),
    };

    let mut results = Vec::new();

    if let Some(abstract_text) = data["AbstractText"].as_str()
        && !abstract_text.is_empty()
    {
        results.push(json!({
            "title": data["Heading"].as_str().unwrap_or(query),
            "url": data["AbstractURL"].as_str().unwrap_or(""),
            "snippet": abstract_text,
        }));
    }

    collect_topics(&data["RelatedTopics"], &mut results);
    results.truncate(10);

    json!({
        "query": query,
        "results": results,
    })
    .to_string()
}

fn collect_topics(topics: &Value, results: &mut Vec<Value>) {
    let Some(items) = topics.as_array() else {
        return;
    };

    for item in items {
        if let Some(text) = item["Text"].as_str() {
            results.push(json!({
                "title": text,
                "url": item["FirstURL"].as_str().unwrap_or(""),
            }));
        } else if item["Topics"].is_array() {
            collect_topics(&item["Topics"], results);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_path(name: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("agent-test-{unique}-{name}"))
    }

    #[test]
    fn write_read_and_edit_file() {
        let path = temp_path("roundtrip.txt");
        let path_str = path.to_str().unwrap();

        let written = write_file(&json!({"path": path_str, "text": "hello\nworld\n"}));
        assert!(written.contains("\"written\""));

        let read = read_file(&json!({"path": path_str, "start_line": 2, "end_line": 2}));
        assert_eq!(read, "2: world");

        let edited = edit_file(&json!({
            "path": path_str,
            "old_text": "world",
            "new_text": "rust",
        }));
        assert!(edited.contains("\"edited\""));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "hello\nrust\n");

        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn edit_file_reports_missing_text() {
        let path = temp_path("missing.txt");
        let path_str = path.to_str().unwrap();
        std::fs::write(&path, "hello").unwrap();

        let edited = edit_file(&json!({
            "path": path_str,
            "old_text": "nope",
            "new_text": "rust",
        }));
        assert!(edited.contains("old_text was not found"));

        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn run_command_reads_quoted_relative_path_from_working_directory() {
        let directory = temp_path("working directory");
        std::fs::create_dir(&directory).unwrap();
        let file = directory.join("with spaces.txt");
        std::fs::write(&file, "hello\n").unwrap();

        #[cfg(windows)]
        let command = r#"type "with spaces.txt" && exit /b 17"#;
        #[cfg(not(windows))]
        let command = r#"cat "with spaces.txt" && exit 17"#;
        let result = run_command(&json!({"command": command}), &directory);
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(directory).unwrap();

        let result: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(result["exit_code"], 17, "{result}");
        assert_eq!(result["stdout"].as_str().unwrap().trim(), "hello");
    }
}
