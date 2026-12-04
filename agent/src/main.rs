mod agent;
mod tools;

use std::io::{self, Write};

use agent::run_agent;
use serde_json::{Value, json};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut messages: Vec<Value> = vec![
        json!({"role": "system", "content": "You are a helpful assistant. Use tools when needed."}),
    ];

    loop {
        let mut query = String::new();

        print!("\n> ");
        io::stdout().flush().expect("failed to flush stdout");

        if io::stdin()
            .read_line(&mut query)
            .expect("failed to readline")
            == 0
        {
            break;
        }

        let query = query.trim();
        if query.is_empty() {
            break;
        }
        print!("\n");

        messages.push(json!({"role": "user", "content": query}));

        match run_agent(&mut messages).await {
            Ok(answer) => {
                if !answer.is_empty() {
                    println!("{answer}");
                }
            }
            Err(err) => eprintln!("error: {err}"),
        }
    }

    Ok(())
}
