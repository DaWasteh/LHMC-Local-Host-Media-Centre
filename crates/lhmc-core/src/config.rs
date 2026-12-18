use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Parser;
use lhmc_db::CreateStorageSource;
use serde::Deserialize;

#[derive(Debug, Parser)]
#[command(
    name = "lhmc-core",
    version,
    about = "LHMC (Local Host Media Centre) — 100% Local-First Universal Media Core Server"
)]
pub struct CliArgs {
    /// Path to optional TOML configuration file
    #[arg(short, long, env = "LHMC_CONFIG", default_value = "lhmc.toml")]
    pub config: PathBuf,

    /// Display name announced via mDNS and shown in clients
    #[arg(long, env = "LHMC_SERVER_NAME")]
    pub server_name: Option<String>,

    /// Interface address to bind (0.0.0.0 exposes to local LAN)
    #[arg(long, env = "LHMC_HOST")]
    pub host: Option<String>,

    /// HTTP API port
    #[arg(short, long, env = "LHMC_PORT")]
    pub port: Option<u16>,

    /// Path to SQLite database file
    #[arg(long, env = "LHMC_DB")]
    pub db: Option<PathBuf>,

    /// Directory for fast local SSD cache (thumbnails, RAW previews, EPUB covers, HLS segments)
    #[arg(long, env = "LHMC_CACHE_DIR")]
    pub cache_dir: Option<PathBuf>,

    /// Disable mDNS/ZeroConf broadcast
    #[arg(long, env = "LHMC_NO_MDNS", default_value_t = false)]
    pub no_mdns: bool,

    /// Disable real-time filesystem watcher
    #[arg(long, env = "LHMC_NO_WATCH", default_value_t = false)]
    pub no_watch: bool,

    /// Skip initial scan on startup
    #[arg(long, env = "LHMC_NO_STARTUP_SCAN", default_value_t = false)]
    pub no_startup_scan: bool,

    /// Enable eager ffprobe stream probing during scans (off by default to keep HDD scans fast;
    /// playback still probes lazily on-demand!)
    #[arg(long, env = "LHMC_FFPROBE", default_value_t = false)]
    pub ffprobe: bool,

    /// Add/register a storage source on startup.
    /// Format: "Name=Path[|library_type[|source_kind[|hdd|ssd]]]"
    #[arg(long = "add-source")]
    pub add_sources: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub server_name: String,
    pub host: String,
    pub port: u16,
    pub db_path: PathBuf,
    pub cache_dir: PathBuf,
    pub mdns_enabled: bool,
    pub scan_on_startup: bool,
    pub watch_enabled: bool,
    pub ffprobe_enabled: bool,
    pub initial_sources: Vec<CreateStorageSource>,
}

#[derive(Debug, Default, Deserialize)]
struct FileConfig {
    #[serde(default)]
    server: FileServerConfig,
    #[serde(default)]
    database: FileDatabaseConfig,
    #[serde(default)]
    cache: FileCacheConfig,
    #[serde(default)]
    discovery: FileDiscoveryConfig,
    #[serde(default)]
    scanner: FileScannerConfig,
    #[serde(default)]
    sources: Vec<CreateStorageSource>,
}

#[derive(Debug, Default, Deserialize)]
struct FileServerConfig {
    name: Option<String>,
    host: Option<String>,
    port: Option<u16>,
}

#[derive(Debug, Default, Deserialize)]
struct FileDatabaseConfig {
    path: Option<PathBuf>,
}

#[derive(Debug, Default, Deserialize)]
struct FileCacheConfig {
    dir: Option<PathBuf>,
}

#[derive(Debug, Default, Deserialize)]
struct FileDiscoveryConfig {
    mdns_enabled: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
struct FileScannerConfig {
    scan_on_startup: Option<bool>,
    watch_enabled: Option<bool>,
    ffprobe_enabled: Option<bool>,
}

impl AppConfig {
    pub fn load(cli: CliArgs) -> Result<Self> {
        let file_cfg: FileConfig = if cli.config.exists() {
            let content = std::fs::read_to_string(&cli.config)
                .with_context(|| format!("failed to read config file {}", cli.config.display()))?;
            toml::from_str(&content)
                .with_context(|| format!("failed to parse TOML in {}", cli.config.display()))?
        } else {
            FileConfig::default()
        };

        let mut initial_sources = file_cfg.sources;
        for spec in &cli.add_sources {
            initial_sources.push(parse_cli_source_spec(spec)?);
        }

        let db_path = cli
            .db
            .or(file_cfg.database.path)
            .unwrap_or_else(|| PathBuf::from("./data/lhmc.db"));

        let default_cache = db_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.join("cache"))
            .unwrap_or_else(|| PathBuf::from("./data/cache"));

        let cache_dir = cli
            .cache_dir
            .or(file_cfg.cache.dir)
            .unwrap_or(default_cache);

        Ok(Self {
            server_name: cli
                .server_name
                .or(file_cfg.server.name)
                .unwrap_or_else(|| "LHMC Media Server".to_string()),
            host: cli
                .host
                .or(file_cfg.server.host)
                .unwrap_or_else(|| "0.0.0.0".to_string()),
            port: cli.port.or(file_cfg.server.port).unwrap_or(8484),
            db_path,
            cache_dir,
            mdns_enabled: if cli.no_mdns {
                false
            } else {
                file_cfg.discovery.mdns_enabled.unwrap_or(true)
            },
            scan_on_startup: if cli.no_startup_scan {
                false
            } else {
                file_cfg.scanner.scan_on_startup.unwrap_or(true)
            },
            watch_enabled: if cli.no_watch {
                false
            } else {
                file_cfg.scanner.watch_enabled.unwrap_or(true)
            },
            ffprobe_enabled: cli.ffprobe || file_cfg.scanner.ffprobe_enabled.unwrap_or(false),
            initial_sources,
        })
    }
}

fn parse_cli_source_spec(spec: &str) -> Result<CreateStorageSource> {
    let (name, rest) = spec.split_once('=').with_context(|| {
        format!(
            "invalid --add-source '{spec}', expected 'Name=Path[|library_type[|source_kind[|hdd|ssd]]]'"
        )
    })?;
    let parts: Vec<&str> = rest.split('|').collect();
    let root_path = parts[0].trim().to_string();
    let library_type = parts
        .get(1)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "mixed".to_string());
    let source_kind = parts
        .get(2)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "local_disk".to_string());
    let is_hdd = parts
        .get(3)
        .map(|s| !s.trim().eq_ignore_ascii_case("ssd"))
        .unwrap_or(true);

    Ok(CreateStorageSource {
        name: name.trim().to_string(),
        root_path,
        source_kind,
        library_type,
        is_hdd,
        watch_enabled: true,
    })
}
