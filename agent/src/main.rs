mod agent;
mod tools;
mod ui;

use std::io::{self, Write};

use agent::run_agent;
use crossterm::cursor::MoveToColumn;
use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, read};
use crossterm::execute;
use crossterm::terminal::{Clear, ClearType, disable_raw_mode, enable_raw_mode};
use serde_json::{Value, json};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let working_directory = std::env::current_dir()?;
    let system_prompt = format!(
        "You are a helpful assistant. Use tools when needed.\n\
         Operating system: {os}\n\
         Command shell: {shell}\n\
         Current working directory: {directory}\n\
         Write run_command commands using this shell's syntax. Each command starts in the working directory above. Relative file paths are resolved from that directory.",
        os = std::env::consts::OS,
        shell = tools::COMMAND_SHELL,
        directory = working_directory.display(),
    );
    let mut messages: Vec<Value> = vec![json!({"role": "system", "content": system_prompt})];

    loop {
        println!();
        let query = match read_input("> ")? {
            Some(query) => query,
            None => break,
        };

        let query = query.trim();
        if query.is_empty() {
            break;
        }
        println!();

        messages.push(json!({"role": "user", "content": query}));

        match run_agent(&mut messages, &working_directory).await {
            Ok(answer) => {
                if !answer.is_empty() {
                    print_message(&answer);
                }
            }
            Err(err) => eprintln!("error: {err}"),
        }
    }

    Ok(())
}

fn print_message(message: &str) {
    for line in message.lines() {
        println!("{line}");
        let _ = io::stdout().flush();
    }
}

fn read_input(prompt: &str) -> io::Result<Option<String>> {
    enable_raw_mode()?;
    let result = read_input_raw(prompt);
    let _ = disable_raw_mode();
    result
}

fn read_input_raw(prompt: &str) -> io::Result<Option<String>> {
    let mut stdout = io::stdout();
    let mut chars: Vec<char> = Vec::new();
    let mut cursor = 0;

    draw_input(&mut stdout, prompt, &chars, cursor)?;

    loop {
        let Event::Key(key) = read()? else {
            continue;
        };

        if key.kind != KeyEventKind::Press {
            continue;
        }

        match key.code {
            KeyCode::Enter => {
                write!(stdout, "\r\n")?;
                stdout.flush()?;
                return Ok(Some(chars.into_iter().collect()));
            }
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                write!(stdout, "\r\n")?;
                stdout.flush()?;
                return Ok(None);
            }
            KeyCode::Char(c) => {
                chars.insert(cursor, c);
                cursor += 1;
            }
            KeyCode::Backspace => {
                if cursor > 0 {
                    cursor -= 1;
                    chars.remove(cursor);
                }
            }
            KeyCode::Delete => {
                if cursor < chars.len() {
                    chars.remove(cursor);
                }
            }
            KeyCode::Left => cursor = cursor.saturating_sub(1),
            KeyCode::Right => {
                if cursor < chars.len() {
                    cursor += 1;
                }
            }
            KeyCode::Home => cursor = 0,
            KeyCode::End => cursor = chars.len(),
            _ => continue,
        }

        draw_input(&mut stdout, prompt, &chars, cursor)?;
    }
}

fn draw_input(
    stdout: &mut io::Stdout,
    prompt: &str,
    chars: &[char],
    cursor: usize,
) -> io::Result<()> {
    execute!(stdout, MoveToColumn(0), Clear(ClearType::CurrentLine))?;
    write!(stdout, "{prompt}")?;
    for &c in chars {
        write!(stdout, "{c}")?;
    }
    execute!(
        stdout,
        MoveToColumn((prompt.chars().count() + cursor) as u16)
    )?;
    stdout.flush()
}
