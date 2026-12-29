use agentdesk_core::{Desk, Request};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let directory = PathBuf::from(args.next().ok_or("fixture state directory required")?);
    let locale = args.next().unwrap_or_default();
    let mut desk = Desk::load(&directory, &locale.to_string_lossy())
        .map_err(|error| format!("fixture state: {error:?}"))?;
    let mut stdout = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let request: Request = serde_json::from_str(&line?)?;
        serde_json::to_writer(&mut stdout, &desk.dispatch(request))?;
        stdout.write_all(b"\n")?;
        stdout.flush()?;
    }
    Ok(())
}
