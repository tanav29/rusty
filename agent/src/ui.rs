use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use colored::Colorize;
use crossterm::cursor::MoveToColumn;
use crossterm::execute;
use crossterm::terminal::{Clear, ClearType};

pub(crate) struct Spinner {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Spinner {
    pub(crate) fn start(label: impl Into<String>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let label = label.into();

        let handle = thread::spawn(move || {
            let frames = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
            let mut stderr = io::stderr();
            let mut index = 0;

            while !flag.load(Ordering::Relaxed) {
                let _ = execute!(stderr, MoveToColumn(0), Clear(ClearType::CurrentLine));
                let _ = write!(stderr, "{} {label}", frames[index % frames.len()]);
                let _ = stderr.flush();
                index += 1;
                thread::sleep(Duration::from_millis(80));
            }

            let _ = execute!(stderr, MoveToColumn(0), Clear(ClearType::CurrentLine));
            let _ = stderr.flush();
        });

        Self {
            stop,
            handle: Some(handle),
        }
    }

    pub(crate) fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Spinner {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Renders streamed markdown line by line as it arrives.
pub(crate) struct Markdown {
    buffer: String,
    in_code: bool,
}

impl Markdown {
    pub(crate) fn new() -> Self {
        Self {
            buffer: String::new(),
            in_code: false,
        }
    }

    /// Feed a streamed chunk; complete lines are formatted and printed immediately.
    pub(crate) fn push(&mut self, text: &str) {
        self.buffer.push_str(text);
        while let Some(index) = self.buffer.find('\n') {
            let line: String = self.buffer.drain(..=index).collect();
            self.print_line(&line);
        }
    }

    /// Flush any text that did not end with a newline.
    pub(crate) fn finish(&mut self) {
        if !self.buffer.is_empty() {
            let line = std::mem::take(&mut self.buffer);
            self.print_line(&line);
        }
        let _ = io::stdout().flush();
    }

    fn print_line(&mut self, line: &str) {
        let line = line.trim_end_matches(['\n', '\r']);
        let trimmed = line.trim_start();

        if trimmed.starts_with("```") {
            self.in_code = !self.in_code;
            println!("{}", trimmed.dimmed());
            return;
        }

        if self.in_code {
            println!("{}", format!("  {line}").cyan());
            return;
        }

        let rendered = if let Some(rest) = trimmed.strip_prefix("### ") {
            rest.bold().to_string()
        } else if let Some(rest) = trimmed.strip_prefix("## ") {
            rest.bold().to_string()
        } else if let Some(rest) = trimmed.strip_prefix("# ") {
            rest.bold().underline().to_string()
        } else if matches!(trimmed, "---" | "***" | "___") {
            "─".repeat(40).dimmed().to_string()
        } else if let Some(rest) = trimmed.strip_prefix("> ") {
            format!("{} {}", "│".dimmed(), render_inline(rest).dimmed())
        } else if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            format!("  {} {}", "•".cyan(), render_inline(rest))
        } else {
            render_inline(line)
        };

        println!("{rendered}");
        let _ = io::stdout().flush();
    }
}

fn render_inline(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;

    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("**") {
            if let Some(end) = after.find("**") {
                out.push_str(&after[..end].bold().to_string());
                rest = &after[end + 2..];
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix("__") {
            if let Some(end) = after.find("__") {
                out.push_str(&after[..end].bold().to_string());
                rest = &after[end + 2..];
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix('`') {
            if let Some(end) = after.find('`') {
                out.push_str(&after[..end].cyan().to_string());
                rest = &after[end + 1..];
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix("~~") {
            if let Some(end) = after.find("~~") {
                out.push_str(&after[..end].dimmed().to_string());
                rest = &after[end + 2..];
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix('*') {
            if let Some(end) = after.find('*') {
                out.push_str(&after[..end].italic().to_string());
                rest = &after[end + 1..];
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix('_') {
            if let Some(end) = after.find('_') {
                out.push_str(&after[..end].italic().to_string());
                rest = &after[end + 1..];
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix('[') {
            if let Some(close) = after.find("](") {
                if let Some(end) = after[close + 2..].find(')') {
                    let label = &after[..close];
                    let url = &after[close + 2..close + 2 + end];
                    out.push_str(&format!("{} ({})", label.bold(), url.dimmed()));
                    rest = &after[close + 2 + end + 1..];
                    continue;
                }
            }
        }

        let c = rest.chars().next().unwrap();
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }

    out
}
