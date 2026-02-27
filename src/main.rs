use anyhow::Result;
use clap::Parser;
use opencrabs::{cli, logging};
use std::panic;
use std::process;
use tokio::sync::broadcast;

#[tokio::main]
async fn main() -> Result<()> {
    // Set up panic handler for graceful recovery
    let (panic_tx, _panic_rx) = broadcast::channel::<String>(1);
    
    // Store the original panic hook
    let original_hook = panic::take_hook();
    
    // Set up our custom panic handler
    panic::set_hook(Box::new(move |panic_info| {
        let message = if let Some(s) = panic_info.payload().downcast_ref::<&str>() {
            s.to_string()
        } else if let Some(s) = panic_info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "Unknown panic".to_string()
        };
        
        let location = if let Some(loc) = panic_info.location() {
            format!("{}:{}:{}", loc.file(), loc.line(), loc.column())
        } else {
            "unknown location".to_string()
        };
        
        // Log the panic
        eprintln!("[PANIC] {} at {}", message, location);
        
        // Try to send panic notification (non-blocking)
        let _ = panic_tx.send(format!("[PANIC] {} at {}", message, location));
        
        // Call the original hook (logs to file)
        original_hook(panic_info);
        
        // Give logging a moment to flush
        std::thread::sleep(std::time::Duration::from_millis(100));
        
        // Exit with error code to trigger restart
        process::exit(1);
    }));

    // Install rustls crypto provider before any TLS connections (Slack Socket Mode)
    #[cfg(feature = "slack")]
    let _ = rustls::crypto::ring::default_provider().install_default();

    // Parse CLI arguments first to check for debug flag
    let cli_args = cli::Cli::parse();

    // Initialize logging based on --debug flag
    let mut log_config = logging::LogConfig::new().with_debug_mode(cli_args.debug);

    // Custom log directory from env
    if let Ok(log_dir) = std::env::var("DEBUG_LOGS_LOCATION") {
        log_config = log_config.with_log_dir(std::path::PathBuf::from(log_dir));
    }

    let _guard = logging::init_logging(log_config)
        .map_err(|e| anyhow::anyhow!("Failed to initialize logging: {}", e))?;

    tracing::info!("OpenCrabs starting up...");

    // Clean up old log files (keep last 7 days)
    if cli_args.debug
        && let Ok(removed) = logging::cleanup_old_logs(7)
        && removed > 0
    {
        tracing::info!("🧹 Cleaned up {} old log file(s)", removed);
    }

    // Run CLI application
    let result = cli::run().await;

    // Force exit — spawn_blocking tasks (embedding backfill) may still be running
    // and would prevent the tokio runtime from shutting down cleanly
    std::process::exit(if result.is_ok() { 0 } else { 1 });
}
