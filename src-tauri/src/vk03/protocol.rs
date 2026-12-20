//! MS912C protocol for a single VK03 / MCVKC03. Reference: VK03 Studio
//! vk03-studio @ 4384be7, device.py and discovery.py (see LICENSE-VK03.txt).
pub type Id = (u16, u16);
pub const DISPLAY: Id = (0x345f, 0x9132);
pub const TOUCH: Id = (0x374a, 0xa401);
pub type Result<T> = std::result::Result<T, String>;

pub fn select(ids: &[Id]) -> Result<()> {
    for id in [DISPLAY, TOUCH] {
        let n = ids.iter().filter(|i| **i == id).count();
        if n != 1 {
            return Err(format!(
                "需要唯一的 {:04X}:{:04X}，实际检测到 {n} 台。",
                id.0, id.1
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

pub const WIDTH: usize = 960;
pub const HEIGHT: usize = 360;
pub fn encode_bgr(rgba: &[u8]) -> Result<Vec<u8>> {
    if rgba.len() != WIDTH * HEIGHT * 4 {
        return Err("需要完整的 960×360 RGBA 画面".into());
    }
    let mut out = Vec::with_capacity(WIDTH * HEIGHT * 3 + 16);
    out.extend_from_slice(&[0xff, 0, 0, 0, 0, 0x16, 0x83, 0xc0]);
    for x in 0..WIDTH {
        for y in (0..HEIGHT).rev() {
            let i = 4 * (y * WIDTH + x);
            // FF is reserved for the two frame markers.
            out.extend_from_slice(&[rgba[i + 2].min(254), rgba[i + 1].min(254), rgba[i].min(254)]);
        }
    }
    out.extend_from_slice(&[0xff, 0xc0, 0, 0, 0, 0, 0, 0]);
    Ok(out)
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Profile {
    Port5,
    Port6,
}

pub fn identify(mut read: impl FnMut(u16) -> Result<u8>) -> Result<Profile> {
    let mut sample =
        || -> Result<[u8; 4]> { Ok([read(0xf000)?, read(0xf001)?, read(0xf002)?, read(0x31)?]) };
    let a = sample()?;
    let b = sample()?;
    match a {
        [0xb7, 0x16, 0x0a, 5] if a == b => Ok(Profile::Port5),
        [0xb7, 0x16, 0x0a, 6] if a == b => Ok(Profile::Port6),
        _ => Err(format!("芯片或端口不匹配 {a:02x?} / {b:02x?}，已停止")),
    }
}

// Parse the standard USB configuration descriptor, never change configurations.
pub fn interface(mut data: &[u8]) -> Result<u8> {
    let invalid = "MS 显示接口描述符无效";
    if data.len() < 9
        || data[..2] != [9, 2]
        || u16::from_le_bytes([data[2], data[3]]) as usize != data.len()
    {
        return Err(invalid.into());
    }
    let mut current = None;
    let mut matches = Vec::new();
    while !data.is_empty() {
        let len = data[0] as usize;
        if len < 2 || len > data.len() {
            return Err(invalid.into());
        }
        match data[1] {
            4 if len >= 9 => current = (data[3] == 0).then_some(data[2]),
            5 if len >= 7 => {
                if data[2] == 4 && data[3] & 3 == 2 {
                    if let Some(n) = current {
                        matches.push(n);
                    }
                }
            }
            4 | 5 => return Err(invalid.into()),
            _ => {}
        }
        data = &data[len..];
    }
    if matches != [3] {
        return Err(format!(
            "需要唯一的 MI_03 Bulk OUT 04，实际接口 {matches:?}"
        ));
    }
    Ok(3)
}

use std::thread::sleep;
use std::time::{Duration, Instant};

pub trait Wire {
    fn feature(&mut self, data: &[u8]) -> Result<()>;
    fn read(&mut self, reg: u16) -> Result<u8>;
    fn bulk(&mut self, data: &[u8]) -> Result<usize>;

    fn write(&mut self, reg: u16, value: u8) -> Result<()> {
        let [a, b] = reg.to_be_bytes();
        self.feature(&[182, a, b, value])
    }

    fn command(&mut self, payload: &[u8], status: u16, delay_ms: u64) -> Result<()> {
        self.feature(payload)?;
        sleep(Duration::from_millis(delay_ms));
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until {
            if self.read(status)? == 0 {
                return Ok(());
            }
            sleep(Duration::from_millis(5));
        }
        Err(format!("等待前屏响应超时 ({status:04X})"))
    }
}

pub struct Stream {
    profile: Profile,
    next: Option<u8>,
    faulted: bool,
}

impl Stream {
    pub fn new(profile: Profile) -> Self {
        Self {
            profile,
            next: None,
            faulted: false,
        }
    }

    fn gate(&self, io: &mut impl Wire, enable: bool) -> Result<()> {
        match self.profile {
            Profile::Port5 => {
                // MCVKC03 port 5: active-low bit 1, observed F507=02 off / 00 on.
                let current = io.read(0xf507)?;
                io.write(0xf507, if enable { current & !2 } else { current | 2 })
            }
            Profile::Port6 => {
                let current = io.read(0xf005)?;
                io.write(0xf005, if enable { current | 16 } else { current & !16 })
            }
        }
    }

    // The stream owns the verified panel. No wake path may reuse an old transfer id.
    pub fn suspend(&mut self, io: &mut impl Wire, valid: impl Fn() -> bool) -> Result<()> {
        if self.faulted || self.next.is_none() || !valid() {
            return Err("忽略过期或未连接的熄屏请求".into());
        }
        self.faulted = true;
        io.feature(&[166, 5, 0])?;
        sleep(Duration::from_millis(10));
        while valid() && io.read(0xc555)? != 0 {
            sleep(Duration::from_millis(5));
        }
        if !valid() {
            return Err("已取消熄屏".into());
        }
        let (reg, mask) = if self.profile == Profile::Port5 {
            (0xf507, 2)
        } else {
            (0xf005, 16)
        };
        let current = io.read(reg)?;
        let off = if self.profile == Profile::Port5 {
            current | mask
        } else {
            current & !mask
        };
        if !valid() {
            return Err("已取消熄屏".into());
        }
        io.write(reg, off)
    }

    // Never cancel in the middle of a transfer. A session owns exactly one interface.
    pub fn push(&mut self, io: &mut impl Wire, rgba: &[u8]) -> Result<()> {
        if self.faulted {
            return Err("连接已中断，请重新连接设备".into());
        }
        let (packet, color) = match self.profile {
            Profile::Port5 => (encode_uyvy(rgba)?, 0x22),
            Profile::Port6 => (encode_bgr(rgba)?, 0x11),
        };
        self.faulted = true; // Any I/O failure invalidates this session.
        let first = self.next.is_none();
        let id = self.next.unwrap_or(1);
        if first {
            io.command(&[166, 3, 3], 0xc558, 10)?;
            io.write(0xdeee, 1)?;
            io.command(&[166, 7, 1], 0xc454, 100)?;
            io.command(&[166, 5, 0], 0xc555, 10)?;
            self.gate(io, false)?;
            io.command(&[166, 4, 0], 0xc555, 20)?;
            sleep(Duration::from_millis(50));
            if self.profile == Profile::Port5 {
                // The vendor restarts transfer mode before setting input on port 5.
                io.command(&[166, 3, 3], 0xc558, 10)?;
            }
            io.command(&[166, 1, 1, 104, 3, 192, color, 0], 0xc555, 20)?;
            // VIC 160 is specific to the 360×960 panel.
            io.command(&[166, 2, 160, 0, 1, 104, 3, 192], 0xc557, 20)?;
            io.command(&[166, 4, 1], 0xc555, 20)?;
        }
        let mut rest = packet.as_slice();
        while !rest.is_empty() {
            let chunk = &rest[..rest.len().min(0x80000)];
            let n = io.bulk(chunk)?;
            if n == 0 || n > chunk.len() {
                return Err("USB 前屏传输中断".into());
            }
            rest = &rest[n..];
        }
        if io.bulk(&[])? != 0 {
            return Err("USB 帧尾写入失败".into());
        }
        io.feature(&[166, 0, id, 100, 0, 0, 0, 0])?;
        if first {
            self.gate(io, true)?;
            io.command(&[166, 5, 1], 0xc555, 10)?;
        }
        self.next = Some(id ^ 1);
        self.faulted = false;
        Ok(())
    }
}
// Rotate the 960×360 canvas 90° clockwise while encoding limited-range BT.601.
// Each physical pair shares chroma. Luma and chroma never use the marker byte FF.
pub fn encode_uyvy(rgba: &[u8]) -> Result<Vec<u8>> {
    if rgba.len() != WIDTH * HEIGHT * 4 {
        return Err("需要完整的 960×360 RGBA 画面".into());
    }
    let mut out = Vec::with_capacity(WIDTH * HEIGHT * 2 + 16);
    out.extend_from_slice(&[0xff, 0, 0, 0, 0, 0x16, 0x83, 0xc0]);
    let pixel = |i| {
        (
            i32::from(rgba[i]),
            i32::from(rgba[i + 1]),
            i32::from(rgba[i + 2]),
        )
    };
    let luma = |(r, g, b): (i32, i32, i32)| (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8;
    for x in 0..WIDTH {
        for y in (1..HEIGHT).rev().step_by(2) {
            let i = 4 * (y * WIDTH + x);
            let a = pixel(i);
            let b = pixel(i - 4 * WIDTH);
            let (r, g, blue) = (a.0 + b.0, a.1 + b.1, a.2 + b.2);
            let u = (((-38 * r - 74 * g + 112 * blue + 256) >> 9) + 128) as u8;
            let v = (((112 * r - 94 * g - 18 * blue + 256) >> 9) + 128) as u8;
            out.extend_from_slice(&[u, luma(a), v, luma(b)]);
        }
    }
    out.extend_from_slice(&[0xff, 0xc0, 0, 0, 0, 0, 0, 0]);
    Ok(out)
}
