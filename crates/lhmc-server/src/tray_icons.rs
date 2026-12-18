use image::imageops::FilterType;
use image::RgbaImage;
use tao::window::Icon as WindowIcon;
use tray_icon::Icon as TrayIcon;

pub const LOGO_MARK_PNG: &[u8] = include_bytes!("../../../apps/lhmc_web/public/logo-mark.png");
pub const ICON_192_PNG: &[u8] = include_bytes!("../../../apps/lhmc_web/public/icon-192.png");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayStatus {
    Online,
    Busy,
    Stopped,
    Error,
}

pub struct TrayIconSet {
    pub online: TrayIcon,
    pub busy: TrayIcon,
    pub stopped: TrayIcon,
    pub error: TrayIcon,
}

impl TrayIconSet {
    pub fn load() -> anyhow::Result<Self> {
        let base = image::load_from_memory(LOGO_MARK_PNG)?
            .resize_exact(64, 64, FilterType::Lanczos3)
            .into_rgba8();

        Ok(Self {
            online: build_badged_tray_icon(&base, [34, 197, 94, 255], false)?,
            busy: build_badged_tray_icon(&base, [245, 158, 11, 255], false)?,
            stopped: build_badged_tray_icon(&base, [148, 163, 184, 255], true)?,
            error: build_badged_tray_icon(&base, [239, 68, 68, 255], false)?,
        })
    }

    pub fn for_status(&self, status: TrayStatus) -> TrayIcon {
        match status {
            TrayStatus::Online => self.online.clone(),
            TrayStatus::Busy => self.busy.clone(),
            TrayStatus::Stopped => self.stopped.clone(),
            TrayStatus::Error => self.error.clone(),
        }
    }
}

pub fn load_window_icon() -> Option<WindowIcon> {
    let img = image::load_from_memory(LOGO_MARK_PNG)
        .ok()?
        .resize_exact(128, 128, FilterType::Lanczos3)
        .into_rgba8();
    let (w, h) = img.dimensions();
    WindowIcon::from_rgba(img.into_raw(), w, h).ok()
}

fn build_badged_tray_icon(
    base: &RgbaImage,
    dot_rgba: [u8; 4],
    desaturate: bool,
) -> anyhow::Result<TrayIcon> {
    let mut canvas = base.clone();
    let (w, h) = canvas.dimensions();

    if desaturate {
        for px in canvas.pixels_mut() {
            if px[3] > 0 {
                let lum = ((px[0] as u16 * 30 + px[1] as u16 * 59 + px[2] as u16 * 11) / 100) as u8;
                px[0] = lum;
                px[1] = lum;
                px[2] = lum;
                px[3] = ((px[3] as u16 * 85) / 100) as u8;
            }
        }
    }

    // Crisp bottom-right status badge dot with dark contrast ring for Windows light/dark taskbars
    let cx = 48.5_f32;
    let cy = 48.5_f32;
    let outer_r = 14.0_f32;
    let inner_r = 10.0_f32;

    for y in 30..h {
        for x in 30..w {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= inner_r {
                canvas.put_pixel(x, y, image::Rgba(dot_rgba));
            } else if dist <= outer_r {
                let alpha = ((outer_r - dist).clamp(0.0, 1.0) * 255.0) as u8;
                let bg = canvas.get_pixel(x, y);
                let ring = [11u8, 14, 22, alpha];
                canvas.put_pixel(x, y, blend_pixel(*bg, image::Rgba(ring)));
            }
        }
    }

    let icon = TrayIcon::from_rgba(canvas.into_raw(), w, h)?;
    Ok(icon)
}

fn blend_pixel(dst: image::Rgba<u8>, src: image::Rgba<u8>) -> image::Rgba<u8> {
    let sa = src[3] as f32 / 255.0;
    let da = dst[3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.001 {
        return image::Rgba([0, 0, 0, 0]);
    }
    let ch = |i: usize| -> u8 {
        let s = src[i] as f32 / 255.0;
        let d = dst[i] as f32 / 255.0;
        let v = (s * sa + d * da * (1.0 - sa)) / out_a;
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    image::Rgba([ch(0), ch(1), ch(2), (out_a * 255.0).round() as u8])
}
