pub struct GroupInfo {
    pub key: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
    pub description: &'static str,
}

pub struct ModeInfo {
    pub key: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
    pub detail: &'static str,
    pub collection: &'static str,
    pub is_gpu: bool,
}

pub struct ThemeChoice {
    pub key: &'static str,
    pub label: &'static str,
    pub detail: &'static str,
}

pub const GROUPS: &[GroupInfo] = &[
    GroupInfo {
        key: "quiet",
        label: "Quiet Focus",
        icon: "󰒲",
        description: "Slow, spacious scenes for your desk",
    },
    GroupInfo {
        key: "space",
        label: "Space & Motion",
        icon: "󰐎",
        description: "Orbits, geometry and distant horizons",
    },
    GroupInfo {
        key: "digital",
        label: "Digital & Live",
        icon: "󰎈",
        description: "Circuits, music and live system displays",
    },
    GroupInfo {
        key: "satisfying",
        label: "DAEMON Satisfying",
        icon: "󰐎",
        description: "Procedural 24-piece mathematical screensavers",
    },
];

pub const MODES: &[ModeInfo] = &[
    ModeInfo { key: "eclipse", label: "Eclipse", icon: "󰖔", detail: "A lunar silhouette with a breathing solar corona", collection: "quiet", is_gpu: false },
    ModeInfo { key: "ink_flow", label: "Ink Flow", icon: "󰘔", detail: "Layered silk filaments folding through darkness", collection: "quiet", is_gpu: false },
    ModeInfo { key: "rain", label: "Rain on Glass", icon: "󰖖", detail: "Quiet droplets, soft night lights and reflections", collection: "quiet", is_gpu: false },
    ModeInfo { key: "clock", label: "Floating Clock", icon: "󱑂", detail: "Clean typography, orbital halo and date", collection: "quiet", is_gpu: false },
    ModeInfo { key: "aurora", label: "Aurora", icon: "󰒲", detail: "Slow luminous ribbons and drifting stardust", collection: "quiet", is_gpu: false },
    ModeInfo { key: "topography", label: "Topography", icon: "󰮈", detail: "Living islands traced by nested contour lines", collection: "quiet", is_gpu: false },
    ModeInfo { key: "celestial_orbit", label: "Celestial Orbit", icon: "󰇯", detail: "Elliptical planetary paths and fading trails", collection: "space", is_gpu: false },
    ModeInfo { key: "singularity", label: "Singularity", icon: "󰇯", detail: "A dark core surrounded by swirling matter", collection: "space", is_gpu: false },
    ModeInfo { key: "geometry", label: "Tesseract", icon: "󰦪", detail: "A rotating four-dimensional wireframe", collection: "space", is_gpu: false },
    ModeInfo { key: "quantum_helix", label: "Quantum Helix", icon: "󰘔", detail: "Continuous double strands with depth and dust", collection: "space", is_gpu: false },
    ModeInfo { key: "particles", label: "Constellation", icon: "󰘔", detail: "Drifting particles joined by delicate filaments", collection: "space", is_gpu: false },
    ModeInfo { key: "warp", label: "Starfield Warp", icon: "󰐎", detail: "Perspective stars and flowing light trails", collection: "space", is_gpu: false },
    ModeInfo { key: "synthwave", label: "Synthwave Horizon", icon: "󰾏", detail: "A distant striped sun over a wireframe landscape", collection: "space", is_gpu: false },
    ModeInfo { key: "cyber_nexus", label: "Cyber Nexus", icon: "󰑮", detail: "Honeycomb circuitry with travelling signals", collection: "digital", is_gpu: false },
    ModeInfo { key: "matrix", label: "Matrix Rain", icon: "󰅟", detail: "Cascading Katakana and phosphor trails", collection: "digital", is_gpu: false },
    ModeInfo { key: "visualizer", label: "Audio Visualizer", icon: "󰎈", detail: "Live spectrum, falling peaks and low/mid/high activity", collection: "digital", is_gpu: false },
    ModeInfo { key: "system", label: "System Cockpit", icon: "󰓅", detail: "Staggered gauge startup and daily/lifetime SSD telemetry", collection: "digital", is_gpu: false },
    ModeInfo { key: "terminal", label: "Diagnostic Stream", icon: "", detail: "A borderless stream of system activity", collection: "digital", is_gpu: false },
    // 24 DAEMON Satisfying GPU Screensavers
    ModeInfo { key: "harmonograph", label: "Harmonograph", icon: "󰘔", detail: "Rotary-table coupled pendulum rosettes", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "infinite_ripples", label: "Infinite Ripples", icon: "󰖖", detail: "Fluid surface wave propagation and interference", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "the_perfect_machine", label: "The Perfect Machine", icon: "󰦪", detail: "Interlocking precision gear train kinematics", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "ink_singularity", label: "Ink Singularity", icon: "󰘔", detail: "Vortex dye advection and filament transport", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "zen_geometry", label: "Zen Geometry", icon: "󰒲", detail: "Concentric multi-pass geometric rosette drawing", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "fractal_bloom", label: "Fractal Bloom", icon: "󰘔", detail: "Recursive blooming branch growth and breath", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "particle_architect", label: "Particle Architect", icon: "󰘔", detail: "Smooth coordinate-arcing geometric formations", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "harmonic_sculpture", label: "Harmonic Sculpture", icon: "󰦪", detail: "Projected 3D Lissajous ribbon sculpture", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "circuit_genesis", label: "Circuit Genesis", icon: "󰑮", detail: "Growing orthogonal conductor traces and bus lines", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "circuit_weaver", label: "Circuit Weaver", icon: "󰑮", detail: "Deterministic A* routing with obstacle clearance", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "mechanical_eternity", label: "Mechanical Eternity", icon: "󰓅", detail: "Planetary clockwork stage and balance mechanism", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "silk_continuum", label: "Silk Continuum", icon: "󰒲", detail: "Braided spatial ribbons with stiffness physics", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "infinite_marble_machine", label: "Infinite Marble Machine", icon: "󰇯", detail: "Arc-length integrated velocity roller track", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "domino_architect", label: "Domino Architect", icon: "󰦪", detail: "Assembled branching domino chain cascade", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "wave_field", label: "Wave Field", icon: "󰖖", detail: "Spatial oscillating matrix of height pins", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "orbital_synchronization", label: "Orbital Synchronization", icon: "󰇯", detail: "Multi-ring resonance returning to coplanar phase", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "infinite_origami", label: "Infinite Origami", icon: "󰦪", detail: "Continuous spatial panel folding kinematics", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "monolithic_construction", label: "Monolithic Construction", icon: "󰓅", detail: "Spatial arch block assembly and placement", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "midnight_rain", label: "Midnight Rain", icon: "󰖖", detail: "Glass-plane droplet kinematics and volume merge", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "liquid_obsidian", label: "Liquid Obsidian", icon: "󰘔", detail: "Smooth minimum distance-field raymarching", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "mercury_garden", label: "Mercury Garden", icon: "󰘔", detail: "Attracted liquid metal droplets with high specularity", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "event_horizon", label: "Event Horizon", icon: "󰐎", detail: "Gravitational lensing starfield deflection", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "infinite_zen_garden", label: "Infinite Zen Garden", icon: "󰒲", detail: "Procedural multi-tine sand rake grooves", collection: "satisfying", is_gpu: true },
    ModeInfo { key: "ink_choreography", label: "Ink Choreography", icon: "󰘔", detail: "Symmetric dual-emitter fluid choreography", collection: "satisfying", is_gpu: true },
];

pub const THEMES: &[ThemeChoice] = &[
    ThemeChoice { key: "auto", label: "Follow Desktop", detail: "Use your current desktop colours" },
    ThemeChoice { key: "minimal", label: "Monochrome", detail: "Soft silver and charcoal" },
    ThemeChoice { key: "osaka", label: "Osaka Night", detail: "Muted amber and violet" },
    ThemeChoice { key: "aurora", label: "Nordic Aurora", detail: "Cool emerald and arctic hues" },
    ThemeChoice { key: "cyberpunk", label: "Cyberpunk", detail: "Electric cyan and magenta" },
    ThemeChoice { key: "matrix", label: "Matrix", detail: "Classic phosphor green" },
];

pub fn available_modes() -> Vec<&'static str> {
    MODES.iter().map(|m| m.key).collect()
}

pub fn is_valid_mode(name: &str) -> bool {
    let low = name.to_lowercase();
    MODES.iter().any(|m| m.key == low)
}

pub fn is_gpu_mode(name: &str) -> bool {
    let low = name.to_lowercase();
    MODES.iter().find(|m| m.key == low).is_some_and(|m| m.is_gpu)
}
