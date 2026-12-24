//! Local, silent playback. All MF objects stay on the decoding thread.
use image::{codecs::gif::GifDecoder, math::Rect, AnimationDecoder, ImageDecoder, RgbaImage};
use std::fs::File;
use std::io::{BufReader, Seek};
use std::path::Path;
use windows::{
    core::{Result as WinResult, GUID, HSTRING},
    Win32::Media::MediaFoundation::*,
    Win32::System::Com::{
        CoInitializeEx, CoUninitialize, StructuredStorage::PROPVARIANT, COINIT_MULTITHREADED,
    },
};

type Result<T> = std::result::Result<T, String>;
const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const TICKS: u64 = 10_000_000; // Media Foundation uses 100 ns units.

struct Session;
impl Session {
    fn start() -> WinResult<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(error) = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) {
                CoUninitialize();
                return Err(error);
            }
        }
        Ok(Self)
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

fn open_video(path: &str) -> WinResult<IMFSourceReader> {
    unsafe {
        // A file byte stream, not a URL resolver. Do not select an audio renderer
        // or supply a D3D manager: the panel consumes ordinary CPU pixels.
        let file = MFCreateFile(
            MF_ACCESSMODE_READ,
            MF_OPENMODE_FAIL_IF_NOT_EXIST,
            MF_FILEFLAGS_NONE,
            &HSTRING::from(path),
        )?;
        let mut attr = None;
        MFCreateAttributes(&mut attr, 2)?;
        let attr = attr.ok_or_else(windows::core::Error::empty)?;
        attr.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        attr.SetUINT32(&MF_SOURCE_READER_DISABLE_DXVA, 1)?;
        let reader = MFCreateSourceReaderFromByteStream(&file, &attr)?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(VIDEO, true)?;
        let format = MFCreateMediaType()?;
        format.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        format.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(VIDEO, None, &format)?;
        Ok(reader)
    }
}

struct Format {
    width: u32,
    height: u32,
    visible: Rect,
    stride: i32,
    frame_ticks: i64,
}

// MF_MT_FRAME_SIZE describes storage, which can include codec alignment rows.
// Read the display aperture from each negotiated RGB type, including changes
// signalled with the first sample. Keep the storage stride for addressing.
fn display_rect(mt: &IMFMediaType, width: u32, height: u32) -> Rect {
    let aperture = |key: &GUID| -> Option<Rect> {
        let mut bytes = [0u8; std::mem::size_of::<MFVideoArea>()];
        let mut size = 0;
        unsafe { mt.GetBlob(key, &mut bytes, Some(&mut size)) }.ok()?;
        if size as usize != bytes.len() {
            return None;
        }
        // MFVideoArea consists only of integer fields. The blob may be unaligned.
        let area = unsafe { bytes.as_ptr().cast::<MFVideoArea>().read_unaligned() };
        let pixel = |v: MFOffset| i32::from(v.value) + i32::from(v.fract >= 0x8000);
        let rect = Rect {
            x: pixel(area.OffsetX).try_into().ok()?,
            y: pixel(area.OffsetY).try_into().ok()?,
            width: area.Area.cx.try_into().ok()?,
            height: area.Area.cy.try_into().ok()?,
        };
        (rect.width > 0
            && rect.height > 0
            && rect.width <= width.checked_sub(rect.x)?
            && rect.height <= height.checked_sub(rect.y)?)
            .then_some(rect)
    };
    if unsafe { mt.GetUINT32(&MF_MT_PAN_SCAN_ENABLED) }.unwrap_or(0) != 0 {
        if let Some(rect) = aperture(&MF_MT_PAN_SCAN_APERTURE) {
            return rect;
        }
    }
    aperture(&MF_MT_MINIMUM_DISPLAY_APERTURE)
        .or_else(|| aperture(&MF_MT_GEOMETRIC_APERTURE))
        .unwrap_or(Rect {
            x: 0,
            y: 0,
            width,
            height,
        })
}

impl Format {
    fn read(reader: &IMFSourceReader) -> Result<Self> {
        unsafe {
            let mt = reader.GetCurrentMediaType(VIDEO).map_err(video_error)?;
            if mt.GetGUID(&MF_MT_SUBTYPE).map_err(video_error)? != MFVideoFormat_RGB32 {
                return Err("系统解码器没有返回 RGB32 画面".into());
            }
            let size = mt.GetUINT64(&MF_MT_FRAME_SIZE).map_err(video_error)?;
            let (width, height) = ((size >> 32) as u32, size as u32);
            if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 32_000_000 {
                return Err("视频尺寸无效或过大".into());
            }
            let stride = mt
                .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .map(|n| n as i32)
                .or_else(|_| MFGetStrideForBitmapInfoHeader(MFVideoFormat_RGB32.data1, width))
                .map_err(video_error)?;
            let rate = mt.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0);
            let frame_ticks = (TICKS * (rate & 0xffff_ffff))
                .checked_div(rate >> 32)
                .filter(|v| *v > 0)
                .unwrap_or(TICKS / 30) as i64;
            Ok(Self {
                width,
                height,
                visible: display_rect(&mt, width, height),
                stride,
                frame_ticks,
            })
        }
    }

    fn frame(&self, sample: &IMFSample) -> Result<RgbaImage> {
        let pitch = self.stride.unsigned_abs() as usize;
        if pitch < self.width as usize * 4 {
            return Err("视频行跨度无效".into());
        }
        let row = self.visible.width as usize * 4;
        let mut image = RgbaImage::new(self.visible.width, self.visible.height);
        let buffer = unsafe { sample.ConvertToContiguousBuffer() }.map_err(video_error)?;
        let (mut ptr, mut length) = (std::ptr::null_mut(), 0);
        unsafe { buffer.Lock(&mut ptr, None, Some(&mut length)) }.map_err(video_error)?;
        if ptr.is_null() || u64::from(length) < pitch as u64 * u64::from(self.height) {
            unsafe {
                let _ = buffer.Unlock();
            }
            return Err("系统解码器返回了不完整的视频帧".into());
        }
        // Lock exposes the contiguous buffer starting at the lowest address.
        // RGB32 is BGRX in memory, and a negative default stride means bottom-up.
        let data = unsafe { std::slice::from_raw_parts(ptr, length as usize) };
        for (y, target) in image.chunks_exact_mut(row).enumerate() {
            let y = y + self.visible.y as usize;
            let src_y = if self.stride < 0 {
                self.height as usize - 1 - y
            } else {
                y
            };
            let start = src_y * pitch + self.visible.x as usize * 4;
            let src = &data[start..start + row];
            for (pixel, bgrx) in target.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                pixel.copy_from_slice(&[bgrx[2], bgrx[1], bgrx[0], 255]);
            }
        }
        unsafe { buffer.Unlock() }.map_err(video_error)?;
        Ok(image)
    }
}

fn video_error(e: windows::core::Error) -> String {
    format!("Windows 无法解码视频，请尝试 H.264 编码的 MP4。{e}")
}

// Round the cumulative timestamp so fractional frame intervals don't drift.
fn repetitions(end: u64, fps: u32, shown: &mut u64) -> u64 {
    let count = (end.saturating_mul(fps as u64).saturating_add(TICKS / 2) / TICKS).max(1);
    let repeats = count.saturating_sub(*shown);
    *shown += repeats;
    repeats
}

pub(crate) fn gif(
    mut file: impl std::io::BufRead + Seek,
    fps: u32,
    looping: bool,
    mut emit: impl FnMut(RgbaImage, u64) -> bool,
) -> Result<()> {
    loop {
        let decoder = GifDecoder::new(&mut file).map_err(|e| format!("GIF 解码失败：{e}"))?;
        let (width, height) = decoder.dimensions();
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 32_000_000 {
            return Err("GIF 尺寸无效或过大".into());
        }
        let (mut end, mut shown) = (0_u64, 0);
        for frame in decoder.into_frames() {
            let frame = frame.map_err(|e| format!("GIF 帧读取失败：{e}"))?;
            let (num, den) = frame.delay().numer_denom_ms();
            let ticks = if num == 0 {
                TICKS / 10
            } else {
                u64::from(num) * 10_000 / u64::from(den)
            };
            end = end.saturating_add(ticks);
            let n = repetitions(end, fps, &mut shown);
            if n > 0 && !emit(frame.into_buffer(), n) {
                return Ok(());
            }
        }
        if shown == 0 {
            return Err("GIF 中没有有效画面".into());
        }
        if !looping {
            return Ok(());
        }
        file.rewind()
            .map_err(|e| format!("无法重新播放 GIF：{e}"))?;
    }
}

/// Emit each visible frame once with its duration in output frames. Returning
/// false stops decoding, including for a still preview or a disconnected player.
pub fn decode(
    path: &str,
    fps: u32,
    looping: bool,
    mut emit: impl FnMut(RgbaImage, u64) -> bool,
) -> Result<()> {
    let local = Path::new(path);
    if !local.is_file() {
        return Err("找不到本地视频或 GIF 文件".into());
    }
    if local
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"))
    {
        let file = BufReader::new(File::open(local).map_err(|e| format!("无法打开 GIF：{e}"))?);
        return gif(file, fps, looping, emit);
    }
    let _session = Session::start().map_err(video_error)?;
    let mut reader = open_video(path).map_err(video_error)?;
    let mut format = Format::read(&reader)?;
    let mut start = None;
    let mut shown = 0;
    loop {
        let (mut flags, mut pts, mut sample) = (0, 0, None);
        unsafe {
            reader.ReadSample(
                VIDEO,
                0,
                None,
                Some(&mut flags),
                Some(&mut pts),
                Some(&mut sample),
            )
        }
        .map_err(video_error)?;
        if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
            return Err("视频读取失败，请检查文件或更换素材".into());
        }
        if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
            format = Format::read(&reader)?;
        }
        if let Some(sample) = sample {
            let duration = unsafe { sample.GetSampleDuration() }
                .ok()
                .filter(|n| *n > 0)
                .unwrap_or(format.frame_ticks);
            let offset = pts.saturating_sub(*start.get_or_insert(pts)).max(0);
            let n = repetitions(offset.saturating_add(duration) as u64, fps, &mut shown);
            if n > 0 && !emit(format.frame(&sample)?, n) {
                return Ok(());
            }
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            if shown == 0 {
                return Err("视频没有有效画面".into());
            }
            if !looping {
                return Ok(());
            }
            // Seek in place so a short clip doesn't rebuild the decoder every loop.
            if unsafe { reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(0_i64)) }
                .is_err()
            {
                reader = open_video(path).map_err(video_error)?;
            }
            format = Format::read(&reader)?;
            start = None;
            shown = 0;
        }
    }
}
