use crate::layout::KeyboardLayout;
use crate::render::{PaletteName, RenderContext};
use crate::sdk::rgb::WootingRgb;
use crate::signals::{ProgramResult, SignalProgram};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use underglow::animation::{AnimationClock, DEFAULT_SPEED};

#[derive(Clone, Debug)]
pub struct SignalRunOptions {
    pub speed: u32,
    pub palette: PaletteName,
    pub brightness: u8,
    pub fps: u32,
    pub seconds: Option<u64>,
    pub continuous: bool,
}

impl Default for SignalRunOptions {
    fn default() -> Self {
        Self {
            palette: PaletteName::Wooting,
            brightness: underglow::DEFAULT_BRIGHTNESS,
            fps: 30,
            speed: DEFAULT_SPEED,
            seconds: Some(10),
            continuous: false,
        }
    }
}

/// A live mode's RGB session. Call close even after a failed frame.
pub struct Session {
    epoch: Instant,
    animation: AnimationClock,
    keyboard: WootingRgb,
    options: SignalRunOptions,
    deadline: Option<Instant>,
    tick: u32,
    closed: bool,
}
impl Session {
    /// Validate an edit against the existing device, without reopening its SDK.
    pub fn validate_setup(
        &self,
        setup: &underglow::layer_runtime::CompiledSetup,
    ) -> Result<(), String> {
        setup.validate_device(self.keyboard.info())?;
        if setup.requirements().light_bar {
            self.keyboard
                .validate_light_bar()
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Inspect the existing program against its real device layout; never ticks or writes RGB.
    pub fn automation_diagnostics(
        &self,
        signal: &dyn SignalProgram,
    ) -> (Vec<underglow::automation::RuleDiagnostic>, &'static str) {
        let layout = KeyboardLayout::for_device(self.keyboard.info());
        let ctx = RenderContext {
            info: self.keyboard.info(),
            layout: &layout,
            brightness: self.options.brightness,
            palette: self.options.palette,
            tick: self.tick,
            // Visibility depends on masks/priority, not animation phase.
            animation_seconds: 0.0,
        };
        (signal.automation_diagnostics(&ctx), layout.name)
    }

    pub fn set_visuals(&mut self, options: &SignalRunOptions) {
        self.animation
            .set_speed(self.epoch.elapsed(), options.speed);
        self.options.speed = options.speed;
        self.options.brightness = options.brightness;
        self.options.palette = options.palette;
        self.options.fps = options.fps;
    }
    pub fn open(
        path: Option<&Path>,
        options: &SignalRunOptions,
        signal: &mut dyn SignalProgram,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        if crate::sdk::hardware_disabled() {
            return Err(crate::sdk::SIMULATION_NOTICE.into());
        }
        if !(1..=120).contains(&options.fps) {
            return Err("fps must be between 1 and 120".into());
        }
        if !(10..=400).contains(&options.speed) {
            return Err("speed must be between 10 and 400 percent".into());
        }
        let deadline = options
            .seconds
            .filter(|_| !options.continuous)
            .map(|s| {
                Instant::now()
                    .checked_add(Duration::from_secs(s))
                    .ok_or("run duration is too large")
            })
            .transpose()?;
        let mut keyboard = None;
        let result = (|| -> ProgramResult {
            signal.initialize()?;
            keyboard = Some(WootingRgb::open(path)?);
            signal.validate_device(keyboard.as_ref().expect("opened").info())?;
            if signal.requires_light_bar() {
                keyboard.as_ref().expect("opened").validate_light_bar()?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            if let Some(keyboard) = keyboard.as_mut()
                && let Err(close) = keyboard.close()
            {
                eprintln!("warning: {close}");
            }
            if let Err(close) = signal.shutdown(true) {
                eprintln!("warning: {close}");
            }
            return Err(error);
        }
        // The configured duration measures animation time, not SDK startup time.
        let deadline = deadline.map(|_| {
            Instant::now() + Duration::from_secs(options.seconds.expect("finite duration"))
        });
        let mut animation = AnimationClock::default();
        animation.set_speed(Duration::ZERO, options.speed);
        Ok(Self {
            epoch: Instant::now(),
            animation,
            keyboard: keyboard.expect("opened"),
            options: options.clone(),
            deadline,
            tick: 0,
            closed: false,
        })
    }
    pub fn step(
        &mut self,
        signal: &mut dyn SignalProgram,
        interrupted: &AtomicBool,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        if self.closed
            || interrupted.load(Ordering::SeqCst)
            || signal.finished()
            || self.deadline.is_some_and(|d| Instant::now() >= d)
        {
            return Ok(false);
        }
        render_frame(
            &self.keyboard,
            &self.options,
            signal,
            self.tick,
            self.animation.advance_to(self.epoch.elapsed()),
            interrupted,
        )?;
        self.tick = self.tick.wrapping_add(1);
        Ok(true)
    }
    pub fn close(&mut self, signal: &mut dyn SignalProgram, interrupted: bool) -> ProgramResult {
        if self.closed {
            return Ok(());
        }
        self.closed = true;
        let rgb = self.keyboard.close().map_err(|e| e.to_string());
        let input = signal.shutdown(interrupted).map_err(|e| e.to_string());
        match (rgb, input) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(a), Err(b)) => Err(format!("{a}; {b}").into()),
            (Err(error), _) | (_, Err(error)) => Err(error.into()),
        }
    }
}
fn render_frame(
    keyboard: &WootingRgb,
    options: &SignalRunOptions,
    signal: &mut dyn SignalProgram,
    tick: u32,
    animation_seconds: f64,
    interrupted: &AtomicBool,
) -> ProgramResult {
    signal.tick(interrupted)?;
    let layout = KeyboardLayout::for_device(keyboard.info());
    let ctx = RenderContext {
        animation_seconds,
        info: keyboard.info(),
        layout: &layout,
        brightness: options.brightness,
        palette: options.palette,
        tick,
    };
    signal.prepare_render(&ctx);
    let frame = signal.render(&ctx);
    keyboard.set_frame(&frame)?;
    keyboard.update()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::Frame;

    struct LifecycleProbe {
        fail_initialize: bool,
        initialized: bool,
        stopped: bool,
    }

    impl SignalProgram for LifecycleProbe {
        fn initialize(&mut self) -> ProgramResult {
            self.initialized = true;
            if self.fail_initialize {
                Err("input initialization failed".into())
            } else {
                Ok(())
            }
        }
        fn tick(&mut self, _: &AtomicBool) -> ProgramResult {
            panic!("must not tick without a device")
        }
        fn render(&self, _: &RenderContext<'_>) -> Frame {
            panic!("must not render without a device")
        }
        fn finished(&self) -> bool {
            false
        }
        fn shutdown(&mut self, interrupted: bool) -> ProgramResult {
            assert!(interrupted);
            self.stopped = true;
            Ok(())
        }
    }

    #[test]
    fn initialization_and_rgb_open_failures_always_shutdown_the_mode() {
        for fail_initialize in [true, false] {
            let mut signal = LifecycleProbe {
                fail_initialize,
                initialized: false,
                stopped: false,
            };
            let error = Session::open(
                Some(Path::new("/missing-test-sdk")),
                &SignalRunOptions::default(),
                &mut signal,
            )
            .err()
            .expect("the test session must fail to open");
            assert!(signal.initialized && signal.stopped);
            if fail_initialize {
                assert!(error.to_string().contains("input initialization failed"));
            } else {
                assert!(error.to_string().contains("failed to load Wooting RGB SDK"));
            }
        }
    }
}
