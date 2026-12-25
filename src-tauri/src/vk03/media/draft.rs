//! Draft cropping owns a single independent source, never the playing decoder.
//! Keep the same still/video sampling as the output compositor at all pan values.
use super::{animated, load_still, Player, Result, RgbaImage, View};
use std::time::{Duration, Instant};

enum Source {
    Still(image::DynamicImage, Option<RgbaImage>),
    Motion(RgbaImage),
}

pub(in crate::vk03) struct Draft {
    pub revision: u64,
    source: Source,
    accessed: Instant,
}

impl Draft {
    pub fn open(path: &str, fps: u8, revision: u64) -> Result<Self> {
        let source = if animated(path) {
            let frame = Player::open_source(path, None, fps, false)?
                .next(Duration::from_secs(6))?
                .ok_or("读取取景首帧超时")?;
            Source::Motion(frame)
        } else {
            Source::Still(load_still(path)?, None)
        };
        Ok(Self {
            revision,
            source,
            accessed: Instant::now(),
        })
    }

    pub fn expired(&self) -> bool {
        self.accessed.elapsed() > Duration::from_secs(8)
    }

    pub fn project(&mut self, view: View, size: (u32, u32)) -> Result<((u32, u32), RgbaImage)> {
        self.accessed = Instant::now();
        Ok(match &mut self.source {
            Source::Still(image, resized) => {
                let frame = view.place_still(image, size, resized)?;
                // Large zooms can be expensive. Don't retain oversized scratch images.
                if resized
                    .as_ref()
                    .is_some_and(|pixels| pixels.len() > 16 * 1024 * 1024)
                {
                    resized.take();
                }
                ((image.width(), image.height()), frame)
            }
            Source::Motion(image) => (image.dimensions(), view.project_ref(image, size)),
        })
    }
}
