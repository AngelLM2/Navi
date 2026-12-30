//! What Navi gets of an MCP server, pasted as in its settings, and one use of it:
//! `cargo run -p navi-core --example mcp -- 'npx -y some-server' tool '{"name": "value"}'`.

use std::sync::Arc;

use navi_core::tools::ToolSource;
use navi_core::tools::mcp;
use serde_json::Value;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut words = std::env::args().skip(1);
    let pasted = mcp::read_pasted(&words.next().ok_or("which server?")?)?;
    for server in pasted {
        let connected = Arc::new(mcp::connect(&server.name, &server.server, server.values).await?);
        println!("{}: {} tools", server.name, connected.count());
        for tool in connected.tools() {
            println!("  {} — {} ({:?})", tool.name, tool.title, tool.permission);
        }
        while let Some(name) = words.next() {
            let Value::Object(arguments) = serde_json::from_str(&words.next().unwrap_or_else(|| "{}".to_owned()))?
            else {
                return Err("the arguments are a JSON object".into());
            };
            let output = connected.call(&name, arguments).await;
            let end = if output.failed { "failed" } else { "ok" };
            println!("\n== {name}: {end}, {} pictures\n{}", output.pictures.len(), output.text);
        }
    }
    Ok(())
}
