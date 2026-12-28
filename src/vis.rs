//! Визуализации записи: «Сфера» (частицы, стиль Synesthesia), «Сфера динамическая» (порт
//! `R:/projects/dotsphere/sphere.py` с дыханием/разлётом и её параметрами) и «Волна» — поле
//! точек-«гладь» (референс ai_studio_code 17). Всё растеризуется в RGBA-буфер для `rune::Pixels`.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Быстрая тригонометрия (LUT)
// ---------------------------------------------------------------------------

const SIN_N: usize = 2048;
fn sin_lut() -> &'static [f32; SIN_N] {
    static LUT: OnceLock<[f32; SIN_N]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut a = [0.0f32; SIN_N];
        for (i, v) in a.iter_mut().enumerate() {
            *v = (i as f32 / SIN_N as f32 * std::f32::consts::TAU).sin();
        }
        a
    })
}
#[inline]
fn fsin(x: f32) -> f32 {
    let lut = sin_lut();
    let m = x.rem_euclid(std::f32::consts::TAU) * (SIN_N as f32 / std::f32::consts::TAU);
    let i = (m as usize) & (SIN_N - 1);
    let f = m - m.floor();
    let a = lut[i];
    let b = lut[(i + 1) & (SIN_N - 1)];
    a + (b - a) * f
}
#[inline]
fn fcos(x: f32) -> f32 {
    fsin(x + std::f32::consts::FRAC_PI_2)
}

fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}
fn smootherstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}

// ---------------------------------------------------------------------------
// Параметры (всё хранится в settings.json, правки — в шторке настроек)
// ---------------------------------------------------------------------------

/// «Сфера» — облако частиц в оболочке (стиль Synesthesia).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct SphereParams {
    #[serde(default = "d_s_spin")]
    pub spin: f32,
    #[serde(default = "d_s_wobble")]
    pub wobble: f32,
    #[serde(default = "d_s_bass")]
    pub bass: f32,
    #[serde(default = "d_react")]
    pub react: f32,
    /// Размер сферы (доля меньшей стороны экрана / 2), по умолчанию 0.33.
    #[serde(default = "d_s_size")]
    pub size: f32,
    /// Размер частиц (множитель радиуса точки).
    #[serde(default = "d_one")]
    pub dot: f32,
    /// Яркость.
    #[serde(default = "d_one")]
    pub bright: f32,
    /// Количество точек.
    #[serde(default = "d_s_count")]
    pub count: f32,
    /// Цвет частиц: 0 — авто (по акцентам темы), иначе 0xRRGGBB.
    #[serde(default)]
    pub color_hex: u32,
}
fn d_s_spin() -> f32 { 0.12 }
fn d_s_wobble() -> f32 { 0.165 }
fn d_s_bass() -> f32 { 1.68 }
fn d_react() -> f32 { 8.25 }
fn d_s_size() -> f32 { 0.23 }
fn d_one() -> f32 { 1.0 }
fn d_s_count() -> f32 { 7200.0 }

impl Default for SphereParams {
    fn default() -> Self {
        Self {
            spin: d_s_spin(),
            wobble: d_s_wobble(),
            bass: d_s_bass(),
            react: d_react(),
            size: d_s_size(),
            dot: d_one(),
            bright: d_one(),
            count: d_s_count(),
            color_hex: 0,
        }
    }
}

/// «Сфера динамическая» — порт `dotsphere/sphere.py`; значения по умолчанию взяты из
/// `R:/projects/dotsphere/params.json` (настройки пользователя в той программе).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct DotSphereParams {
    pub breath_top: f32,
    pub breath_low: f32,
    pub t_inhale: f32,
    pub t_exhale: f32,
    pub t_return: f32,
    pub breath_pause_lo: f32,
    pub breath_pause_hi: f32,
    pub breath_delay: f32,
    pub audio_gain: f32,
    pub hit_gain: f32,
    pub hit_flat: f32,
    pub flare_rise: f32,
    pub flare_hold: f32,
    pub flare_fall: f32,
    pub flare_delay: f32,
    pub depth_low: f32,
    pub depth_pow: f32,
    pub dot_size: f32,
    pub dot_gain: f32,
    pub glow_gain: f32,
    pub spin: f32,
    pub tilt: f32,
    pub focal: f32,
    pub n_dots: f32,
    /// Радиус сферы в мировых единицах (SPHERE_R).
    pub radius: f32,
    /// Камера по Z (CAM_Z).
    pub cam_z: f32,
    /// Чёткость пятна точки: 1 — как в оригинале (сигма 0.62), больше — острее.
    pub clarity: f32,
    /// Дрожание частиц (как у обычной сферы).
    #[serde(default = "d_ds_wobble")]
    pub wobble: f32,
    /// Анимация дыхания (раздутие/сжатие). Выкл — радиус постоянный.
    #[serde(default = "d_true")]
    pub animate_breath: bool,
    /// Цвет сферы: 0 — авто (холодный белый), иначе 0xRRGGBB.
    #[serde(default)]
    pub color_hex: u32,
}
fn d_ds_wobble() -> f32 { 0.085 }
fn d_true() -> bool { true }

impl Default for DotSphereParams {
    fn default() -> Self {
        // значения, накрученные пользователем в приложении (settings.json)
        Self {
            breath_top: 1.21,
            breath_low: 0.9,
            t_inhale: 2.0,
            t_exhale: 2.0,
            t_return: 1.0,
            breath_pause_lo: 0.0,
            breath_pause_hi: 0.0,
            breath_delay: 0.55,
            audio_gain: 1.92,
            hit_gain: 5.0,
            hit_flat: 2.0,
            flare_rise: 1.0,
            flare_hold: 0.5,
            flare_fall: 1.0,
            flare_delay: 1.4,
            depth_low: 0.2,
            depth_pow: 1.5,
            dot_size: 1.0,
            dot_gain: 100.0,
            glow_gain: 0.0,
            spin: 0.14,
            tilt: 0.35,
            focal: 500.0,
            n_dots: 7500.0,
            radius: 1.0,
            cam_z: 1.6,
            clarity: 1.4,
            wobble: 0.085,
            animate_breath: true,
            color_hex: 0xFF8F_B3,
        }
    }
}

/// Режим визуализации (настройки → «Визуализация»).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisMode {
    Sphere,
    DotSphere,
    None,
}

impl VisMode {
    pub fn as_str(self) -> &'static str {
        match self {
            VisMode::Sphere => "sphere",
            VisMode::DotSphere => "dots",
            VisMode::None => "none",
        }
    }
    pub fn from_str(s: &str) -> VisMode {
        match s {
            "sphere" => VisMode::Sphere,
            // «волна» удалена; старый выбор из settings.json ведём на динамическую сферу
            "dots" | "field" => VisMode::DotSphere,
            _ => VisMode::None,
        }
    }
}

// ---------------------------------------------------------------------------
// Геометрия и растеризация
// ---------------------------------------------------------------------------

fn mulberry32(seed: u32) -> impl FnMut() -> f32 {
    let mut a = seed;
    move || {
        a = a.wrapping_add(0x6D2B_79F5);
        let mut t = a;
        t = (t ^ (t >> 15)).wrapping_mul(1 | a);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        (((t ^ (t >> 14)) as u64) as f64 / 4_294_967_296.0) as f32
    }
}

fn mix(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * k,
        a[1] + (b[1] - a[1]) * k,
        a[2] + (b[2] - a[2]) * k,
    ]
}

/// Аддитивно добавить мягкую точку радиуса `r` в буфер.
#[allow(clippy::too_many_arguments)]
fn splat(
    out: &mut [u8],
    w: u32,
    h: u32,
    x: f32,
    y: f32,
    r: f32,
    col: [f32; 3],
    alpha: f32,
    over: bool,
) {
    if r <= 0.05 || alpha <= 0.0 || !x.is_finite() || !y.is_finite() {
        return;
    }
    let pad = r + 1.0;
    let x0 = ((x - pad).floor().max(0.0)) as i32;
    let x1 = ((x + pad).ceil().min(w as f32 - 1.0)) as i32;
    let y0 = ((y - pad).floor().max(0.0)) as i32;
    let y1 = ((y + pad).ceil().min(h as f32 - 1.0)) as i32;
    if x1 < x0 || y1 < y0 {
        return;
    }
    let cr = col[0] * alpha;
    let cg = col[1] * alpha;
    let cb = col[2] * alpha;
    for py in y0..=y1 {
        let dy = py as f32 + 0.5 - y;
        for px in x0..=x1 {
            let dx = px as f32 + 0.5 - x;
            let d = (dx * dx + dy * dy).sqrt();
            let cov = (r - d + 0.5).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let i = ((py as u32 * w + px as u32) * 4) as usize;
            if over {
                // светлый фон: обычное наложение с альфой (аддитивно белое на белом не видно)
                let a = (alpha * cov).clamp(0.0, 1.0);
                let v = |old: u8, c: f32| -> u8 {
                    (old as f32 * (1.0 - a) + c * a).clamp(0.0, 255.0) as u8
                };
                out[i] = v(out[i], col[0]);
                out[i + 1] = v(out[i + 1], col[1]);
                out[i + 2] = v(out[i + 2], col[2]);
            } else {
                let v = |old: u8, add: f32| -> u8 { (old as f32 + add * cov).clamp(0.0, 255.0) as u8 };
                out[i] = v(out[i], cr);
                out[i + 1] = v(out[i + 1], cg);
                out[i + 2] = v(out[i + 2], cb);
            }
            out[i + 3] = 255;
        }
    }
}

/// Аддитивно добавить гауссово пятно (как `spot_kernel` в dotsphere).
#[allow(clippy::too_many_arguments)]
fn splat_gauss(
    out: &mut [u8],
    w: u32,
    h: u32,
    x: f32,
    y: f32,
    r: i32,
    sigma: f32,
    rgb: [f32; 3],
    gain: f32,
    over: bool,
) {
    let r = r.max(1);
    let inv = 1.0 / (2.0 * sigma * sigma);
    let x0 = (x.floor() as i32 - r).max(0);
    let x1 = (x.ceil() as i32 + r).min(w as i32 - 1);
    let y0 = (y.floor() as i32 - r).max(0);
    let y1 = (y.ceil() as i32 + r).min(h as i32 - 1);
    for py in y0..=y1 {
        for px in x0..=x1 {
            let dx = px as f32 - x;
            let dy = py as f32 - y;
            let k = (-(dx * dx + dy * dy) * inv).exp();
            if k < 0.02 {
                continue;
            }
            let i = ((py as u32 * w + px as u32) * 4) as usize;
            if over {
                // на светлом фоне `gain` — это альфа (0..1), рисуем обычным наложением
                let a = (k * gain).clamp(0.0, 1.0);
                for c in 0..3 {
                    out[i + c] = (out[i + c] as f32 * (1.0 - a) + rgb[c] * a).clamp(0.0, 255.0) as u8;
                }
            } else {
                let add = k * gain;
                for c in 0..3 {
                    out[i + c] = (out[i + c] as f32 + rgb[c] * add).clamp(0.0, 255.0) as u8;
                }
            }
            out[i + 3] = 255;
        }
    }
}

/// Мягкая радиальная дымка в центре (аддитивно).
#[allow(clippy::too_many_arguments)]
fn halo(out: &mut [u8], w: u32, h: u32, cx: f32, cy: f32, radius: f32, col0: [f32; 3], a0: f32, col1: [f32; 3], a1: f32) {
    if radius <= 1.0 {
        return;
    }
    let x0 = ((cx - radius).floor().max(0.0)) as i32;
    let x1 = ((cx + radius).ceil().min(w as f32 - 1.0)) as i32;
    let y0 = ((cy - radius).floor().max(0.0)) as i32;
    let y1 = ((cy + radius).ceil().min(h as f32 - 1.0)) as i32;
    for py in y0..=y1 {
        for px in x0..=x1 {
            let dx = px as f32 + 0.5 - cx;
            let dy = py as f32 + 0.5 - cy;
            let d = (dx * dx + dy * dy).sqrt() / radius;
            if d >= 1.0 {
                continue;
            }
            let (c, a) = if d < 0.55 {
                let k = d / 0.55;
                (mix(col0, col1, k), a0 + (a1 - a0) * k)
            } else {
                let k = (d - 0.55) / 0.45;
                (col1, a1 * (1.0 - k) * (1.0 - k))
            };
            let i = ((py as u32 * w + px as u32) * 4) as usize;
            let v = |old: u8, add: f32| -> u8 { (old as f32 + add).clamp(0.0, 255.0) as u8 };
            out[i] = v(out[i], c[0] * a);
            out[i + 1] = v(out[i + 1], c[1] * a);
            out[i + 2] = v(out[i + 2], c[2] * a);
            out[i + 3] = 255;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FlareStage {
    Idle,
    Rise,
    Hold,
    Fall,
}

/// Состояние «разлёта» для «сферы динамической» (порт Flare из dotsphere).
struct FlareState {
    stage: FlareStage,
    t0: f32,
    v0: f32,
    value: f32,
    last_hit: f32,
}

impl FlareState {
    fn new() -> Self {
        Self {
            stage: FlareStage::Idle,
            t0: 0.0,
            v0: 0.0,
            value: 0.0,
            last_hit: -10.0,
        }
    }
    fn click(&mut self, t: f32) {
        self.stage = FlareStage::Rise;
        self.t0 = t;
        self.v0 = self.value;
    }
    fn update(&mut self, t: f32, p: &DotSphereParams) {
        match self.stage {
            FlareStage::Rise => {
                let progress = (t - self.t0) / (p.flare_rise + p.flare_delay).max(0.02);
                if progress >= 1.0 {
                    self.stage = FlareStage::Hold;
                    self.t0 = t;
                    self.value = 1.0;
                } else {
                    self.value = self.v0 + (1.0 - self.v0) * smoothstep(progress);
                }
            }
            FlareStage::Hold => {
                if t - self.t0 >= p.flare_hold {
                    self.stage = FlareStage::Fall;
                    self.t0 = t;
                    self.v0 = 1.0;
                }
            }
            FlareStage::Fall => {
                let progress = (t - self.t0) / (p.flare_fall + p.flare_delay).max(0.02);
                if progress >= 1.0 {
                    self.stage = FlareStage::Idle;
                    self.value = 0.0;
                } else {
                    self.value = self.v0 * (1.0 - smoothstep(progress));
                }
            }
            FlareStage::Idle => {}
        }
    }
    /// Разлёт для точки с задержкой `delay` в момент `t`.
    fn amount(&self, t: f32, delay: f32, p: &DotSphereParams) -> f32 {
        match self.stage {
            FlareStage::Idle => 0.0,
            FlareStage::Hold => 1.0,
            FlareStage::Rise => {
                let prog = (t - delay - self.t0) / p.flare_rise.max(0.02);
                self.v0 + (1.0 - self.v0) * smoothstep(prog)
            }
            FlareStage::Fall => {
                let prog = (t - delay - self.t0) / p.flare_fall.max(0.02);
                1.0 - smoothstep(prog)
            }
        }
    }
}

/// Движок визуализаций (геометрия создаётся один раз, при смене числа точек — пересобирается).
pub struct Vis {
    sphere: Vec<[f32; 5]>,
    sphere_n: usize,
    dots: Vec<[f32; 4]>,
    dots_n: usize,
    flare: FlareState,
}

impl Default for Vis {
    fn default() -> Self {
        Self::new()
    }
}

impl Vis {
    pub fn new() -> Self {
        let mut v = Self {
            sphere: Vec::new(),
            sphere_n: 0,
            dots: Vec::new(),
            dots_n: 0,
            flare: FlareState::new(),
        };
        v
    }

    fn ensure_sphere(&mut self, n: usize) {
        if self.sphere_n == n {
            return;
        }
        self.sphere_n = n;
        self.sphere.clear();
        self.sphere.reserve(n);
        let mut rnd = mulberry32(2026_1228);
        for _ in 0..n {
            let th = rnd() * std::f32::consts::TAU;
            let ph = (2.0 * rnd() - 1.0).clamp(-1.0, 1.0).acos();
            let r = 1.0 + rnd() * 0.30;
            self.sphere.push([ph.sin() * th.cos(), ph.sin() * th.sin(), ph.cos(), r, rnd()]);
        }
    }

    /// Точки «сферы динамической»: спираль Фибоначчи + гауссов шум 0.05 (порт make_sphere).
    fn ensure_dots(&mut self, n: usize) {
        if self.dots_n == n {
            return;
        }
        self.dots_n = n;
        self.dots.clear();
        self.dots.reserve(n);
        let mut rnd = mulberry32(4242_7700);
        let golden = std::f32::consts::PI * (1.0 + 5.0f32.sqrt());
        let nf = n.max(1) as f32;
        for i in 0..n {
            let k = i as f32 + 0.5;
            let phi = (1.0 - 2.0 * k / nf).clamp(-1.0, 1.0).acos();
            let theta = golden * k;
            let mut x = theta.cos() * phi.sin();
            let mut y = phi.cos();
            let mut z = theta.sin() * phi.sin();
            // нормальный шум N(0, 0.05) — сумма трёх равномерных (Box-Muller не нужен)
            let nrm = |r: &mut dyn FnMut() -> f32| -> f32 {
                (r() + r() + r() + r() - 2.0) * 0.05 * 1.732
            };
            x += nrm(&mut rnd);
            y += nrm(&mut rnd);
            z += nrm(&mut rnd);
            let len = (x * x + y * y + z * z).sqrt().max(1e-6);
            self.dots.push([x / len, y / len, z / len, rnd()]);
        }
    }

    /// Отрисовать кадр. `bands` — (bass, mid, high) 0..1.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        w: u32,
        h: u32,
        mode: VisMode,
        t: f32,
        bands: [f32; 3],
        sphere: &SphereParams,
        dots: &DotSphereParams,
        accent: [u8; 3],
        accent2: [u8; 3],
        bg: [u8; 3],
        out: &mut Vec<u8>,
    ) {
        let len = (w * h * 4) as usize;
        out.clear();
        out.resize(len, 0);
        for px in out.chunks_exact_mut(4) {
            px[0] = bg[0];
            px[1] = bg[1];
            px[2] = bg[2];
            px[3] = 255;
        }
        let lum = (bg[0] as f32 * 0.2126 + bg[1] as f32 * 0.7152 + bg[2] as f32 * 0.0722) / 255.0;
        let light = lum > 0.5;
        let a = [accent[0] as f32, accent[1] as f32, accent[2] as f32];
        let a2 = [accent2[0] as f32, accent2[1] as f32, accent2[2] as f32];
        let bass = bands[0].max(0.0);
        let mid = bands[1].max(0.0);
        let high = bands[2].max(0.0);
        match mode {
            VisMode::Sphere => self.render_sphere(w, h, t, [bass, mid, high], sphere, a, a2, light, out),
            VisMode::DotSphere => {
                self.render_dot_sphere(w, h, t, bass.clamp(0.0, 1.0), dots, a, light, out)
            }
            VisMode::None => {}
        }
    }

    // -- «Сфера» (Synesthesia) ------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn render_sphere(
        &mut self,
        w: u32,
        h: u32,
        t: f32,
        b: [f32; 3],
        prm: &SphereParams,
        accent: [f32; 3],
        accent2: [f32; 3],
        light: bool,
        out: &mut Vec<u8>,
    ) {
        let n = prm.count.max(0.0).round() as usize;
        self.ensure_sphere(n);
        if n == 0 {
            return;
        }
        let r = prm.react.max(0.0);
        let b = [b[0] * r, b[1] * r, b[2] * r];
        let wf = w as f32;
        let hf = h as f32;
        let size = w.min(h) as f32;
        let cx = wf / 2.0;
        let cy = hf / 2.0;
        let base_r = size * prm.size.max(0.0);
        let cam_z = 2.6f32;
        let focal = base_r * cam_z;
        let unit = size / 280.0 * prm.dot.max(0.0);

        if !light {
            halo(out, w, h, cx, cy, wf.max(hf) * 0.72, accent, 0.07 + b[0] * 0.12, accent2, 0.04 + b[0] * 0.05);
        }

        let white = [236.0f32, 242.0, 255.0];
        let yaw = t * prm.spin;
        let (cyw, syw) = (fcos(yaw), fsin(yaw));
        let spec = |u: f32| -> f32 {
            let low = b[0] * (1.0 - u * 0.75);
            let midv = b[1] * (0.25 + 0.75 * fsin(u * 9.1 + t * 1.7).powi(2));
            let hi = b[2] * (fsin(t * 9.3 + u * 47.0).powi(2)) * u;
            (low + midv * 0.7 + hi * 0.8).min(1.0)
        };
        let bright_gain = prm.bright.max(0.0);

        for (i, d) in self.sphere.iter().enumerate() {
            let (dx, dy, dz, shell, seed) = (d[0], d[1], d[2], d[3], d[4]);
            let fa = spec(seed);
            let wob = fsin(t * 2.0 + seed * 37.0 + i as f32 * 0.35) * fa * prm.wobble;
            let rad = shell * (1.0 + b[0] * prm.bass);
            let x = dx * rad + wob;
            let y = dy * rad + wob;
            let z = dz * rad + wob;
            let x1 = cyw * x + syw * z;
            let z1 = -syw * x + cyw * z;
            let denom = cam_z - z1;
            if denom < 0.3 {
                continue;
            }
            let scale = focal / denom;
            let sx = cx + x1 * scale;
            let sy = cy - y * scale;
            if sx < -4.0 || sx > wf + 4.0 || sy < -4.0 || sy > hf + 4.0 {
                continue;
            }
            let front = ((z1 * 0.5 / 1.2) + 0.5).clamp(0.0, 1.0);
            let tw = 0.85 + 0.15 * fsin(t * (1.1 + seed * 2.4) + seed * 40.0);
            let bright =
                ((0.70 + 0.60 * front) * (0.62 + 0.55 * fa) * tw * bright_gain).clamp(0.0, 1.4);
            let col = if prm.color_hex != 0 {
                let h = prm.color_hex;
                [
                    ((h >> 16) & 255) as f32,
                    ((h >> 8) & 255) as f32,
                    (h & 255) as f32,
                ]
            } else if light {
                // на светлом фоне — цветными чернилами темы, а не белым
                mix(accent, accent2, seed)
            } else {
                let tint = mix(accent, accent2, seed);
                mix(white, tint, 0.30)
            };
            // чёткая точка: маленькое ядро и узкая сигма (широкий гаусс даёт «мутность»)
            let r_dot = (0.58 + 0.36 * front) * unit;
            let gain = if light { (bright * 0.95).clamp(0.0, 1.0) } else { bright * 0.92 };
            splat_gauss(
                out, w, h, sx, sy,
                1.max((r_dot * 1.4).round() as i32),
                (r_dot * 0.50).max(0.30),
                col,
                gain,
                light,
            );
            if fa > 0.5 && bright_gain > 0.0 {
                splat(out, w, h, sx, sy, r_dot * 2.0, col, bright * 0.10 * fa, light);
            }
        }
    }

    // -- «Сфера динамическая» (порт dotsphere) --------------------------------

    fn render_dot_sphere(
        &mut self,
        w: u32,
        h: u32,
        t: f32,
        audio: f32,
        prm: &DotSphereParams,
        accent: [f32; 3],
        light: bool,
        out: &mut Vec<u8>,
    ) {
        let n = prm.n_dots.max(0.0).round() as usize;
        self.ensure_dots(n);
        if n == 0 {
            return;
        }
        // разлёт запускается от громкого звука (в оригинале — по клику)
        if audio > 0.7 && t - self.flare.last_hit > 1.5 && self.flare.stage == FlareStage::Idle {
            self.flare.last_hit = t;
            self.flare.click(t);
        }
        self.flare.update(t, prm);

        let wf = w as f32;
        let hf = h as f32;
        let size = w.min(h) as f32;
        let cx = wf * 0.5;
        let cy = hf * 0.5;
        let yaw = t * prm.spin;
        let (cyw, syw) = (fcos(yaw), fsin(yaw));
        let (ct, st) = (fcos(prm.tilt), fsin(prm.tilt));
        let sphere_r = prm.radius.max(0.05);
        let cam_z = prm.cam_z.max(0.2);
        // как в python: рендер в половинном разрешении окна 820 (буфер ~400 px ≈ та же шкала)
        let scale_k = prm.focal * 0.5 * (size / 410.0);
        let sigma = (prm.dot_size * 0.62 / prm.clarity.max(0.05)).max(0.15);
        let kr = prm.dot_size.max(1.0).round() as i32;
        let rgb = if prm.color_hex == 0 {
            // «Авто»: на тёмных темах — холодный белый с оттенком акцента, на светлых — акцент
            if light {
                mix(accent, [0.0, 0.0, 0.0], 0.12)
            } else {
                mix([244.0, 248.0, 255.0], accent, 0.18)
            }
        } else {
            let h = prm.color_hex;
            [
                ((h >> 16) & 255) as f32,
                ((h >> 8) & 255) as f32,
                (h & 255) as f32,
            ]
        };
        let gain = prm.dot_gain.max(0.0);
        let glow = prm.glow_gain.max(0.0) * 0.02;
        let audio_r = 1.0 + prm.audio_gain * audio;

        let breath_cycle = (prm.t_inhale + prm.t_exhale + prm.t_return).max(0.05);
        let d_dly = prm.breath_delay.max(0.0);
        let dot_n = self.dots.len();
        for i in 0..dot_n {
            let d = self.dots[i];
            let (dx, dy, dz, seed) = (d[0], d[1], d[2], d[3]);
            // 1. своё дыхание у каждой точки (задержка растёт с seed)
            let x = t - seed * d_dly;
            let breath = if !prm.animate_breath || x <= 0.0 {
                1.0
            } else {
                let cyc = x % breath_cycle;
                if cyc < prm.t_inhale {
                    1.0 + (prm.breath_top - 1.0) * smoothstep(cyc / prm.t_inhale.max(0.01))
                } else if cyc < prm.t_inhale + prm.t_exhale {
                    prm.breath_top
                        + (prm.breath_low - prm.breath_top)
                            * smoothstep((cyc - prm.t_inhale) / prm.t_exhale.max(0.01))
                } else {
                    prm.breath_low
                        + (1.0 - prm.breath_low)
                            * smootherstep((cyc - prm.t_inhale - prm.t_exhale) / prm.t_return.max(0.01))
                }
            };
            let radius = sphere_r * breath * audio_r;
            // 2. поворот: Y (yaw), затем X (tilt)
            let px = dx * radius;
            let py = dy * radius;
            let pz = dz * radius;
            let x1 = cyw * px + syw * pz;
            let z1 = -syw * px + cyw * pz;
            let vx0 = x1;
            let vy0 = ct * py - st * z1;
            let vz0 = st * py + ct * z1;
            // 3. разлёт: объём схлопывается в плоскость, точки растекаются (каждая со своей задержкой)
            let fl = self.flare.amount(t, seed * prm.flare_delay.max(0.0), prm);
            // дрожание частиц (как у обычной сферы): сильнее при звуке
            let wob = if prm.wobble > 0.0 {
                fsin(t * 2.0 + seed * 37.0 + i as f32 * 0.35) * prm.wobble * (0.45 + 1.4 * audio)
            } else {
                0.0
            };
            let mut vx = vx0 + wob;
            let mut vy = vy0 + wob;
            let mut vz = vz0;
            if fl > 0.001 {
                let spread = 1.0 + fl * prm.hit_gain * (0.12 + 0.55 * seed);
                vx *= spread;
                vy *= spread;
                vz *= 1.0 - prm.hit_flat * fl;
            }
            // 4. перспектива (как в python: FOCAL * (size/820) / (CAM_Z - z), половинный масштаб)
            let denom = cam_z - vz;
            if denom < 0.25 {
                continue;
            }
            let scale = scale_k / denom;
            let sx = cx + vx * scale;
            let sy = cy - vy * scale;
            if sx < -8.0 || sx > wf + 8.0 || sy < -8.0 || sy > hf + 8.0 {
                continue;
            }
            // 5. яркость: лимб ярче центра, зад тусклее, своё мерцание
            let limb = ((vx * vx + vy * vy).sqrt() / sphere_r).clamp(0.0, 1.0);
            let front = ((vz / sphere_r) * 0.5 + 0.5).clamp(0.0, 1.0);
            let depth = prm.depth_low + (1.0 - prm.depth_low) * front.powf(prm.depth_pow.max(0.05));
            let twinkle = 0.75 + 0.25 * fsin(t * (1.3 + 2.7 * seed) + seed * 40.0);
            let bright = (0.56 + 0.52 * limb) * depth * twinkle;
            // 6. гауссово пятно точки (калибровка: DOT_GAIN=100 → ~1.1 к цвету на центр пятна)
            if light {
                // светлый фон: наложение с альфой; DOT_GAIN влияет на насыщенность
                let a = (bright * (0.55 + gain * 0.0045)).clamp(0.0, 1.0);
                splat_gauss(out, w, h, sx, sy, kr, sigma, rgb, a, true);
            } else {
                let k_gain = gain * 0.011;
                splat_gauss(out, w, h, sx, sy, kr, sigma, rgb, bright * k_gain, false);
                if glow > 0.001 {
                    splat_gauss(out, w, h, sx, sy, kr * 3, sigma * 3.0, rgb, bright * glow * 0.011, false);
                }
            }
        }
    }

}
