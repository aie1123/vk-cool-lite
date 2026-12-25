//! Own the front USB session and the temporary Windows display on one worker.
use super::*;
pub fn spawn(engine: Arc<SharedEngine>) {
    let e = engine.clone();
    let handle = std::thread::spawn(move || {
        let f = &e.front;
        let mut session: Option<(Panel, Stream)> = None;
        let mut desktop: Option<desktop::Session> = None;
        let mut recheck = Instant::now();
        let mut last_transfer = Instant::now();
        let mut last_change = Instant::now();
        let mut revision = 0;
        let mut next = Instant::now();
        let mut last_media = Instant::now();
        let mut retries = 0;
        let mut waking = false;
        let mut retry_at: Option<Instant> = None;
        while !f.stop_requested.load(Ordering::Acquire) && !e.force_quit.load(Ordering::Relaxed) {
            let mut scene = f.scene.lock();
            if scene.status.desktop.is_none() && desktop.is_some() {
                drop(scene);
                desktop.take();
                continue;
            }
            if e.power.blocked(crate::power::FRONT) {
                if scene.status.desktop.is_some() {
                    scene.change_desktop(false, None);
                }
                scene.disconnect();
                drop(scene);
                desktop.take();
                if let Some((mut panel, mut stream)) = session.take() {
                    let _ = stream.suspend(&mut panel, || e.power.valid(crate::power::FRONT));
                }
                e.power.ack(crate::power::FRONT);
                std::thread::park_timeout(Duration::from_millis(150));
                continue;
            }
            if e.power
                .take_wake(crate::power::FRONT, scene.status.cfg.enabled)
            {
                if scene.status.desktop.is_some() {
                    scene.change_desktop(false, None);
                    desktop.take();
                }
                session.take();
                scene.disconnect();
                scene.invalidate();
                waking = true;
                retries = 0;
                retry_at = Some(Instant::now() + Duration::from_millis(1500));
            }
            if !scene.status.cfg.enabled {
                waking = false;
                session.take();
                retry_at = None;
                retries = 0;
                scene.disconnect();
                drop(scene);
                std::thread::park();
                continue;
            }
            if let Some(until) = retry_at {
                if (waking || scene.status.cfg.reconnect) && Instant::now() < until {
                    drop(scene);
                    std::thread::park_timeout(until.saturating_duration_since(Instant::now()));
                    continue;
                }
                retry_at = None;
            }
            let mut dirty = std::mem::take(&mut scene.touch_dirty)
                || revision != scene.status.revision
                || session.is_none()
                || scene.preview.is_none();
            if !dirty && Instant::now() < next {
                drop(scene);
                std::thread::park_timeout(next.saturating_duration_since(Instant::now()));
                continue;
            }
            let start = Instant::now();
            revision = scene.status.revision;
            // The physical panel must already have accepted a frame before
            // Windows gets a new desktop. No capture or PnP work under the lock.
            let captured = if scene.status.desktop.is_some()
                && session.is_some()
                && (!scene.status.desktop_waiting || start >= recheck)
            {
                let force = dirty || scene.status.desktop_waiting;
                let options = scene.status.desktop_options;
                drop(scene);
                let capture = (|| {
                    let source = match desktop.as_mut() {
                        Some(source) => source,
                        None => desktop.insert(desktop::Session::open()?),
                    };
                    source.frame(force, options)
                })();
                scene = f.scene.lock();
                if revision != scene.status.revision || e.power.blocked(crate::power::FRONT) {
                    continue;
                }
                match capture {
                    Ok(Some((d, rgba))) => {
                        scene.projection(true);
                        scene.status.desktop_error = desktop
                            .as_ref()
                            .and_then(|source| source.mode_error.clone());
                        if (d.width, d.height) != options.size()
                            && scene.status.desktop_error.is_none()
                        {
                            scene.status.desktop_error =
                                Some("Windows 保留了当前分辨率，请选择其他档位重试".into());
                        }
                        revision = scene.status.revision;
                        scene.status.desktop_hz = d.refresh_hz;
                        scene.status.desktop = Some(d.description(options.angle));
                        if scene.output.as_ref().is_some_and(|old| old != &d) {
                            scene.invalidate();
                            revision = scene.status.revision;
                        }
                        scene.output = Some(d);
                        let mut rgba = rgba;
                        if scene.status.desktop_touch == pointer::Mode::Calibrating {
                            if let Some(frame) = rgba.as_mut() {
                                scene.calibration.draw(frame);
                            }
                        }
                        if rgba.is_some() {
                            last_change = start;
                        }
                        let period = desktop::cadence(options.fps, last_change.elapsed());
                        scene.status.desktop_idle = period >= Duration::from_millis(200);
                        if !desktop::needs_transfer(rgba.is_some(), last_transfer.elapsed()) {
                            next = start + period;
                            continue;
                        }
                        let Some(frame) = scene.desktop_frame(rgba) else {
                            // Topology may have changed without changing the captured pixels.
                            // Request a fresh desktop frame instead of sending the dashboard.
                            continue;
                        };
                        Some((frame, period))
                    }
                    Ok(None) => {
                        recheck = start + Duration::from_millis(300);
                        dirty |= !scene.status.desktop_waiting;
                        scene.projection(false);
                        revision = scene.status.revision;
                        None
                    }
                    Err(error) => {
                        scene.change_desktop(false, Some(error));
                        continue;
                    }
                }
            } else {
                None
            };
            let (frame, period) = if let Some(pair) = captured {
                pair
            } else {
                let cfg = scene.status.cfg.clone();
                let overlay = scene.wheel;
                let progress = scene.progress;
                let flash = scene.flash;
                let waiting = scene.status.desktop_waiting;
                let Some(canvas) = scene.canvas.as_mut() else {
                    scene.status.cfg.enabled = false;
                    scene.status.error = Some("前屏画布不可用".into());
                    continue;
                };
                if dirty {
                    last_media = start;
                } else if canvas.animated() {
                    let problem = match canvas.advance(Duration::ZERO) {
                        Ok(true) => {
                            last_media = start;
                            None
                        }
                        Ok(false) if last_media.elapsed() < Duration::from_secs(4) => {
                            next = start + Duration::from_millis(5);
                            continue;
                        }
                        Ok(false) => Some("视频读取超时，请重新选择素材".to_string()),
                        Err(e) => Some(e),
                    };
                    if let Some(error) = problem {
                        canvas.pause();
                        scene.status.error = Some(error);
                        next = start + Duration::from_secs(1);
                        continue;
                    }
                } else if cfg.background_only || cfg.widgets.is_empty() {
                    drop(scene);
                    if waiting {
                        std::thread::park_timeout(Duration::from_millis(300))
                    } else {
                        std::thread::park()
                    }
                    continue;
                }
                let data = e.telemetry.lock().clone();
                canvas.progress = progress;
                canvas.flash = flash;
                (
                    Arc::new(canvas.output_frame(&cfg, &data, overlay, start)),
                    canvas.period(&cfg, start),
                )
            };
            scene.preview = Some(frame.clone());
            drop(scene);

            let result = (|| -> Result<()> {
                if session.is_none() {
                    f.scene.lock().status.device_name = device_name(true);
                    let (p, profile) = Panel::open(true)?;
                    session = Some((p, Stream::new(profile)));
                }
                let (p, stream) = session.as_mut().unwrap();
                stream.push(p, &frame)
            })();
            // Keep absolute deadlines. A coarse Windows wake-up must not accumulate
            // into a slower playback rate on every frame.
            next = if dirty || start.saturating_duration_since(next) > period * 2 {
                start + period
            } else {
                next + period
            };
            let mut scene = f.scene.lock();
            if let Err(error) = result {
                session.take();
                let is_current = scene.transfer_failed(revision);
                if e.power.blocked(crate::power::FRONT) {
                    continue;
                }
                if is_current {
                    let mut opts = scene.status.cfg.clone();
                    opts.reconnect |= waking;
                    if let Some(delay) = opts.retry_delay(retries) {
                        retries += 1;
                        retry_at = Some(Instant::now() + delay);
                        scene.status.error = Some(format!("等待重连 {retries}/3 · {error}"));
                        continue;
                    }
                    scene.status.error = Some(error);
                    scene.status.cfg.enabled = false;
                    if let Some(c) = scene.canvas.as_mut() {
                        c.pause();
                    }
                    if let Err(e) = scene.status.cfg.save() {
                        scene.status.error = Some(format!(
                            "{}，暂停状态保存失败：{e}",
                            scene.status.error.as_deref().unwrap_or("传输失败")
                        ));
                    }
                }
            } else {
                last_transfer = Instant::now();
                waking = false;
                let s = &mut scene.status;
                if retries > 0 {
                    s.error = None;
                    retries = 0;
                }
                s.sent(revision);
                s.connected = s.cfg.enabled;
                if matches!(s.frames, 1 | 5 | 15 | 60 | 300 | 900) {
                    println!("MCVKC03 frames: {}", s.frames);
                }
                if s.frames == 1 && s.revision == revision {
                    if let Err(err) = s.cfg.save() {
                        s.error = Some(format!("输出已启动，保存失败：{err}"));
                    }
                }
            }
        }
    });
    *engine.front.thread.lock() = Some(handle);
    *engine.front.reader.lock() = Some(touch::spawn(engine.clone()));
}
