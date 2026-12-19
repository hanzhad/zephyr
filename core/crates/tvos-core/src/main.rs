use clap::Parser;
use tracing_subscriber::EnvFilter;
use tvos_core::{Cli, run_daemon, run_smoke_e2e};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    let result = if cli.smoke_e2e {
        run_smoke_e2e(cli).await
    } else {
        run_daemon(cli).await
    };

    if let Err(err) = result {
        tracing::error!(error = %err, "tvos-core exited with error");
        std::process::exit(1);
    }
}
