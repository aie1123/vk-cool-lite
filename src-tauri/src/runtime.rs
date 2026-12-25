//! Acquisition and USB are separate owners. The only data shared between
//! them is the most recent sample. No transfer holds a UI or telemetry lock.
use super::*;
use std::thread;

fn sampling_loop(
    quit: &AtomicBool,
    latest: &Mutex<TelemetrySnapshot>,
    mut sample: impl FnMut() -> Option<TelemetrySnapshot>,
) {
    while !quit.load(Ordering::Acquire) {
        if let Some(snapshot) = sample() {
            *latest.lock() = snapshot;
        }
        // Re-align after a slow driver call without queueing missed samples.
        let ms = 1000 - u64::from(chrono::Utc::now().timestamp_subsec_millis());
        thread::park_timeout(Duration::from_millis(ms));
    }
}

fn recent(request: &Mutex<Option<Instant>>) -> bool {
    request
        .lock()
        .is_some_and(|at| at.elapsed() < Duration::from_secs(4))
}

fn sample_sensors(engine: Arc<SharedEngine>) {
    // Hardware handles are created and used on this thread only.
    let mut collector = None;
    let mut player = None;
    sampling_loop(&engine.force_quit, &engine.telemetry, || {
        let front = !engine.power.blocked(power::FRONT) && engine.front.monitor_requested();
        let (square, studio) = {
            let cfg = engine.config.lock();
            (
                !engine.power.blocked(power::SQUARE) && cfg.pushing,
                cfg.studio,
            )
        };
        let square = (!studio || engine.square.monitor_requested()) && square;
        let editing = recent(&engine.fan_request);
        if !front && !square && !editing && !recent(&engine.monitor_request) {
            player = None;
            collector = None;
            return None;
        }
        let fans = editing
            || (front && engine.front.wants_board_fans())
            || (square && studio && engine.square.wants_board_fans());
        let sensors = collector.get_or_insert_with(TelemetryCollector::new);
        let mut snap = if fans {
            sensors.sample_with_board_fans(true)
        } else {
            sensors.sample()
        };
        if front && engine.front.wants_audio_state() {
            snap.audio_muted = vk03::audio_state();
        }
        if (front && engine.front.wants_track())
            || (square && studio && engine.square.wants_track())
        {
            let reader = player.get_or_insert_with(telemetry::player::Reader::spawn);
            reader.requested.store(true, Ordering::Relaxed);
            snap.media = reader.value.lock().clone();
        } else {
            player = None;
        }
        Some(snap)
    });
}

fn send_classic(
    comp: &Mutex<FrameCompositor>,
    cfg: &DisplayConfig,
    data: &TelemetrySnapshot,
    wire: &mut Vec<u8>,
    transmit: impl FnOnce(&[u8]) -> Result<(), String>,
) -> Result<(), String> {
    comp.lock().prepare_wire(cfg, data, wire);
    transmit(wire)
}

#[derive(PartialEq)]
struct VisibleReadings {
    clock: Option<(u32, u32, u32)>,
    cpu: [Option<u32>; 4],
    gpu: [Option<u32>; 4],
    ram: Option<u32>,
}

impl VisibleReadings {
    fn new(cfg: &DisplayConfig, data: &TelemetrySnapshot) -> Self {
        let second = if cfg.media_kind == MediaKind::Builtin {
            data.second
        } else {
            0
        };
        Self {
            clock: cfg.show_clock.then_some((data.hour, data.minute, second)),
            cpu: [
                data.cpu_temp.filter(|_| cfg.show_cpu_temp),
                data.cpu_usage.filter(|_| cfg.show_cpu_usage),
                data.cpu_power_w.filter(|_| cfg.show_cpu_power),
                data.cpu_freq_ghz
                    .filter(|_| cfg.show_cpu_freq)
                    .map(f32::to_bits),
            ],
            gpu: [
                data.gpu_temp.filter(|_| cfg.show_gpu_temp),
                data.gpu_usage.filter(|_| cfg.show_gpu_usage),
                data.gpu_power_w.filter(|_| cfg.show_gpu_power),
                data.gpu_freq_mhz.filter(|_| cfg.show_gpu_freq),
            ],
            ram: data.ram_usage.filter(|_| cfg.show_ram_usage),
        }
    }
}

pub(super) fn spawn_engine_loop(engine: Arc<SharedEngine>) -> thread::JoinHandle<()> {
    let sampler = {
        let engine = engine.clone();
        thread::spawn(move || sample_sensors(engine))
    };
    thread::spawn(move || {
        run_square(&engine);
        sampler.thread().unpark();
        let _ = sampler.join();
    })
}

fn run_square(engine: &SharedEngine) {
    let mut usb = UsbDisplay::new();
    let mut wire = vec![0; usb_display::FRAME_BYTES];
    let mut last_static = None;
    let mut reconnect = Instant::now();
    let mut due = Instant::now();
    while !engine.force_quit.load(Ordering::Acquire) {
        let (cfg, revision) = {
            let cfg = engine.config.lock();
            (cfg.clone(), engine.classic_revision.load(Ordering::Acquire))
        };
        if engine.power.blocked(power::SQUARE) {
            if usb.is_connected() {
                engine.square.reset_output();
                if cfg.pushing {
                    usb.blank(|| engine.power.valid(power::SQUARE));
                }
                usb.disconnect();
                *engine.device.lock() = usb.status();
            }
            engine.classic_sent.store(0, Ordering::Release);
            engine.power.ack(power::SQUARE);
            thread::sleep(Duration::from_millis(50));
            continue;
        }
        if engine.power.take_wake(power::SQUARE, cfg.pushing) {
            usb.disconnect();
            reconnect = Instant::now() + Duration::from_secs(1);
        }
        if !cfg.pushing {
            if usb.is_connected() {
                engine.square.reset_output();
                usb.disconnect();
                *engine.device.lock() = usb.status();
            }
            reconnect = Instant::now();
            thread::sleep(Duration::from_millis(120));
            continue;
        }
        if !usb.is_connected() {
            engine.classic_sent.store(0, Ordering::Release);
            if Instant::now() >= reconnect {
                engine.square.reset_output();
                let result = usb.connect();
                *engine.device.lock() = usb.status();
                reconnect = Instant::now() + Duration::from_secs(3);
                engine.config_dirty.store(true, Ordering::Release);
                if result.is_ok() {
                    continue;
                }
            }
            thread::sleep(Duration::from_millis(200));
            continue;
        }

        if engine.pending_media.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(30));
            continue;
        }
        let now = Instant::now();
        let dirty = engine.config_dirty.swap(false, Ordering::AcqRel);
        if revision != engine.classic_revision.load(Ordering::Acquire) {
            engine.config_dirty.store(true, Ordering::Release);
            continue;
        }
        if !dirty && now < due {
            let max_idle = if cfg.studio { 50 } else { 180 };
            thread::sleep((due - now).min(Duration::from_millis(max_idle)));
            continue;
        }
        let data = engine.telemetry.lock().clone();
        let period = if cfg.studio {
            match engine.square.square_next(&data, dirty, cfg.swap_rb) {
                Ok((bytes, period, studio_revision)) => {
                    if revision != engine.classic_revision.load(Ordering::Acquire) {
                        engine.config_dirty.store(true, Ordering::Release);
                        continue;
                    }
                    if usb.push_frame(&bytes).is_ok() {
                        engine.square.sent(studio_revision);
                    } else {
                        engine.square.reset_output();
                        engine.config_dirty.store(true, Ordering::Release);
                    }
                    *engine.device.lock() = usb.status();
                    period
                }
                Err(_) => Duration::from_millis(200),
            }
        } else {
            let data = data.for_classic(&cfg.sources);
            let animated = cfg.fps > 0
                && matches!(cfg.media_kind, MediaKind::Video | MediaKind::Gif)
                && engine.compositor.lock().playing();
            let readings = VisibleReadings::new(&cfg, &data);
            if dirty || animated || last_static.as_ref() != Some(&readings) {
                let sent = send_classic(&engine.compositor, &cfg, &data, &mut wire, |bytes| {
                    if revision != engine.classic_revision.load(Ordering::Acquire) {
                        return Err("方屏配置已变化".into());
                    }
                    usb.push_frame(bytes)
                });
                *engine.device.lock() = usb.status();
                if sent.is_ok() {
                    last_static = Some(readings);
                    engine.classic_sent.store(revision, Ordering::Release);
                } else {
                    engine.classic_sent.store(0, Ordering::Release);
                    engine.config_dirty.store(true, Ordering::Release);
                }
            }
            if animated {
                Duration::from_secs_f64(1. / f64::from(cfg.fps.clamp(10, 60)))
            } else {
                Duration::from_millis(180)
            }
        };
        due = if dirty || now.saturating_duration_since(due) > period {
            now + period
        } else {
            due + period
        };
    }
    usb.disconnect();
}

#[test]
fn slow_square_transfer_does_not_block_preview_or_other_panel_samples() {
    use std::sync::mpsc::channel;
    let telemetry = Mutex::new(TelemetrySnapshot::default());
    let comp = Mutex::new(FrameCompositor::new(&Default::default()));
    let quit = AtomicBool::new(false);
    let (started, wait_started) = channel();
    let (resume, wait_resume) = channel();
    let (published, wait_published) = channel();
    thread::scope(|scope| {
        let preview = &comp;
        let output = scope.spawn(move || {
            let cfg = DisplayConfig::default();
            let mut wire = vec![0; usb_display::FRAME_BYTES];
            send_classic(
                preview,
                &cfg,
                &TelemetrySnapshot::default(),
                &mut wire,
                |frame| {
                    assert_eq!(frame.len(), usb_display::FRAME_BYTES);
                    started.send(()).unwrap();
                    wait_resume.recv_timeout(Duration::from_secs(4)).unwrap();
                    Ok(())
                },
            )
            .unwrap();
        });
        wait_started.recv_timeout(Duration::from_secs(2)).unwrap();
        let samples = scope.spawn(|| {
            let mut n = 0;
            sampling_loop(&quit, &telemetry, || {
                n += 1;
                published.send(n).unwrap();
                Some(TelemetrySnapshot {
                    cpu_usage: Some(n),
                    ..Default::default()
                })
            });
        });
        for n in 1..=2 {
            assert_eq!(
                wait_published.recv_timeout(Duration::from_secs(2)).unwrap(),
                n
            );
        }
        quit.store(true, Ordering::Release);
        samples.thread().unpark();
        samples.join().unwrap();
        assert_eq!(telemetry.lock().cpu_usage, Some(2));
        assert!(comp.try_lock().is_some());
        resume.send(()).unwrap();
        output.join().unwrap();
    });
}

#[test]
fn static_hud_only_reacts_to_visible_values_and_displayed_time_precision() {
    let mut cfg = DisplayConfig::default();
    let mut snap = TelemetrySnapshot::default();
    let first = VisibleReadings::new(&cfg, &snap);
    snap.gpu_power_w = Some(127);
    assert!(first == VisibleReadings::new(&cfg, &snap));
    snap.second = 1;
    assert!(first != VisibleReadings::new(&cfg, &snap));
    cfg.media_kind = MediaKind::Image;
    let background = VisibleReadings::new(&cfg, &snap);
    snap.second = 2;
    assert!(background == VisibleReadings::new(&cfg, &snap));
    snap.minute = 1;
    assert!(background != VisibleReadings::new(&cfg, &snap));
    snap.minute = 0;
    snap.cpu_usage = Some(0);
    assert!(background != VisibleReadings::new(&cfg, &snap));
}
