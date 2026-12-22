mod api_sources;
mod battery;
mod child_process;
mod command_sources;
mod config;
mod connection_store;
mod cpu;
mod diagnostics;
mod engine;
mod external_rules;
mod http_workers;
mod ingress;
mod managed_connectors;
mod mcp;
mod memory;
mod migration;
mod monitor;
mod notifications;
mod ownership;
mod preview;
mod profile;
mod runner;
mod sdk;
mod signals;
mod source_store;
mod toys;
mod visualization_store;

use underglow::{effects, layout, render, scenes};

use clap::{Parser, Subcommand};
use config::AppConfig;
use effects::EffectKind;
use preview::PreviewFormat;
use profile::ProfileRuntimeSignal;
use render::PaletteName;
use signals::{SignalKind, build_signal};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Parser)]
#[command(author, version, about)]
struct Cli {
    /// Path to libwooting-rgb-sdk.dylib/.so or wooting-rgb-sdk.dll.
    #[arg(long, global = true)]
    sdk_path: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
#[allow(clippy::large_enum_variant)]
enum Command {
    /// Run the per-user engine. Fresh state starts paused; opt in with control resume.
    Engine(engine::EngineOptions),
    #[command(hide = true)]
    ApiDev(api_sources::Options),
    /// Render the recorded Berlin temperature offline, without a keyboard.
    #[command(hide = true)]
    ColorScaleDev {
        #[arg(long, value_enum, default_value_t = PreviewFormat::Ansi)]
        format: PreviewFormat,
        #[arg(long, default_value_t = underglow::DEFAULT_BRIGHTNESS)]
        brightness: u8,
    },
    /// Render one disk sample without a keyboard or persistent engine.
    #[command(hide = true)]
    DiskDev(command_sources::Options),
    /// Inspect or save inert disk definitions in an explicit development directory.
    #[command(name = "command-dev", hide = true)]
    SourceDev(command_sources::store::Options),
    /// Control a running engine over its user-private Unix socket; emits JSON.
    Control(engine::ControlOptions),
    /// Serve Underglow setup and engine tools over local MCP stdio.
    Mcp,
    /// Invoke Underglow's tool catalog from the terminal.
    Tools(mcp::cli::Options),
    /// Publish external facts without changing engine controls or acquiring hardware.
    External(ingress::ExternalOptions),
    /// Isolated synthetic connector diagnostics and hardware-free overlay previews.
    Diagnostics(diagnostics::DiagnosticsOptions),
    /// Render a hardware-free preview of a toy.
    Toy {
        #[command(subcommand)]
        command: toys::ToyCommand,
    },
    /// Preview deterministic frames without opening the keyboard SDK.
    Preview {
        #[command(subcommand)]
        command: PreviewCommand,
    },
    /// Validate or preview a TOML signals profile.
    Run {
        /// Config file path.
        #[arg(long)]
        config: PathBuf,
        /// Print resolved config without touching the keyboard.
        #[arg(long = "dry-run", required_unless_present = "preview")]
        _dry_run: bool,
        /// Render a preview without touching the keyboard.
        #[arg(long)]
        preview: bool,
        /// Preview output format.
        #[arg(long, value_enum, default_value_t = PreviewFormat::Ansi)]
        preview_format: PreviewFormat,
        /// Number of preview ticks to render.
        #[arg(long, default_value_t = 3)]
        preview_ticks: u32,
    },
}

#[derive(Debug, Subcommand)]
enum PreviewCommand {
    /// Preview a static effect.
    Effect {
        /// Effect to preview.
        #[arg(value_enum)]
        effect: EffectKind,
        /// Palette for palette-aware effects.
        #[arg(long, value_enum, default_value_t = PaletteName::Wooting)]
        palette: PaletteName,
        /// Maximum RGB channel value.
        #[arg(long, default_value_t = underglow::DEFAULT_BRIGHTNESS)]
        brightness: u8,
        /// Number of ticks to render.
        #[arg(long, default_value_t = 3)]
        ticks: u32,
        /// Sample frames at this rate without changing animation speed.
        #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u32).range(1..=120))]
        fps: u32,
        /// Animation speed in percent, independent of sampling FPS.
        #[arg(long, default_value_t = underglow::animation::DEFAULT_SPEED, value_parser = clap::value_parser!(u32).range(10..=400))]
        speed: u32,
        /// Preview output format.
        #[arg(long, value_enum, default_value_t = PreviewFormat::Ansi)]
        format: PreviewFormat,
    },
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    match cli.command {
        Command::Mcp => return mcp::run(),
        Command::Tools(options) => return mcp::cli::run(options),
        _ => {}
    }
    let interrupted = install_ctrlc_handler()?;

    match cli.command {
        Command::SourceDev(options) => command_sources::store::run(options)?,
        Command::DiskDev(options) => command_sources::run(options, interrupted)?,
        Command::ApiDev(options) => api_sources::run(options, &interrupted)?,
        Command::ColorScaleDev { format, brightness } => {
            api_sources::preview_color_scale(format, brightness)?
        }
        Command::Engine(options) => engine::run(options, cli.sdk_path, &interrupted)?,
        Command::Control(options) => engine::control(options)?,
        Command::Mcp | Command::Tools(_) => unreachable!(),
        Command::External(options) => ingress::external(options)?,
        Command::Diagnostics(options) => diagnostics::run(options)?,
        Command::Toy { command } => toys::preview(command),
        Command::Preview { command } => match command {
            PreviewCommand::Effect {
                effect,
                palette,
                brightness,
                ticks,
                fps,
                speed,
                format,
            } => {
                preview::print_effect_preview(
                    effect, palette, brightness, ticks, fps, speed, format,
                );
            }
        },
        Command::Run {
            config,
            preview,
            preview_format,
            preview_ticks,
            ..
        } => {
            let config = AppConfig::load(&config)?;
            if preview {
                let mut signal = build_config_signal(&config)?;
                preview::print_signal_preview(
                    &mut *signal,
                    &config.signal_run_options(),
                    preview_ticks,
                    preview_format,
                );
            } else {
                // Validate constructors without acquiring hardware or starting providers.
                let _ = build_config_signal(&config)?;
                print_config(&config);
            }
        }
    }

    Ok(())
}

fn build_config_signal(
    config: &AppConfig,
) -> Result<Box<dyn signals::SignalProgram>, Box<dyn std::error::Error>> {
    build_config_signal_with_sources(config, None)
}

fn build_config_signal_with_sources(
    config: &AppConfig,
    sources: Option<ingress::SharedSources>,
) -> Result<Box<dyn signals::SignalProgram>, Box<dyn std::error::Error>> {
    config.validate()?;
    if let Some(setup) = &config.setup {
        // A canonical document owns the complete visual stack. In particular,
        // dormant legacy scene/group tables must not install outer wrappers.
        return Ok(Box::new(signals::setup::SetupProgram::new(
            setup, sources, config.fps,
        )?));
    }
    let base: Box<dyn signals::SignalProgram> =
        if ProfileRuntimeSignal::is_profile_runtime_config(config) {
            Box::new(ProfileRuntimeSignal::new(config.clone())?)
        } else {
            build_signal(&config.signal_config(), config.effect)?
        };
    let base = notifications::wrap(base, &config.notifications, config.effect)?;
    external_rules::wrap(base, &config.automation, sources)
}

fn print_config(config: &AppConfig) {
    let signal = config.signal_config();
    println!("config:");
    println!("  schema_version: {}", config.schema_version);
    println!("  sdk_path: {}", path_display(config.sdk_path.as_ref()));
    if let Some(setup) = &config.setup {
        println!("  setup: {} ({} layers)", setup.id, setup.layers.len());
    }
    println!("  signal: {:?}", signal.kind);
    println!("  effect: {}", config.effect);
    println!("  palette: {}", config.palette);
    println!("  brightness: {}", config.brightness);
    println!("  fps: {}", config.fps);
    println!("  speed: {}%", config.speed);
    println!("  seconds: {:?}", config.seconds);
    println!("  continuous: {}", config.continuous);
    println!("  warn_on_close_error: {}", config.warn_on_close_error);
    println!(
        "  runtime: {}",
        if config.setup.is_some() {
            "canonical-layers"
        } else if ProfileRuntimeSignal::is_profile_runtime_config(config) {
            "profile-v2"
        } else {
            "single-signal"
        }
    );
    if !config.sources.is_empty() {
        println!("  sources: {}", config.sources.len());
        for source in &config.sources {
            println!("    {}: {:?}", source.id, source.kind);
        }
    }
    if !config.rules.is_empty() {
        println!("  rules: {}", config.rules.len());
        for rule in &config.rules {
            println!("    priority {} -> {}", rule.priority, rule.scene);
        }
    }
    if !config.scenes.is_empty() {
        println!("  scenes: {}", config.scenes.len());
        for name in config.scenes.keys() {
            println!("    {name}");
        }
    }
    if !config.sources.is_empty() && !config.rules.is_empty() {
        println!("  selected_scenes:");
        for source in &config.sources {
            for status in [
                "running",
                "success",
                "failure",
                "timeout",
                "interrupted",
                "focus",
                "break",
                "overtime",
                "paused",
                "meeting-safe",
                "alert",
                "positive",
                "negative",
                "stale",
                "manual",
                "ide",
                "terminal",
                "meeting",
                "recording",
            ] {
                if let Some(selected) = config.select_scene(&source.id, status) {
                    println!(
                        "    {}.{status}: {} (priority {}, effect {:?})",
                        source.id, selected.name, selected.rule.priority, selected.scene.effect
                    );
                }
            }
        }
    }
    match signal.kind {
        SignalKind::Constellation | SignalKind::Heatmap | SignalKind::Afterimage => {
            println!(
                "  analog_sdk_path: {}",
                path_display(signal.reactive.analog_sdk_path.as_ref())
            );
            println!("  activity: in-memory only; cleared when the session closes");
        }
        SignalKind::Ripples => {
            println!(
                "  analog_sdk_path: {}",
                path_display(signal.ripples.analog_sdk_path.as_ref())
            );
        }
        SignalKind::CommandPulse => {
            println!("  command: {:?}", signal.command_pulse.command);
            println!("  cwd: {}", path_display(signal.command_pulse.cwd.as_ref()));
            println!("  env_overrides: {}", signal.command_pulse.env.len());
            println!("  output: {:?}", signal.command_pulse.output);
            println!("  summary: {}", signal.command_pulse.summary);
            println!(
                "  timeout_seconds: {}",
                signal.command_pulse.timeout_seconds
            );
            println!(
                "  hold_seconds: success={}, failure={}, interrupted={}",
                signal.command_pulse.success_hold_seconds,
                signal.command_pulse.failure_hold_seconds,
                signal.command_pulse.interrupted_hold_seconds
            );
        }
        SignalKind::GitHubCi => {
            println!("  repo: {}", signal.github_ci.repo);
            println!("  branch: {:?}", signal.github_ci.branch);
            println!("  pull_request: {:?}", signal.github_ci.pull_request);
            println!("  token_env: {}", signal.github_ci.token_env);
            println!("  api_base: {}", signal.github_ci.api_base);
            println!("  poll_seconds: {}", signal.github_ci.poll_seconds);
            println!("  stale_seconds: {}", signal.github_ci.stale_seconds);
        }
        SignalKind::FocusCockpit => {
            println!("  focus_minutes: {}", signal.focus.focus_minutes);
            println!("  break_minutes: {}", signal.focus.break_minutes);
            println!("  cycles: {}", signal.focus.cycles);
            println!("  start_paused: {}", signal.focus.start_paused);
            println!("  meeting_safe: {}", signal.focus.meeting_safe);
            println!("  dim: {}", signal.focus.dim);
        }
        SignalKind::MarketPulse => {
            println!("  api_url: {}", redacted_url(&signal.market.api_url));
            println!("  token_env: {}", signal.market.token_env);
            println!("  watchlist: {:?}", signal.market.watchlist);
            println!("  threshold_percent: {}", signal.market.threshold_percent);
            println!("  poll_seconds: {}", signal.market.poll_seconds);
            println!("  stale_seconds: {}", signal.market.stale_seconds);
        }
        SignalKind::SportsAlerts => {
            println!("  api_url: {}", redacted_url(&signal.sports.api_url));
            println!("  token_env: {}", signal.sports.token_env);
            println!("  favorites: {:?}", signal.sports.favorites);
            println!("  poll_seconds: {}", signal.sports.poll_seconds);
            println!("  stale_seconds: {}", signal.sports.stale_seconds);
        }
        SignalKind::AppAura => {
            println!("  profile: {:?}", signal.app_aura.profile);
            println!(
                "  accessibility_enabled: {}",
                signal.app_aura.accessibility_enabled
            );
            println!("  dim: {}", signal.app_aura.dim);
        }
        SignalKind::Soundwave => {
            println!("  enabled: {}", signal.soundwave.enabled);
            println!("  level: {}", signal.soundwave.level);
            println!("  bass: {}", signal.soundwave.bass);
            println!(
                "  cpu_limit_percent: {}",
                signal.soundwave.cpu_limit_percent
            );
        }
        SignalKind::FixtureReplay => {
            println!("  fixture_steps: {}", signal.fixture.steps.len());
            println!("  loop_steps: {}", signal.fixture.loop_steps);
        }
        SignalKind::StaticEffect => {}
    }
}

fn redacted_url(url: &str) -> String {
    if url.is_empty() {
        return "<unset>".to_string();
    }
    let Some((base, _query)) = url.split_once('?') else {
        return url.to_string();
    };
    format!("{base}?<redacted>")
}

fn path_display(path: Option<&PathBuf>) -> String {
    path.map(|path| path.display().to_string())
        .unwrap_or_else(|| "<auto>".to_string())
}

fn install_ctrlc_handler() -> Result<Arc<AtomicBool>, ctrlc::Error> {
    let interrupted = Arc::new(AtomicBool::new(false));
    let handler_flag = Arc::clone(&interrupted);
    ctrlc::set_handler(move || {
        handler_flag.store(true, Ordering::SeqCst);
    })?;
    Ok(interrupted)
}

#[cfg(test)]
mod preview_argument_tests {
    use super::*;

    #[test]
    fn effect_preview_defaults_and_overrides() {
        let parse = |extra: &[&str]| {
            Cli::try_parse_from(
                ["underglow", "preview", "effect", "matrix"]
                    .into_iter()
                    .chain(extra.iter().copied()),
            )
        };
        for (extra, expected) in [
            (&[][..], (255, 100, 30)),
            (&["--brightness", "0"][..], (0, 100, 30)),
            (
                &["--brightness", "96", "--speed", "75", "--fps", "60"][..],
                (96, 75, 60),
            ),
        ] {
            let Command::Preview {
                command:
                    PreviewCommand::Effect {
                        brightness,
                        speed,
                        fps,
                        ..
                    },
            } = parse(extra).unwrap().command
            else {
                panic!("expected an effect preview");
            };
            assert_eq!((brightness, speed, fps), expected);
        }
        for invalid in ["0", "9", "401", "-1", "1.5"] {
            assert!(parse(&["--speed", invalid]).is_err());
        }
    }
}
