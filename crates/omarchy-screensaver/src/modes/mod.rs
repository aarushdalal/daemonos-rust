pub mod aurora;
pub mod base;
pub mod celestial_orbit;
pub mod clock;
pub mod cyber_nexus;
pub mod eclipse;
pub mod geometry;
pub mod ink_flow;
pub mod matrix;
pub mod particles;
pub mod quantum_helix;
pub mod rain;
pub mod singularity;
pub mod studio;
pub mod synthwave;
pub mod system;
pub mod terminal;
pub mod topography;
pub mod visualizer;
pub mod warp;

use crate::catalog::is_gpu_mode;
use crate::config::Config;
use crate::metrics::SystemMetrics;
use crate::mpris::MediaInfo;
use crate::theme::ThemePalette;
use cairo::Context;

pub trait ScreensaverMode {
    fn target_fps(&self) -> u32 {
        30
    }

    fn is_gpu(&self) -> bool {
        false
    }

    fn update(&mut self, dt: f64, metrics: Option<&SystemMetrics>, media: Option<&MediaInfo>);

    fn render(&mut self, cr: &Context, width: i32, height: i32, scale: f64);

    fn on_resize(&mut self, _width: i32, _height: i32) {}

    fn update_theme(&mut self, theme: &ThemePalette);

    fn update_config(&mut self, config: &Config);

    fn close(&mut self) {}
}

pub fn create_mode(
    name: &str,
    theme: ThemePalette,
    config: Config,
    monitor_index: usize,
) -> Box<dyn ScreensaverMode> {
    let key = name.trim().to_ascii_lowercase();
    match key.as_str() {
        "clock" => Box::new(clock::ClockMode::new(theme, config, monitor_index)),
        "matrix" => Box::new(matrix::MatrixMode::new(theme, config, monitor_index)),
        "particles" => Box::new(particles::ParticlesMode::new(theme, config, monitor_index)),
        "warp" => Box::new(warp::WarpMode::new(theme, config, monitor_index)),
        "geometry" => Box::new(geometry::GeometryMode::new(theme, config, monitor_index)),
        "singularity" => Box::new(singularity::SingularityMode::new(theme, config, monitor_index)),
        "system" => Box::new(system::SystemDashboardMode::new(theme, config, monitor_index)),
        "terminal" => Box::new(terminal::TerminalMode::new(theme, config, monitor_index)),
        "visualizer" => Box::new(visualizer::VisualizerMode::new(theme, config, monitor_index)),
        "aurora" => Box::new(aurora::AuroraMode::new(theme, config, monitor_index)),
        "cyber_nexus" => Box::new(cyber_nexus::CyberNexusMode::new(theme, config, monitor_index)),
        "synthwave" => Box::new(synthwave::SynthwaveMode::new(theme, config, monitor_index)),
        "quantum_helix" => Box::new(quantum_helix::QuantumHelixMode::new(theme, config, monitor_index)),
        "topography" => Box::new(topography::TopographyMode::new(theme, config, monitor_index)),
        "celestial_orbit" => Box::new(celestial_orbit::CelestialOrbitMode::new(theme, config, monitor_index)),
        "eclipse" => Box::new(eclipse::EclipseMode::new(theme, config, monitor_index)),
        "ink_flow" => Box::new(ink_flow::InkFlowMode::new(theme, config, monitor_index)),
        "rain" => Box::new(rain::RainMode::new(theme, config, monitor_index)),
        other if is_gpu_mode(other) => Box::new(GpuPlaceholderMode),
        _ => Box::new(clock::ClockMode::new(theme, config, monitor_index)),
    }
}

struct GpuPlaceholderMode;

impl ScreensaverMode for GpuPlaceholderMode {
    fn is_gpu(&self) -> bool {
        true
    }

    fn update(&mut self, _dt: f64, _metrics: Option<&SystemMetrics>, _media: Option<&MediaInfo>) {}

    fn render(&mut self, _cr: &Context, _width: i32, _height: i32, _scale: f64) {}

    fn update_theme(&mut self, _theme: &ThemePalette) {}

    fn update_config(&mut self, _config: &Config) {}
}
