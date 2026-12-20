//! Per-canvas app artwork. No shell calls, file IO or executable paths from
//! imported projects are needed on the frame delivery thread.
use super::{launch, layout::FrontConfig};
use image::{Rgba, RgbaImage};
use std::{cell::RefCell, collections::BTreeMap, path::Path, ptr::null_mut, sync::Arc};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::{
    Graphics::Gdi::*,
    UI::{
        Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON},
        WindowsAndMessaging::{DestroyIcon, DrawIconEx, PrivateExtractIconsW, DI_NORMAL, HICON},
    },
};

const SIDE: usize = 64;

pub(super) fn targets(cfg: &FrontConfig) -> impl Iterator<Item = &str> {
    cfg.widgets
        .iter()
        .flat_map(|w| &w.slots)
        .filter_map(|s| s.target.as_deref())
}

struct Artwork {
    original: Arc<RgbaImage>,
    scaled: RefCell<BTreeMap<u32, Arc<RgbaImage>>>,
}

#[derive(Default)]
pub(super) struct Icons(BTreeMap<String, Artwork>);

impl Icons {
    pub fn load(cfg: &FrontConfig) -> Self {
        let mut icons = Self::default();
        if targets(cfg).next().is_none() {
            return icons;
        }
        let allowed = launch::approved();
        // The thread may already have a COM apartment. Balance only our own successful calls.
        let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        for path in targets(cfg) {
            if !icons.0.contains_key(path)
                && launch::allowed(path)
                && allowed.contains(path)
                && Path::new(path).is_file()
            {
                if let Some(image) = extract(path) {
                    icons.0.insert(
                        path.to_owned(),
                        Artwork {
                            original: Arc::new(image),
                            scaled: RefCell::default(),
                        },
                    );
                }
            }
        }
        if initialized {
            unsafe { CoUninitialize() };
        }
        icons
    }
    pub fn get(&self, path: &str) -> Option<&RgbaImage> {
        self.0.get(path).map(|item| item.original.as_ref())
    }

    pub fn scaled(&self, path: &str, side: u32) -> Option<Arc<RgbaImage>> {
        let icon = self.0.get(path)?;
        if side == SIDE as u32 {
            return Some(icon.original.clone());
        }
        let mut cache = icon.scaled.borrow_mut();
        if cache.len() >= 4 && !cache.contains_key(&side) {
            cache.clear();
        }
        Some(
            cache
                .entry(side)
                .or_insert_with(|| {
                    Arc::new(image::imageops::resize(
                        icon.original.as_ref(),
                        side,
                        side,
                        image::imageops::FilterType::Triangle,
                    ))
                })
                .clone(),
        )
    }
}

fn extract(path: &str) -> Option<RgbaImage> {
    let wide: Vec<_> = path.encode_utf16().chain([0]).collect();
    let mut icon = null_mut();
    unsafe {
        if path.to_ascii_lowercase().ends_with(".exe") {
            PrivateExtractIconsW(
                wide.as_ptr(),
                0,
                SIDE as i32,
                SIDE as i32,
                &mut icon,
                null_mut(),
                1,
                0,
            );
        }
        if icon.is_null() {
            // The Windows shell knows how to find a shortcut's custom icon.
            let mut info = SHFILEINFOW::default();
            if SHGetFileInfoW(
                wide.as_ptr(),
                0,
                &mut info,
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            ) == 0
            {
                return None;
            }
            icon = info.hIcon;
        }
        if icon.is_null() {
            return None;
        }
        let pixels = rasterize(icon);
        DestroyIcon(icon);
        pixels
    }
}

// Draw against both black and white. This recovers straight alpha for modern
// premultiplied icons and legacy mask-based icons, including transparent corners.
fn rasterize(icon: HICON) -> Option<RgbaImage> {
    let n = SIDE as i32;
    let mut info = BITMAPINFO::default();
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: n,
        biHeight: -2 * n,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..Default::default()
    };
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return None;
        }
        let mut data = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut data, null_mut(), 0);
        if bitmap.is_null() {
            DeleteDC(dc);
            return None;
        }
        let old = SelectObject(dc, bitmap);
        let half = SIDE * SIDE * 4;
        let mut result = None;
        if !old.is_null() && !data.is_null() {
            let ptr = data.cast::<u8>();
            ptr.write_bytes(0, half);
            ptr.add(half).write_bytes(255, half);
            if DrawIconEx(dc, 0, 0, icon, n, n, 0, null_mut(), DI_NORMAL) != 0
                && DrawIconEx(dc, 0, n, icon, n, n, 0, null_mut(), DI_NORMAL) != 0
                && GdiFlush() != 0
            {
                let buf = std::slice::from_raw_parts(ptr, 2 * half);
                let mut image = RgbaImage::new(SIDE as u32, SIDE as u32);
                for (i, p) in image.pixels_mut().enumerate() {
                    let k = i * 4;
                    let alpha = 255 - buf[half + k].saturating_sub(buf[k]);
                    if alpha > 0 {
                        let straight = |c: u8| {
                            ((c as u32 * 255 + alpha as u32 / 2) / alpha as u32).min(255) as u8
                        };
                        *p = Rgba([
                            straight(buf[k + 2]),
                            straight(buf[k + 1]),
                            straight(buf[k]),
                            alpha,
                        ]);
                    }
                }
                if image.pixels().any(|p| p[3] > 0) {
                    result = Some(image);
                }
            }
            SelectObject(dc, old);
        }
        DeleteObject(bitmap);
        DeleteDC(dc);
        result
    }
}
