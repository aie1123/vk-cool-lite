//! Use the Windows system media session. A slow player must never stall USB.
use parking_lot::Mutex;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager as Sessions,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub elapsed: u64,
    pub duration: u64,
}

// Windows media timelines use 100-ns units and can update only on seek/pause.
fn progress(start: i64, end: i64, pos: i64, since: i64, rate: f64) -> (u64, u64) {
    let len = end.saturating_sub(start).max(0);
    let played = pos
        .saturating_sub(start)
        .saturating_add((since.max(0) as f64 * rate) as i64);
    (
        (played.clamp(0, len) / 10_000_000) as u64,
        (len / 10_000_000) as u64,
    )
}

fn current(manager: &Sessions) -> windows::core::Result<NowPlaying> {
    let session = manager.GetCurrentSession()?;
    let props = session.TryGetMediaPropertiesAsync()?.join()?;
    let info = session.GetPlaybackInfo()?;
    let playing = info.PlaybackStatus()? == Status::Playing;
    let rate = if playing {
        info.PlaybackRate().and_then(|v| v.Value()).unwrap_or(1.)
    } else {
        0.
    };
    let (elapsed, duration) = session
        .GetTimelineProperties()
        .ok()
        .and_then(|line| {
            let start = line.StartTime().ok()?.Duration;
            let end = line.EndTime().ok()?.Duration;
            let pos = line.Position().ok()?.Duration;
            let now = chrono::Utc::now().timestamp_micros() * 10 + 116_444_736_000_000_000;
            let since = line
                .LastUpdatedTime()
                .ok()
                .map(|t| t.UniversalTime)
                .filter(|stamp| *stamp > 0)
                .map_or(0, |stamp| now.saturating_sub(stamp));
            Some(progress(start, end, pos, since, rate))
        })
        .unwrap_or_default();
    let clean = |value: windows::core::Result<windows::core::HSTRING>| {
        value
            .unwrap_or_default()
            .to_string_lossy()
            .trim()
            .chars()
            .take(160)
            .collect::<String>()
    };
    let mut artist = clean(props.Artist());
    if artist.is_empty() {
        artist = clean(props.AlbumArtist());
    }
    Ok(NowPlaying {
        title: clean(props.Title()),
        artist,
        album: clean(props.AlbumTitle()),
        playing,
        elapsed,
        duration,
    })
}

#[derive(Default)]
pub struct Reader {
    pub value: Mutex<NowPlaying>,
    pub requested: AtomicBool,
}

impl Reader {
    pub fn spawn() -> Arc<Self> {
        let state = Arc::new(Self::default());
        let weak = Arc::downgrade(&state);
        std::thread::spawn(move || {
            if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_err() {
                return;
            }
            let mut manager = None;
            while let Some(shared) = weak.upgrade() {
                if shared.requested.load(Ordering::Relaxed) {
                    if manager.is_none() {
                        manager = Sessions::RequestAsync().and_then(|op| op.join()).ok();
                    }
                    let track = manager
                        .as_ref()
                        .and_then(|m| current(m).ok())
                        .unwrap_or_default();
                    *shared.value.lock() = track;
                } else if manager.take().is_some() {
                    *shared.value.lock() = Default::default();
                }
                drop(shared);
                std::thread::sleep(Duration::from_secs(1));
            }
            drop(manager);
            unsafe { RoUninitialize() };
        });
        state
    }
}

#[test]
#[ignore = "Read-only Windows media session check. Does not open a player."]
fn windows_session_manager_is_readable() {
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.unwrap();
    {
        let manager = Sessions::RequestAsync().unwrap().join().unwrap();
        if manager.GetCurrentSession().is_ok() {
            let song = current(&manager).unwrap();
            assert!(song.elapsed <= song.duration);
        }
    }
    unsafe { RoUninitialize() };
}

#[test]
fn progress_advances_between_player_reports_only_when_playing() {
    let sec = 10_000_000;
    assert_eq!(
        progress(2 * sec, 62 * sec, 10 * sec, 4 * sec, 1.5),
        (14, 60)
    );
    assert_eq!(progress(2 * sec, 62 * sec, 10 * sec, 4 * sec, 0.), (8, 60));
    assert_eq!(progress(2 * sec, 62 * sec, 61 * sec, 7 * sec, 1.), (60, 60));
    assert_eq!(progress(0, 0, 0, sec, 1.), (0, 0));
}
