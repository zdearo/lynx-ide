use super::{Shared, jpeg::JpegSplitter, next_sequence};

#[test]
fn stream_only_delivers_latest_and_never_replays_after_pause_or_error() {
    let stream = Shared::new();
    stream.publish(vec![10]);
    stream.publish(vec![11]);
    assert_eq!(stream.frame(0).unwrap(), [2, 0, 0, 0, 11]);
    assert!(stream.frame(2).unwrap().is_empty());
    stream.set_visible(false);
    stream.publish(vec![12]);
    stream.set_visible(true);
    assert!(stream.frame(0).unwrap().is_empty());
    stream.publish(vec![13]);
    stream.report_error("offline".into());
    assert_eq!(stream.frame(0).unwrap_err(), "offline");
    stream.publish(vec![14]);
    assert_eq!(stream.frame(0).unwrap()[4..], [14]);
    assert_eq!(next_sequence(u32::MAX), 1);
}

#[test]
fn split_jpegs_across_any_boundary_including_escaped_bytes_and_restart_markers() {
    let image = [
        0xff, 0xd8, 0xff, 0xe0, 0, 4, 0xff, 0xd9, 0xff, 0xda, 0, 2, 0x42, 0xff, 0, 0xff, 0xd1,
        0x11, 0xff, 0xd9,
    ];
    for size in 1..=image.len() * 2 {
        let mut parser = JpegSplitter::new();
        let mut frames = Vec::new();
        for chunk in image.repeat(2).chunks(size) {
            parser.push(chunk);
            while let Some(frame) = parser.next_frame() {
                frames.push(frame);
            }
        }
        assert_eq!(frames, [image, image], "chunk size {size}");
    }
}

#[test]
fn control_sends_moves_before_release_and_lifts_the_finger_on_detach() {
    use super::control::Control;
    use crate::emulator::types::{EmulatorTouchPhase::*, EmulatorTouchPoint};
    use std::{
        io::Read,
        net::{TcpListener, TcpStream},
        time::Duration,
    };
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let control = Control::default();
    let point = |phase, x| EmulatorTouchPoint { phase, x, y: 1.0 };
    assert!(!control.send_touch(&[point(Begin, 0.0)]).unwrap());
    control.attach(TcpStream::connect(listener.local_addr().unwrap()).unwrap());
    let (mut peer, _) = listener.accept().unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    control.set_size(900, 1920);
    assert!(
        control
            .send_touch(&[point(Begin, 0.0), point(Move, f64::NAN)])
            .is_err()
    );
    let mut read = |action, x: i32| {
        let mut msg = [0; 32];
        peer.read_exact(&mut msg).unwrap();
        assert_eq!(msg[0..2], [2, action]);
        assert_eq!(msg[10..14], x.to_be_bytes());
        assert_eq!(msg[14..18], 1919i32.to_be_bytes());
        assert_eq!(msg[18..20], 900u16.to_be_bytes());
        assert_eq!(msg[20..22], 1920u16.to_be_bytes());
        assert_eq!(msg[22..24], if action == 1 { [0, 0] } else { [255, 255] });
    };
    control
        .send_touch(&[point(Move, 0.1), point(Begin, 0.0)])
        .unwrap();
    read(0, 0);
    control.send_touch(&[point(Move, 0.5)]).unwrap();
    read(2, 450);
    control
        .send_touch(&[point(End, 1.0), point(Begin, 0.5)])
        .unwrap();
    read(1, 899);
    read(0, 450);
    control.detach();
    read(1, 450);
}

#[test]
fn touch_geometry_follows_the_actual_jpeg_instead_of_the_native_screen() {
    let header = [
        0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 11, 8, 7, 128, 3, 132, 1, 1, 17, 0,
        0xff, 0xd9,
    ];
    assert_eq!(super::jpeg::dimensions(&header), Some((900, 1920)));
    assert_eq!(super::jpeg::dimensions(&header[..14]), None);
}
