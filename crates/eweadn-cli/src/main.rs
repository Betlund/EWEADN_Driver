//! `eweadn` — command line client for the EWEADN X87 Linux driver.

mod cli;
mod client;
mod commands;
mod names;
mod output;

use clap::Parser;

fn main() {
    // Behave like standard Unix tools when stdout is a pipe that closes early
    // (`eweadn status | head`): die from SIGPIPE instead of panicking on EPIPE.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let cli = cli::Cli::parse();
    let context = commands::Context::new(&cli);
    if let Err(error) = commands::dispatch(&context, cli.command) {
        let message = error.to_string();
        if context.output.json {
            let payload = serde_json::json!({ "error": message });
            println!("{}", serde_json::to_string(&payload).unwrap_or_default());
            std::process::exit(1);
        }
        context.output.error(&message);
        std::process::exit(1);
    }
}
