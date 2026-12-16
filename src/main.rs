use clap::{Parser, Subcommand};
use std::path::PathBuf;

use ferrite::bench::{BenchManifest, BenchRunner};
use ferrite::dashboard::Dashboard;
use ferrite::integrate::Integrator;
use ferrite::models::{FunctionReport, LibraryConfig, LibraryMeta, UnitStatus};
use ferrite::policy::{CascadePolicy, StaticPolicy};
use ferrite::provider::provider_from_env;
use ferrite::translate::Translator;
use ferrite::verify::Verifier;

#[derive(Parser, Debug)]
#[command(name = "ferrite", about = "Verified C-to-Rust migration agent")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// Path to a directory or file of C source files to migrate.
    #[arg(long, default_value = "fixtures/clamp")]
    source_dir: PathBuf,

    /// Optional path to ferrite.toml manifest.
    #[arg(long)]
    config: Option<PathBuf>,

    /// Where to write generated harnesses, corpus, and reports.
    #[arg(long, default_value = "ferrite-out")]
    work_dir: PathBuf,

    /// Which model policy to use.
    #[arg(long, value_enum, default_value = "static")]
    policy: PolicyChoice,

    /// Which translation provider to use (`replay`, `mock`, or `openai`).
    #[arg(long, value_enum, default_value = "replay")]
    provider: ProviderChoice,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Run Ferrite-Bench Lite manifest and emit bench-results.json + leaderboard table.
    Bench {
        /// Path to the benchmark manifest TOML.
        #[arg(long, default_value = "bench/manifest.toml")]
        manifest: PathBuf,

        /// Where to write bench-results.json and generated harnesses.
        #[arg(long, default_value = "ferrite-out")]
        work_dir: PathBuf,

        /// Which translation provider to use (`replay`, `mock`, or `openai`).
        #[arg(long, value_enum, default_value = "replay")]
        provider: ProviderChoice,
    },
    /// Migrate a C library with ferrite.toml and run its original C test suite against the hybrid build (L4).
    Integrate {
        /// Path to the C library directory containing ferrite.toml.
        #[arg(long, default_value = "bench/lib_checksum")]
        lib_dir: PathBuf,

        /// Where to write generated hybrid shims, Rust FFI runner, and harnesses.
        #[arg(long, default_value = "ferrite-out")]
        work_dir: PathBuf,

        /// Which translation provider to use (`replay`, `mock`, or `openai`).
        #[arg(long, value_enum, default_value = "replay")]
        provider: ProviderChoice,
    },
}

#[derive(clap::ValueEnum, Debug, Clone)]
enum PolicyChoice {
    Static,
    Cascade,
}

#[derive(clap::ValueEnum, Debug, Clone)]
enum ProviderChoice {
    Replay,
    Mock,
    Openai,
}

impl ProviderChoice {
    fn as_str(&self) -> &'static str {
        match self {
            ProviderChoice::Replay => "replay",
            ProviderChoice::Mock => "mock",
            ProviderChoice::Openai => "openai",
        }
    }
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    if let Some(command) = cli.command {
        match command {
            Commands::Bench {
                manifest,
                work_dir,
                provider,
            } => {
                std::fs::create_dir_all(&work_dir)?;
                let provider_impl = provider_from_env(Some(provider.as_str()))?;
                let bench_manifest = BenchManifest::load(&manifest)?;
                let runner = BenchRunner::new(provider_impl, &work_dir);
                let summary = runner.run_manifest(&bench_manifest, std::path::Path::new("."))?;
                println!("{}", summary.format_leaderboard());
                return Ok(());
            }
            Commands::Integrate {
                lib_dir,
                work_dir,
                provider,
            } => {
                std::fs::create_dir_all(&work_dir)?;
                let provider_impl = provider_from_env(Some(provider.as_str()))?;
                let integrator = Integrator::new(provider_impl, &work_dir);
                let report = integrator.migrate_and_verify_l4(&lib_dir)?;
                println!(
                    "[Integrate] Library '{}' migrated {} unit(s); L4 C test suite passed: {}",
                    report.library_name, report.units_migrated, report.l4_passed
                );
                if !report.l4_passed {
                    anyhow::bail!("L4 hybrid C+Rust test suite failed: {}", report.test_output);
                }
                return Ok(());
            }
        }
    }

    std::fs::create_dir_all(&cli.work_dir)?;

    // 1. Load library configuration (ADR 0009)
    let config = load_or_default_config(&cli)?;

    eprintln!(
        "\x1b[1;34m[Ferrite]\x1b[0m Starting migration run for library '{}' (provider: {})...",
        config.library.name,
        cli.provider.as_str()
    );

    // 2. Analyze C source files (ADR 0002)
    let analyzer = ferrite::analyze::Analyzer;
    let units = analyzer.analyze_dir(&cli.source_dir)?;
    if units.is_empty() {
        eprintln!(
            "\x1b[1;33m[Warning]\x1b[0m No C functions found in {:?}",
            cli.source_dir
        );
        return Ok(());
    }
    eprintln!(
        "\x1b[1;32m[Analyze]\x1b[0m Extracted {} migration unit(s).",
        units.len()
    );

    // 3. Plan bottom-up execution order
    let planned_units = ferrite::plan::Planner::order(units);

    // 4. Set up Policy, Provider, Translator, and Verifier
    let policy: Box<dyn ferrite::policy::ModelPolicy> = match cli.policy {
        PolicyChoice::Static => Box::new(StaticPolicy::default()),
        PolicyChoice::Cascade => Box::new(CascadePolicy::default()),
    };
    let provider = provider_from_env(Some(cli.provider.as_str()))?;
    let translator = Translator::new(policy, provider);
    let verifier = Verifier::new(&cli.work_dir);

    // 5. Execute translation and verification pipeline per MigrationUnit
    let mut reports = Vec::new();

    for mut unit in planned_units {
        eprintln!(
            "\x1b[1;36m[Translate & Verify]\x1b[0m Processing '{}'...",
            unit.name
        );
        unit.status = UnitStatus::Verifying;

        let outcome = translator.translate_and_verify(&unit, &verifier, 2)?;
        unit.assurance_level = outcome.verdict.assurance_level;
        unit.status = match outcome.verdict.kind {
            ferrite::models::VerdictKind::Equivalent => UnitStatus::Verified,
            ferrite::models::VerdictKind::Diverged => UnitStatus::Diverged,
            ferrite::models::VerdictKind::CLatentBug => UnitStatus::CLatentBug,
            ferrite::models::VerdictKind::CompileFailed => UnitStatus::CompileFailed,
            ferrite::models::VerdictKind::HarnessFailed => UnitStatus::HarnessFailed,
        };

        reports.push(FunctionReport {
            unit,
            verdict: outcome.verdict,
            attempt_count: outcome.attempt_count,
            total_tokens: outcome.total_tokens,
            total_cost_usd: outcome.total_cost_usd,
            total_latency_ms: outcome.total_latency_ms,
            unsafe_line_count: outcome.unsafe_line_count,
        });
    }

    // 6. Render Terminal Dashboard
    Dashboard::render_terminal(&config, &reports);

    // 7. Write Standalone HTML Dashboard
    let html_path = cli.work_dir.join("dashboard.html");
    Dashboard::write_html(&config, &reports, &html_path)?;
    println!(
        "* Interactive HTML dashboard saved to: {}",
        html_path.display()
    );
    println!();

    Ok(())
}

fn load_or_default_config(cli: &Cli) -> anyhow::Result<LibraryConfig> {
    let manifest_path = if let Some(ref path) = cli.config {
        path.clone()
    } else {
        cli.source_dir.join("ferrite.toml")
    };

    if manifest_path.exists() {
        let content = std::fs::read_to_string(&manifest_path)?;
        let config: LibraryConfig = toml::from_str(&content)?;
        Ok(config)
    } else {
        let dir_name = cli
            .source_dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("project")
            .to_string();

        Ok(LibraryConfig {
            version: 1,
            library: LibraryMeta {
                name: dir_name,
                compile_commands: None,
                include_dirs: vec![],
                source_files: vec![],
                build_cmd: None,
                test_cmd: None,
            },
            clusters: std::collections::HashMap::new(),
            defines: vec![],
            skip: vec![],
        })
    }
}
