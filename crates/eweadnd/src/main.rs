//! `eweadnd` — EWEADN X87 driver daemon.

use std::time::Duration;

use clap::Parser;
use eweadnd::args::Args;
use eweadnd::daemon::{start, StartOptions};

fn main() {
    let args = Args::parse();
    if let Err(error) = run(args) {
        eprintln!("eweadnd: {error}");
        std::process::exit(1);
    }
}

fn run(args: Args) -> Result<(), Box<dyn std::error::Error>> {
    let filter = tracing_subscriber::EnvFilter::try_new(&args.log)
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_timer(eweadnd::sys::LocalTime)
        .compact()
        .init();

    let http = args.http_port_mode()?;
    let socket_path = args
        .socket
        .clone()
        .unwrap_or_else(eweadn_config::paths::default_socket_path);
    let config_path = args
        .config
        .clone()
        .unwrap_or_else(eweadn_config::paths::config_path);

    eweadnd::sys::install_signal_handlers();
    tracing::info!(
        version = eweadnd::VERSION,
        mock = args.mock,
        socket = %socket_path.display(),
        config = %config_path.display(),
        "启动 eweadnd"
    );

    let handle = start(StartOptions {
        mock: args.mock,
        socket_path,
        config_path,
        http,
    })?;

    while !handle
        .daemon
        .shutdown
        .load(std::sync::atomic::Ordering::SeqCst)
        && !eweadnd::sys::shutdown_requested()
    {
        std::thread::sleep(Duration::from_millis(200));
    }
    handle.shutdown();
    tracing::info!("eweadnd 已退出");
    Ok(())
}
