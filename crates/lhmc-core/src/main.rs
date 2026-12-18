use anyhow::Result;
use clap::Parser;
use lhmc_core::config::CliArgs;
use lhmc_core::log_store::{init_tracing, LogStore};
use lhmc_core::server::run_headless;

#[tokio::main]
async fn main() -> Result<()> {
    let log_store = LogStore::new(None);
    init_tracing(log_store, true);

    let cli = CliArgs::parse();
    run_headless(cli).await
}
