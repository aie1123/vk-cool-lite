use crate::telemetry::TelemetrySnapshot;
use crate::usb_display::{FRAME_BYTES, FRAME_HEIGHT, FRAME_WIDTH};
use crate::vk03::media::{Player, View};
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView};
use std::path::Path;
use std::time::Duration;

mod classic;

const PIXEL_COUNT: usize = (FRAME_WIDTH * FRAME_HEIGHT) as usize;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    Builtin,
    Image,
    Gif,
    Video,
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BuiltinTheme {
    Glacier,
    Daylight,
    Sky,
    Mint,
    Aurora,
    Precision,
}

impl BuiltinTheme {
    pub fn is_light(self) -> bool {
        matches!(self, Self::Glacier | Self::Daylight | Self::Sky | Self::Mint)
    }
}

impl Default for BuiltinTheme {
    fn default() -> Self {
        Self::Glacier
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct DisplayConfig {
    pub classic_builtin: classic::Layout,
    pub classic_media: classic::Layout,
    pub sources: crate::telemetry::sensors::Bindings,
    pub media_kind: MediaKind,
    pub builtin_theme: BuiltinTheme,
    pub media_path: Option<String>,
    pub fps: u32, // 0 = Static, 15, 24, 30
    pub brightness: u8,
    pub pushing: bool,
    pub studio: bool,
    pub sleep_off: bool,
    pub swap_rb: bool,
    pub show_cpu_temp: bool,
    pub show_cpu_usage: bool,
    pub show_cpu_power: bool,
    pub show_cpu_freq: bool,
    pub show_gpu_temp: bool,
    pub show_gpu_usage: bool,
    pub show_gpu_power: bool,
    pub show_gpu_freq: bool,
    pub show_ram_usage: bool,
    pub show_clock: bool,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            classic_builtin: Default::default(),
            classic_media: Default::default(),
            sources: Default::default(),
            media_kind: MediaKind::Builtin,
            builtin_theme: BuiltinTheme::Glacier,
            media_path: None,
            fps: 24,
            brightness: 88,
            pushing: true,
            studio: false,
            sleep_off: false,
            swap_rb: true,
            show_cpu_temp: true,
            show_cpu_usage: true,
            show_cpu_power: false,
            show_cpu_freq: false,
            show_gpu_temp: true,
            show_gpu_usage: false,
            show_gpu_power: false,
            show_gpu_freq: false,
            show_ram_usage: false,
            show_clock: true,
        }
    }
}

/// One RGB565 frame shared by preview and output. The decoder owns a two-frame
/// bounded RGBA queue and seeks at EOF. Clip duration never determines memory use.
pub struct DecodedMedia {
    pixels: Vec<u16>,
    stream: Option<Player>,
    warning: Option<String>,
}

impl DecodedMedia {
    fn still(pixels: Vec<u16>) -> Self {
        Self {
            pixels,
            stream: None,
            warning: None,
        }
    }

    pub fn fallback(theme: &BuiltinTheme, error: String) -> Self {
        let mut fallback = Self::still(generate_builtin_theme(theme));
        fallback.warning = Some(format!("原背景不可用，已恢复内置表盘。{error}"));
        fallback
    }

    fn update(&mut self, frame: &image::RgbaImage) {
        for (pixel, src) in self.pixels.iter_mut().zip(frame.as_raw().chunks_exact(4)) {
            *pixel = pack_rgb565(src[0], src[1], src[2]);
        }
    }

    pub fn advance(&mut self, wait: Duration) -> Result<bool, String> {
        let Some(player) = &self.stream else {
            return Ok(false);
        };
        let Some(next) = player.next(wait)? else {
            return Ok(false);
        };
        self.update(&next);
        Ok(true)
    }

    #[cfg(test)]
    pub(crate) fn pixels(&self) -> &[u16] {
        &self.pixels
    }
}

pub struct FrameCompositor {
    media: DecodedMedia,
    first_output: bool,
    pub playback_error: Option<String>,
    font: Option<FontArc>,
    /// Reusable working RGB565 pixel buffer (zero per-frame heap allocation)
    work_pixels: Vec<u16>,
    /// Reusable wire byte buffer (460,800 bytes)
    out_bytes: Vec<u8>,
    bounds: [classic::Bounds; 4],
}

impl FrameCompositor {
    pub fn new(initial_theme: &BuiltinTheme) -> Self {
        let font = load_system_font();
        Self {
            media: DecodedMedia::still(generate_builtin_theme(initial_theme)),
            first_output: true,
            playback_error: None,
            font,
            work_pixels: vec![0u16; PIXEL_COUNT],
            out_bytes: vec![0u8; FRAME_BYTES],
            bounds: Default::default(),
        }
    }

    pub fn replace_media(&mut self, mut decoded: DecodedMedia) {
        self.playback_error = decoded.warning.take();
        self.media = decoded;
        self.first_output = true;
    }

    /// Pause keeps a preview frame, but drops the stream and unblocks its sender.
    pub fn retain_first_frame(&mut self) {
        self.media.stream = None;
    }

    pub fn frame_count(&self) -> usize {
        usize::from(!self.media.pixels.is_empty())
    }

    pub fn playing(&self) -> bool {
        self.media.stream.is_some()
    }

    // Swap two reusable byte buffers. Preview can render again as soon as
    // this returns, even while the previous USB write is still in progress.
    pub fn prepare_wire(
        &mut self,
        cfg: &DisplayConfig,
        telemetry: &TelemetrySnapshot,
        wire: &mut Vec<u8>,
    ) {
        self.render_next_rgb565(cfg, telemetry, true);
        std::mem::swap(wire, &mut self.out_bytes);
    }

    /// Compose directly into reusable RGB565 buffers with integer LUT brightness.
    pub fn render_next_rgb565(
        &mut self,
        cfg: &DisplayConfig,
        telemetry: &TelemetrySnapshot,
        advance_frame: bool,
    ) -> &[u8] {
        if advance_frame {
            if self.first_output {
                self.first_output = false;
            } else if let Err(error) = self.media.advance(Duration::from_millis(3)) {
                self.media.stream = None;
                self.playback_error = Some(error);
            }
        }
        self.work_pixels.copy_from_slice(&self.media.pixels);

        let is_light_hud = cfg.media_kind == MediaKind::Builtin && cfg.builtin_theme.is_light();
        self.bounds = self.draw_hud(cfg, telemetry, is_light_hud);

        // Apply brightness + optional RB channel swap via precomputed integer LUT (zero float ops per pixel)
        let b = cfg.brightness.min(100) as u32;
        let mut r_lut = [0u16; 32];
        let mut g_lut = [0u16; 64];
        let mut b_lut = [0u16; 32];
        for i in 0..32 {
            r_lut[i] = ((i as u32 * b + 50) / 100).min(31) as u16;
            b_lut[i] = r_lut[i];
        }
        for i in 0..64 {
            g_lut[i] = ((i as u32 * b + 50) / 100).min(63) as u16;
        }

        if cfg.swap_rb {
            for (i, &px) in self.work_pixels.iter().enumerate() {
                let r = r_lut[((px >> 11) & 0x1F) as usize];
                let g = g_lut[((px >> 5) & 0x3F) as usize];
                let bl = b_lut[(px & 0x1F) as usize];
                let out_px = (bl << 11) | (g << 5) | r;
                let bytes = out_px.to_le_bytes();
                self.out_bytes[i * 2] = bytes[0];
                self.out_bytes[i * 2 + 1] = bytes[1];
            }
        } else if cfg.brightness >= 100 {
            for (i, &px) in self.work_pixels.iter().enumerate() {
                let bytes = px.to_le_bytes();
                self.out_bytes[i * 2] = bytes[0];
                self.out_bytes[i * 2 + 1] = bytes[1];
            }
        } else {
            for (i, &px) in self.work_pixels.iter().enumerate() {
                let r = r_lut[((px >> 11) & 0x1F) as usize];
                let g = g_lut[((px >> 5) & 0x3F) as usize];
                let bl = b_lut[(px & 0x1F) as usize];
                let out_px = (r << 11) | (g << 5) | bl;
                let bytes = out_px.to_le_bytes();
                self.out_bytes[i * 2] = bytes[0];
                self.out_bytes[i * 2 + 1] = bytes[1];
            }
        }

        &self.out_bytes
    }
}

/// Lock-free media decoding function — safe to run on background threads without blocking UI or USB push.
pub fn decode_media_frames(
    kind: &MediaKind,
    theme: &BuiltinTheme,
    path: Option<&str>,
    target_fps: u32,
) -> Result<DecodedMedia, String> {
    let detected = match path {
        Some(p) if *kind != MediaKind::Builtin => detect_media_kind(p),
        _ => kind.clone(),
    };

    match detected {
        MediaKind::Builtin => Ok(DecodedMedia::still(generate_builtin_theme(theme))),
        MediaKind::Image => {
            let p = path.ok_or("未提供图片路径")?;
            let img = image::open(p).map_err(|e| format!("无法打开图片: {e}"))?;
            Ok(DecodedMedia::still(resize_cover_480_to_rgb565(&img)))
        }
        MediaKind::Gif | MediaKind::Video => {
            let path = path.ok_or("未提供视频或 GIF 路径")?;
            let playing = target_fps > 0;
            let player = Player::open(
                path,
                View::default(),
                target_fps.clamp(10, 60) as u8,
                (FRAME_WIDTH, FRAME_HEIGHT),
                playing,
            )?;
            let first = player
                .next(Duration::from_secs(6))?
                .ok_or("读取首帧超时")?;
            let mut media = DecodedMedia::still(vec![0; PIXEL_COUNT]);
            media.update(&first);
            if playing {
                media.stream = Some(player);
            }
            Ok(media)
        }
    }
}

pub fn detect_media_kind(path: &str) -> MediaKind {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "gif" => MediaKind::Gif,
        "png" | "jpg" | "jpeg" | "webp" | "bmp" => MediaKind::Image,
        _ => MediaKind::Video,
    }
}

/// Generate crisp 480x480 procedural themes (4 bright light faces + 2 high-contrast dark faces).
fn generate_builtin_theme(theme: &BuiltinTheme) -> Vec<u16> {
    let mut pixels = vec![0u16; PIXEL_COUNT];
    let w = FRAME_WIDTH as f32;
    let h = FRAME_HEIGHT as f32;
    let cx = 240.0f32;
    let cy = 256.0f32;

    match theme {
        BuiltinTheme::Glacier => {
            // Crisp bright ice-white studio backdrop + pure white analog dial face
            for y in 0..FRAME_HEIGHT {
                for x in 0..FRAME_WIDTH {
                    let u = x as f32 / w;
                    let v = y as f32 / h;
                    let t = (u * 0.35 + v * 0.65).clamp(0.0, 1.0);
                    let r = 244.0 - t * 24.0;
                    let g = 249.0 - t * 14.0;
                    let b = 255.0 - t * 6.0;
                    pixels[(y * FRAME_WIDTH + x) as usize] = pack_rgb565(r as u8, g as u8, b as u8);
                }
            }
        }
        BuiltinTheme::Daylight => {
            // Warm Swiss gallery white + subtle precision 60s track ring
            for y in 0..FRAME_HEIGHT {
                for x in 0..FRAME_WIDTH {
                    let v = y as f32 / h;
                    let r = 253.0 - v * 10.0;
                    let g = 252.0 - v * 12.0;
                    let b = 248.0 - v * 16.0;
                    pixels[(y * FRAME_WIDTH + x) as usize] = pack_rgb565(r as u8, g as u8, b as u8);
                }
            }
        }
        BuiltinTheme::Sky => {
            // Luminous sky-blue-to-white airy gradient + crisp sky track ring
            for y in 0..FRAME_HEIGHT {
                for x in 0..FRAME_WIDTH {
                    let u = x as f32 / w;
                    let v = y as f32 / h;
                    let t = (u * 0.25 + v * 0.75).clamp(0.0, 1.0);
                    let r = 207.0 + t * 44.0;
                    let g = 235.0 + t * 18.0;
                    let b = 254.0;
                    pixels[(y * FRAME_WIDTH + x) as usize] = pack_rgb565(r.min(255.0) as u8, g.min(255.0) as u8, b as u8);
                }
            }
        }
        BuiltinTheme::Mint => {
            // Fresh pale mint-ceramic bright backdrop + pure white watch face + forest-teal ticks
            for y in 0..FRAME_HEIGHT {
                for x in 0..FRAME_WIDTH {
                    let u = x as f32 / w;
                    let v = y as f32 / h;
                    let t = (u * 0.35 + v * 0.65).clamp(0.0, 1.0);
                    let r = 236.0 - t * 28.0;
                    let g = 253.0 - t * 10.0;
                    let b = 245.0 - t * 18.0;
                    pixels[(y * FRAME_WIDTH + x) as usize] = pack_rgb565(r as u8, g as u8, b as u8);
                }
            }
        }
        BuiltinTheme::Aurora => {
            // Smooth silk aurora ribbons on deep midnight slate + luminous track ring
            for y in 0..FRAME_HEIGHT {
                for x in 0..FRAME_WIDTH {
                    let u = x as f32 / w;
                    let v = y as f32 / h;
                    let wave1 = (u * 4.2 + v * 1.4).sin() * 0.16 + 0.42;
                    let band1 = (-((v - wave1) * 5.2).powi(2)).exp();
                    let wave2 = (u * 3.1 - v * 1.1 + 1.8).cos() * 0.14 + 0.60;
                    let band2 = (-((v - wave2) * 4.5).powi(2)).exp();
                    let dx = u - 0.5;
                    let dy = v - 0.5;
                    let vig = (1.0 - (dx * dx + dy * dy).sqrt() * 0.65).clamp(0.45, 1.0);
                    let r = (10.0 + band1 * 22.0 + band2 * 95.0) * vig;
                    let g = (18.0 + band1 * 185.0 + band2 * 105.0) * vig;
                    let b = (36.0 + band1 * 210.0 + band2 * 225.0) * vig;
                    pixels[(y * FRAME_WIDTH + x) as usize] = pack_rgb565(
                        r.clamp(0.0, 255.0) as u8,
                        g.clamp(0.0, 255.0) as u8,
                        b.clamp(0.0, 255.0) as u8,
                    );
                }
            }
        }
        BuiltinTheme::Precision => {
            // High-contrast obsidian luxury chronograph + bold luminous watch indices
            for y in 0..FRAME_HEIGHT {
                for x in 0..FRAME_WIDTH {
                    let dx = x as f32 - cx;
                    let dy = y as f32 - cy;
                    let dist = (dx * dx + dy * dy).sqrt();
                    let radial = (1.0 - (dist / 290.0).min(1.0)).powf(1.5);
                    let r = 13.0 + radial * 18.0;
                    let g = 18.0 + radial * 24.0;
                    let b = 28.0 + radial * 32.0;
                    pixels[(y * FRAME_WIDTH + x) as usize] = pack_rgb565(r as u8, g as u8, b as u8);
                }
            }
        }
    }

    pixels
}

fn draw_watch_ticks_565(
    pixels: &mut [u16],
    cx: f32,
    cy: f32,
    r_outer: f32,
    scale: f32,
    major_col: [u8; 4],
    minor_col: [u8; 4],
    cardinal_col: [u8; 4],
) {
    for i in 0..60 {
        let a = (i as f32 / 60.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let is_cardinal = i % 15 == 0;
        let is_major = i % 5 == 0;
        let (r_in, hw, col) = if is_cardinal {
            (r_outer - 20.0 * scale, 3.4, cardinal_col)
        } else if is_major {
            (r_outer - 15.0 * scale, 2.3, major_col)
        } else {
            (r_outer - 7.0 * scale, 1.0, minor_col)
        };
        draw_capsule_line_565(
            pixels,
            cx + a.cos() * r_in,
            cy + a.sin() * r_in,
            cx + a.cos() * r_outer,
            cy + a.sin() * r_outer,
            hw * scale,
            col,
        );
    }
}

pub(crate) fn load_system_font() -> Option<FontArc> {
    let candidates = [
        r"C:\Windows\Fonts\segoeuib.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\consolab.ttf",
        r"C:\Windows\Fonts\arialbd.ttf",
        r"C:\Windows\Fonts\arial.ttf",
    ];
    for p in candidates {
        if Path::new(p).exists() {
            if let Ok(bytes) = std::fs::read(p) {
                if let Ok(font) = FontArc::try_from_vec(bytes) {
                    return Some(font);
                }
            }
        }
    }
    None
}

fn resize_cover_480_to_rgb565(img: &DynamicImage) -> Vec<u16> {
    let (w, h) = img.dimensions();
    let target = FRAME_WIDTH;
    // Crop before scaling to bound intermediate memory for panoramic videos.
    let side = w.min(h);
    let cropped = img
        .crop_imm((w - side) / 2, (h - side) / 2, side, side)
        .resize_exact(target, target, FilterType::Triangle)
        .to_rgb8();

    let mut out = Vec::with_capacity(PIXEL_COUNT);
    for px in cropped.as_raw().chunks_exact(3) {
        out.push(pack_rgb565(px[0], px[1], px[2]));
    }
    out
}

#[inline]
fn pack_rgb565(r: u8, g: u8, b: u8) -> u16 {
    (((r as u16) & 0xF8) << 8) | (((g as u16) & 0xFC) << 3) | ((b as u16) >> 3)
}

#[inline]
fn blend_pixel_565(dst: &mut u16, sr: u8, sg: u8, sb: u8, alpha: u16) {
    if alpha == 0 {
        return;
    }
    if alpha >= 255 {
        *dst = pack_rgb565(sr, sg, sb);
        return;
    }
    let px = *dst;
    let dr = (((px >> 11) & 0x1F) * 255 / 31) as u16;
    let dg = (((px >> 5) & 0x3F) * 255 / 63) as u16;
    let db = ((px & 0x1F) * 255 / 31) as u16;
    let inv = 255 - alpha;
    let r = ((sr as u16 * alpha + dr * inv) / 255) as u8;
    let g = ((sg as u16 * alpha + dg * inv) / 255) as u8;
    let b = ((sb as u16 * alpha + db * inv) / 255) as u8;
    *dst = pack_rgb565(r, g, b);
}

fn fill_circle_565(pixels: &mut [u16], cx: f32, cy: f32, radius: f32, rgba: [u8; 4]) {
    let min_x = ((cx - radius - 1.5).floor() as i32).max(0);
    let max_x = ((cx + radius + 1.5).ceil() as i32).min(FRAME_WIDTH as i32 - 1);
    let min_y = ((cy - radius - 1.5).floor() as i32).max(0);
    let max_y = ((cy + radius + 1.5).ceil() as i32).min(FRAME_HEIGHT as i32 - 1);
    let base_a = rgba[3] as f32;
    for y in min_y..=max_y {
        let dy = y as f32 + 0.5 - cy;
        let row_off = (y as u32 * FRAME_WIDTH) as usize;
        for x in min_x..=max_x {
            let dx = x as f32 + 0.5 - cx;
            let dist = (dx * dx + dy * dy).sqrt();
            let cov = (radius + 0.7 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                let a = (cov * base_a).round() as u16;
                blend_pixel_565(&mut pixels[row_off + x as usize], rgba[0], rgba[1], rgba[2], a);
            }
        }
    }
}

fn draw_capsule_line_565(
    pixels: &mut [u16],
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    half_width: f32,
    rgba: [u8; 4],
) {
    let min_x = (x0.min(x1) - half_width - 1.5).floor().max(0.0) as i32;
    let max_x = (x0.max(x1) + half_width + 1.5).ceil().min(FRAME_WIDTH as f32 - 1.0) as i32;
    let min_y = (y0.min(y1) - half_width - 1.5).floor().max(0.0) as i32;
    let max_y = (y0.max(y1) + half_width + 1.5).ceil().min(FRAME_HEIGHT as f32 - 1.0) as i32;
    let vx = x1 - x0;
    let vy = y1 - y0;
    let len_sq = (vx * vx + vy * vy).max(1e-6);
    let base_a = rgba[3] as f32;

    for y in min_y..=max_y {
        let py = y as f32 + 0.5;
        let row_off = (y as u32 * FRAME_WIDTH) as usize;
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            let t = (((px - x0) * vx + (py - y0) * vy) / len_sq).clamp(0.0, 1.0);
            let dx = px - (x0 + t * vx);
            let dy = py - (y0 + t * vy);
            let dist = (dx * dx + dy * dy).sqrt();
            let cov = (half_width + 0.75 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                let a = (cov * base_a).round() as u16;
                blend_pixel_565(&mut pixels[row_off + x as usize], rgba[0], rgba[1], rgba[2], a);
            }
        }
    }
}

fn draw_ring_arc_565(
    pixels: &mut [u16],
    cx: f32,
    cy: f32,
    radius: f32,
    half_width: f32,
    start_angle: f32,
    sweep_angle: f32,
    rgba: [u8; 4],
) {
    let outer = radius + half_width + 1.5;
    let min_x = (cx - outer).floor().max(0.0) as i32;
    let max_x = (cx + outer).ceil().min(FRAME_WIDTH as f32 - 1.0) as i32;
    let min_y = (cy - outer).floor().max(0.0) as i32;
    let max_y = (cy + outer).ceil().min(FRAME_HEIGHT as f32 - 1.0) as i32;
    let base_a = rgba[3] as f32;
    let full = sweep_angle >= std::f32::consts::TAU - 0.001;

    for y in min_y..=max_y {
        let dy = y as f32 + 0.5 - cy;
        let row_off = (y as u32 * FRAME_WIDTH) as usize;
        for x in min_x..=max_x {
            let dx = x as f32 + 0.5 - cx;
            let dist = (dx * dx + dy * dy).sqrt();
            let radial_cov = (half_width + 0.75 - (dist - radius).abs()).clamp(0.0, 1.0);
            if radial_cov <= 0.0 {
                continue;
            }
            if !full {
                let ang = (dy.atan2(dx) - start_angle).rem_euclid(std::f32::consts::TAU);
                if ang > sweep_angle {
                    continue;
                }
            }
            let a = (radial_cov * base_a).round() as u16;
            blend_pixel_565(&mut pixels[row_off + x as usize], rgba[0], rgba[1], rgba[2], a);
        }
    }
}

fn blend_rounded_rect_565(pixels: &mut [u16], x0: u32, y0: u32, w: u32, h: u32, radius: u32, rgba: [u8; 4]) {
    let alpha = rgba[3] as u16;
    let r_sq = (radius * radius) as i32;

    for dy in 0..h {
        let py = y0 + dy;
        if py >= FRAME_HEIGHT {
            continue;
        }
        let row_off = (py * FRAME_WIDTH) as usize;
        for dx in 0..w {
            let px = x0 + dx;
            if px >= FRAME_WIDTH {
                continue;
            }
            let cx = if dx < radius {
                Some(radius as i32 - dx as i32)
            } else if dx >= w - radius {
                Some(dx as i32 - (w - radius - 1) as i32)
            } else {
                None
            };
            let cy = if dy < radius {
                Some(radius as i32 - dy as i32)
            } else if dy >= h - radius {
                Some(dy as i32 - (h - radius - 1) as i32)
            } else {
                None
            };
            if let (Some(rx), Some(ry)) = (cx, cy) {
                if rx * rx + ry * ry > r_sq {
                    continue;
                }
            }
            blend_pixel_565(&mut pixels[row_off + px as usize], rgba[0], rgba[1], rgba[2], alpha);
        }
    }

}

fn measure_text_width(font: &FontArc, scale: PxScale, text: &str) -> f32 {
    let scaled = font.as_scaled(scale);
    let mut total_w = 0.0f32;
    let mut prev = None;
    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            total_w += scaled.kern(p, gid);
        }
        total_w += scaled.h_advance(gid);
        prev = Some(gid);
    }
    total_w
}

fn draw_text_565(
    pixels: &mut [u16],
    font: &FontArc,
    scale: PxScale,
    text: &str,
    mut x_cursor: f32,
    y_top: f32,
    rgba: [u8; 4],
) {
    let scaled = font.as_scaled(scale);
    let baseline = y_top + scaled.ascent();
    let mut prev = None;
    let base_alpha = rgba[3] as f32;

    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            x_cursor += scaled.kern(p, gid);
        }
        let glyph = gid.with_scale_and_position(scale, ab_glyph::point(x_cursor, baseline));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                if px >= 0 && py >= 0 && px < FRAME_WIDTH as i32 && py < FRAME_HEIGHT as i32 {
                    let a = (cov * base_alpha).round().clamp(0.0, 255.0) as u16;
                    let idx = (py as u32 * FRAME_WIDTH + px as u32) as usize;
                    blend_pixel_565(&mut pixels[idx], rgba[0], rgba[1], rgba[2], a);
                }
            });
        }
        x_cursor += scaled.h_advance(gid);
        prev = Some(gid);
    }
}

#[cfg(test)]
mod classic_tests;
