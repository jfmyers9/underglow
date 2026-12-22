pub mod app_aura;
pub mod command_pulse;
pub mod external;
pub mod fixture;
pub mod focus;
pub mod github;
pub mod market;
pub mod reactive;
pub mod setup;
pub mod soundwave;
pub mod sports;
pub mod static_effect;

use crate::effects::EffectKind;
use crate::render::{Frame, RenderContext};
use crate::sdk::rgb::DeviceInfo;
use crate::toys::{RippleConfig, RippleSignal};
pub use app_aura::{AppAuraConfig, AppAuraSignal};
use clap::ValueEnum;
pub use command_pulse::{CommandPulseConfig, CommandPulseSignal};
pub use fixture::{FixtureConfig, FixtureSignal};
pub use focus::{FocusConfig, FocusSignal};
pub use github::{GitHubCiConfig, GitHubCiSignal};
pub use market::{MarketConfig, MarketSignal};
pub use reactive::{ReactiveConfig, ReactiveSignal};
use serde::Deserialize;
pub use soundwave::{SoundwaveConfig, SoundwaveSignal};
pub use sports::{SportsConfig, SportsSignal};
pub use static_effect::StaticEffectSignal;
use std::sync::atomic::AtomicBool;
use underglow::reactive::ReactiveKind;

pub type ProgramResult = Result<(), Box<dyn std::error::Error>>;

pub trait SignalProgram {
    /// Hot-edit access to the canonical base only. Legacy programs refuse with
    /// None rather than replaying unrelated provider commands via reconstruction.
    fn setup_runtime(&mut self) -> Option<&mut underglow::layer_runtime::CompiledSetup> {
        None
    }

    /// Update ripple visuals without reacquiring hardware or replaying commands.
    fn set_ripple_colors(&mut self, _base: Option<[u8; 3]>, _ripple: Option<[u8; 3]>) {}

    /// Acquire mode-specific resources only for a live run, never for previews.
    fn initialize(&mut self) -> ProgramResult {
        Ok(())
    }
    fn validate_device(&self, _info: &DeviceInfo) -> ProgramResult {
        Ok(())
    }
    fn requires_light_bar(&self) -> bool {
        false
    }
    fn tick(&mut self, interrupted: &AtomicBool) -> ProgramResult;
    /// Deterministic preview input; must not open hardware, poll APIs, or spawn commands.
    fn preview_tick(&mut self, _tick: u32) {}
    /// Explicit mutable frame preparation; render/diagnostics remain read-only.
    fn prepare_render(&mut self, _ctx: &RenderContext<'_>) {}
    /// Stable notification identity. Exclude continuously changing progress/intensity.
    fn notification_snapshot(&self) -> Option<SignalSnapshot> {
        None
    }
    fn render(&self, ctx: &RenderContext<'_>) -> Frame;
    /// Current-frame composition. Wrappers append layers instead of painting
    /// over an already composed frame. Producers filter their own deadlines and
    /// clear `expires`: their monotonic clock origins may differ. Never cache
    /// these ephemeral layers across frames.
    fn composition(&self, ctx: &RenderContext<'_>) -> (Frame, Vec<underglow::compositor::Layer>) {
        (self.render(ctx), Vec::new())
    }
    // Engine diagnostics consumes this optional hook; rendering does not.
    fn automation_diagnostics(
        &self,
        _ctx: &RenderContext<'_>,
    ) -> Vec<underglow::automation::RuleDiagnostic> {
        Vec::new()
    }
    fn finished(&self) -> bool;
    fn shutdown(&mut self, interrupted: bool) -> ProgramResult;
}

#[derive(Clone, Debug, PartialEq)]
pub struct SignalSnapshot {
    pub source_id: String,
    pub status: String,
    pub message: String,
    pub progress: Option<f32>,
    pub intensity: Option<f32>,
}

impl SignalSnapshot {
    pub fn status(source_id: &str, status: impl Into<String>) -> Self {
        let status = status.into();
        Self {
            source_id: source_id.to_string(),
            message: status.clone(),
            status,
            progress: None,
            intensity: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, ValueEnum)]
#[serde(rename_all = "kebab-case")]
#[derive(Default)]
pub enum SignalKind {
    #[default]
    StaticEffect,
    Ripples,
    Constellation,
    Heatmap,
    Afterimage,
    CommandPulse,
    #[serde(rename = "github-ci", alias = "git-hub-ci")]
    #[value(name = "github-ci", alias = "git-hub-ci")]
    GitHubCi,
    FocusCockpit,
    MarketPulse,
    SportsAlerts,
    AppAura,
    Soundwave,
    FixtureReplay,
}

impl SignalKind {
    pub fn reactive_kind(self) -> Option<ReactiveKind> {
        match self {
            Self::Constellation => Some(ReactiveKind::Constellation),
            Self::Heatmap => Some(ReactiveKind::Heatmap),
            Self::Afterimage => Some(ReactiveKind::Afterimage),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct SignalConfig {
    pub kind: SignalKind,
    pub effect: Option<EffectKind>,
    pub ripples: RippleConfig,
    pub reactive: ReactiveConfig,
    #[serde(flatten)]
    pub command_pulse: CommandPulseConfig,
    #[serde(flatten)]
    pub github_ci: GitHubCiConfig,
    #[serde(flatten)]
    pub focus: FocusConfig,
    #[serde(flatten)]
    pub market: MarketConfig,
    #[serde(flatten)]
    pub sports: SportsConfig,
    #[serde(flatten)]
    pub app_aura: AppAuraConfig,
    #[serde(flatten)]
    pub soundwave: SoundwaveConfig,
    #[serde(flatten)]
    pub fixture: FixtureConfig,
}

impl Default for SignalConfig {
    fn default() -> Self {
        Self {
            kind: SignalKind::StaticEffect,
            effect: Some(EffectKind::default()),
            ripples: RippleConfig::default(),
            reactive: ReactiveConfig::default(),
            command_pulse: CommandPulseConfig::default(),
            github_ci: GitHubCiConfig::default(),
            focus: FocusConfig::default(),
            market: MarketConfig::default(),
            sports: SportsConfig::default(),
            app_aura: AppAuraConfig::default(),
            soundwave: SoundwaveConfig::default(),
            fixture: FixtureConfig::default(),
        }
    }
}

impl SignalConfig {
    fn base(kind: SignalKind) -> Self {
        Self {
            kind,
            effect: None,
            ripples: RippleConfig::default(),
            reactive: ReactiveConfig::default(),
            command_pulse: CommandPulseConfig::default(),
            github_ci: GitHubCiConfig::default(),
            focus: FocusConfig::default(),
            market: MarketConfig::default(),
            sports: SportsConfig::default(),
            app_aura: AppAuraConfig::default(),
            soundwave: SoundwaveConfig::default(),
            fixture: FixtureConfig::default(),
        }
    }

    pub fn static_effect(effect: EffectKind) -> Self {
        Self {
            effect: Some(effect),
            ..Self::base(SignalKind::StaticEffect)
        }
    }

    pub fn ripples(ripples: RippleConfig) -> Self {
        Self {
            ripples,
            ..Self::base(SignalKind::Ripples)
        }
    }

    pub fn reactive(kind: ReactiveKind, reactive: ReactiveConfig) -> Self {
        let kind = match kind {
            ReactiveKind::Constellation => SignalKind::Constellation,
            ReactiveKind::Heatmap => SignalKind::Heatmap,
            ReactiveKind::Afterimage => SignalKind::Afterimage,
        };
        Self {
            reactive,
            ..Self::base(kind)
        }
    }

    pub fn command_pulse(command_pulse: CommandPulseConfig) -> Self {
        Self {
            command_pulse,
            ..Self::base(SignalKind::CommandPulse)
        }
    }

    pub fn github_ci(github_ci: GitHubCiConfig) -> Self {
        Self {
            github_ci,
            ..Self::base(SignalKind::GitHubCi)
        }
    }

    pub fn focus_cockpit(focus: FocusConfig) -> Self {
        Self {
            focus,
            ..Self::base(SignalKind::FocusCockpit)
        }
    }

    pub fn market_pulse(market: MarketConfig) -> Self {
        Self {
            market,
            ..Self::base(SignalKind::MarketPulse)
        }
    }

    pub fn sports_alerts(sports: SportsConfig) -> Self {
        Self {
            sports,
            ..Self::base(SignalKind::SportsAlerts)
        }
    }

    pub fn app_aura(app_aura: AppAuraConfig) -> Self {
        Self {
            app_aura,
            ..Self::base(SignalKind::AppAura)
        }
    }

    pub fn soundwave(soundwave: SoundwaveConfig) -> Self {
        Self {
            soundwave,
            ..Self::base(SignalKind::Soundwave)
        }
    }

    pub fn fixture_replay(fixture: FixtureConfig) -> Self {
        Self {
            fixture,
            ..Self::base(SignalKind::FixtureReplay)
        }
    }
}

pub fn build_signal(
    config: &SignalConfig,
    fallback_effect: EffectKind,
) -> Result<Box<dyn SignalProgram>, Box<dyn std::error::Error>> {
    match config.kind {
        SignalKind::Constellation | SignalKind::Heatmap | SignalKind::Afterimage => {
            Ok(Box::new(ReactiveSignal::new(
                config.kind.reactive_kind().expect("reactive mode"),
                config.reactive.clone(),
            )))
        }
        SignalKind::Ripples => Ok(Box::new(RippleSignal::new(config.ripples.clone()))),
        SignalKind::StaticEffect => Ok(Box::new(StaticEffectSignal::new(
            config.effect.unwrap_or(fallback_effect),
        ))),
        SignalKind::CommandPulse => Ok(Box::new(CommandPulseSignal::new(
            config.command_pulse.clone(),
        )?)),
        SignalKind::GitHubCi => Ok(Box::new(GitHubCiSignal::new(config.github_ci.clone())?)),
        SignalKind::FocusCockpit => Ok(Box::new(FocusSignal::new(config.focus.clone()))),
        SignalKind::MarketPulse => Ok(Box::new(MarketSignal::new(config.market.clone()))),
        SignalKind::SportsAlerts => Ok(Box::new(SportsSignal::new(config.sports.clone()))),
        SignalKind::AppAura => Ok(Box::new(AppAuraSignal::new(config.app_aura.clone()))),
        SignalKind::Soundwave => Ok(Box::new(SoundwaveSignal::new(config.soundwave.clone()))),
        SignalKind::FixtureReplay => Ok(Box::new(FixtureSignal::new(config.fixture.clone()))),
    }
}
