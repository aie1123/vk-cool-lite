use super::*;

#[test]
fn only_an_unambiguous_front_panel_can_be_selected() {
    let mut ids = vec![(0x374a, 0xa005)];
    assert!(select(&ids).is_err());
    ids.push((0x345f, 0x9132));
    assert!(select(&ids).is_err()); // This ID is shared by multiple MS panels.
    ids.push((0x374a, 0xa401));
    assert!(select(&ids).is_ok());
    for dup in [DISPLAY, TOUCH] {
        let mut two = ids.clone();
        two.push(dup);
        assert!(select(&two).is_err());
    }
}

#[test]
fn landscape_rgba_rotates_clockwise_into_bgr888_with_escaped_ff() {
    assert!(encode_bgr(&[0; 4]).is_err());
    let mut rgba = vec![0; 960 * 360 * 4];
    rgba[..4].copy_from_slice(&[255, 2, 3, 255]); // top left
    rgba[959 * 4..960 * 4].copy_from_slice(&[4, 5, 255, 255]); // top right
    rgba[359 * 960 * 4..359 * 960 * 4 + 4].copy_from_slice(&[7, 8, 9, 255]);
    let frame = encode_bgr(&rgba).unwrap();
    assert_eq!(frame.len(), 1_036_816);
    assert_eq!(&frame[..8], &[255, 0, 0, 0, 0, 0x16, 0x83, 0xc0]);
    let body = &frame[8..1_036_808];
    assert_eq!(&body[..3], &[9, 8, 7]);
    assert_eq!(&body[1077..1080], &[3, 2, 254]);
    assert_eq!(&body[body.len() - 3..], &[254, 5, 4]);
    assert!(!body.contains(&255));
    assert_eq!(&frame[1_036_808..], &[255, 192, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn both_signature_reads_must_match_the_verified_chip_and_port() {
    let good = [0xb7, 0x16, 0x0a, 6];
    for (a, b) in [
        (good, good),
        (good, [0xb7, 0x16, 0x0a, 5]),
        ([0; 4], [0; 4]),
    ] {
        let mut replies = a.into_iter().chain(b);
        assert_eq!(
            identify(|_| Ok(replies.next().unwrap())).is_ok(),
            a == good && b == good
        );
    }
}

#[test]
fn reject_missing_or_duplicate_bulk_out_endpoint() {
    let config = [
        9, 2, 25, 0, 1, 1, 0, 128, 50, 9, 4, 3, 0, 1, 255, 0, 0, 0, 7, 5, 4, 2, 0, 2, 0,
    ];
    assert_eq!(interface(&config).unwrap(), 3);
    for (offset, value) in [(11, 0), (12, 1), (20, 0x84), (21, 3), (18, 0)] {
        let mut wrong = config;
        wrong[offset] = value;
        assert!(interface(&wrong).is_err());
    }
    let mut two = config.to_vec();
    two.extend_from_slice(&config[18..]);
    two[2] = 32;
    assert!(interface(&two).is_err());
}

#[derive(Default)]
struct Recorder {
    events: Vec<Vec<u8>>,
    writes: Vec<usize>,
    fail: bool,
}

impl Wire for Recorder {
    fn feature(&mut self, data: &[u8]) -> Result<()> {
        self.events.push(data.to_vec());
        Ok(())
    }

    fn read(&mut self, reg: u16) -> Result<u8> {
        Ok(if reg == 0xf005 { 0x92 } else { 0 })
    }

    fn bulk(&mut self, data: &[u8]) -> Result<usize> {
        if self.fail {
            return Ok(0);
        }
        let n = data.len().min(300_000);
        self.writes.push(n);
        Ok(n)
    }
}

#[test]
fn first_frame_is_complete_before_enable_and_restart_starts_at_one() {
    let mut wire = Recorder::default();
    let mut stream = Stream::new(Profile::Port6);
    let data = vec![0; 960 * 360 * 4];
    assert!(stream.push(&mut wire, &[]).is_err());
    assert!(wire.events.is_empty());
    stream.push(&mut wire, &data).unwrap();
    assert_eq!(wire.writes, [300_000, 300_000, 300_000, 136_816, 0]);
    assert!(wire.events.contains(&vec![166, 2, 160, 0, 1, 104, 3, 192]));
    assert!(wire.events.ends_with(&[
        vec![166, 0, 1, 100, 0, 0, 0, 0],
        vec![182, 240, 5, 0x92],
        vec![166, 5, 1]
    ]));
    stream.push(&mut wire, &data).unwrap();
    assert_eq!(*wire.events.last().unwrap(), [166, 0, 0, 100, 0, 0, 0, 0]);
    drop(stream);
    let mut reopened = Stream::new(Profile::Port6);
    reopened.push(&mut wire, &data).unwrap();
    assert_eq!(wire.events[wire.events.len() - 3][2], 1);
}

#[test]
fn interrupted_usb_transfer_does_not_commit_or_retry_on_a_stale_session() {
    let mut wire = Recorder {
        fail: true,
        ..Default::default()
    };
    let mut stream = Stream::new(Profile::Port6);
    let data = vec![0; 960 * 360 * 4];
    assert!(stream.push(&mut wire, &data).is_err());
    assert!(!wire
        .events
        .iter()
        .any(|e| e.starts_with(&[166, 0]) || e == &[166, 5, 1]));
    let n = wire.events.len();
    wire.fail = false;
    assert!(stream.push(&mut wire, &data).is_err());
    assert_eq!(wire.events.len(), n);
}

#[test]
fn mcvkc03_port_five_is_valid_but_other_ports_are_not() {
    for port in [0, 3, 4, 5, 7, 255] {
        let mut replies = [0xb7, 0x16, 0x0a, port].into_iter().cycle();
        assert_eq!(identify(|_| Ok(replies.next().unwrap())).is_ok(), port == 5);
    }
}

#[test]
fn port_five_uses_the_691216_byte_uyvy_format_and_f507_gate() {
    let mut wire = Recorder::default();
    let mut data = vec![0; 960 * 360 * 4];
    let i = 359 * 960 * 4;
    data[i..i + 4].copy_from_slice(&[255; 4]);
    let packet = encode_uyvy(&data).unwrap();
    assert_eq!(packet.len(), 691216);
    assert_eq!(&packet[..8], &[255, 0, 0, 0, 0, 22, 131, 192]);
    assert_eq!(&packet[8..12], &[128, 235, 128, 16]); // bottom-left white, next row black
    assert_eq!(&packet[691208..], &[255, 192, 0, 0, 0, 0, 0, 0]);
    let mut stream = Stream::new(Profile::Port5);
    stream.push(&mut wire, &data).unwrap();
    assert!(wire.events.contains(&vec![182, 245, 7, 2]));
    assert!(wire.events.contains(&vec![166, 1, 1, 104, 3, 192, 34, 0]));
    assert!(!wire.events.iter().any(|e| e.starts_with(&[182, 240, 5])));
    assert!(wire.events.ends_with(&[
        vec![166, 0, 1, 100, 0, 0, 0, 0],
        vec![182, 245, 7, 0],
        vec![166, 5, 1]
    ]));
    assert_eq!(wire.writes, [300000, 300000, 91216, 0]);
}

#[test]
fn sleep_only_blanks_live_streams_and_cannot_run_after_resume() {
    for (profile, expected) in [
        (Profile::Port5, vec![182, 245, 7, 2]),
        (Profile::Port6, vec![182, 240, 5, 0x82]),
    ] {
        let mut wire = Recorder::default();
        let mut stream = Stream::new(profile);
        assert!(stream.suspend(&mut wire, || true).is_err());
        assert!(wire.events.is_empty());
        stream.push(&mut wire, &vec![0; 960 * 360 * 4]).unwrap();
        wire.events.clear();
        assert!(stream.suspend(&mut wire, || false).is_err());
        assert!(wire.events.is_empty());
        stream.suspend(&mut wire, || true).unwrap();
        assert_eq!(wire.events, [vec![166, 5, 0], expected]);
        assert!(stream.push(&mut wire, &vec![0; 960 * 360 * 4]).is_err());
    }
}
