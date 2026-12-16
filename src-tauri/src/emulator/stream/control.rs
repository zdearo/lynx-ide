//! Direct scrcpy control-channel input for touch gestures.
//!
//! The server expects `INJECT_TOUCH_EVENT` messages (protocol v2.4+): a 32-byte big-endian
//! packet carrying the Android motion action, the generic-finger pointer id, pixel position,
//! screen size, pressure and buttons.

use std::io::Write;
use std::net::TcpStream;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::emulator::types::{EmulatorTouchPhase, EmulatorTouchPoint};

const TYPE_INJECT_TOUCH_EVENT: u8 = 2;
const ACTION_DOWN: u8 = 0;
const ACTION_UP: u8 = 1;
const ACTION_MOVE: u8 = 2;
const POINTER_ID_GENERIC_FINGER: u64 = u64::MAX - 1; // -2 as a two's-complement u64
const BUTTON_PRIMARY: u32 = 1;
const PRESSURE_FULL: u16 = 0xFFFF;
const TOUCH_MESSAGE_LEN: usize = 32;
const WRITE_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Inner {
    socket: Option<TcpStream>,
    width: u16,
    height: u16,
    pointer_down: bool,
    last_pixel: Option<(i32, i32)>,
    last_size: Option<(u16, u16)>,
}

#[derive(Default)]
pub(super) struct Control {
    inner: Mutex<Inner>,
}

impl Control {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn attach(&self, socket: TcpStream) {
        let _ = socket.set_nodelay(true);
        let _ = socket.set_write_timeout(Some(WRITE_TIMEOUT));
        let mut guard = self.lock();
        guard.socket = Some(socket);
        guard.pointer_down = false;
        guard.last_pixel = None;
        guard.last_size = None;
    }

    pub(super) fn detach(&self) {
        let mut guard = self.lock();
        let _ = guard.release_previous();
        guard.socket = None;
        guard.pointer_down = false;
        guard.last_pixel = None;
        guard.last_size = None;
    }

    pub(super) fn set_size(&self, width: u32, height: u32) {
        let mut guard = self.lock();
        guard.width = u16::try_from(width).unwrap_or(u16::MAX);
        guard.height = u16::try_from(height).unwrap_or(u16::MAX);
    }

    pub(super) fn send_touch(&self, points: &[EmulatorTouchPoint]) -> Result<bool, String> {
        let mut guard = self.lock();
        if guard.socket.is_none() {
            return Ok(false);
        }
        validate_points(points)?;
        if guard.width == 0 || guard.height == 0 {
            return Ok(false);
        }
        let screen_width = guard.width;
        let screen_height = guard.height;
        for point in points {
            let x = to_pixel(point.x, u32::from(screen_width));
            let y = to_pixel(point.y, u32::from(screen_height));
            match point.phase {
                EmulatorTouchPhase::Begin => {
                    if guard.pointer_down {
                        guard.release_previous()?;
                    }
                    guard.pointer_down = true;
                    guard.last_pixel = Some((x, y));
                    guard.last_size = Some((screen_width, screen_height));
                    guard.write_or_close(encode_touch(
                        ACTION_DOWN,
                        x,
                        y,
                        screen_width,
                        screen_height,
                        PRESSURE_FULL,
                        BUTTON_PRIMARY,
                    ))?;
                }
                EmulatorTouchPhase::Move => {
                    if !guard.pointer_down {
                        continue;
                    }
                    guard.last_pixel = Some((x, y));
                    guard.last_size = Some((screen_width, screen_height));
                    guard.write_or_close(encode_touch(
                        ACTION_MOVE,
                        x,
                        y,
                        screen_width,
                        screen_height,
                        PRESSURE_FULL,
                        BUTTON_PRIMARY,
                    ))?;
                }
                EmulatorTouchPhase::End => {
                    if !guard.pointer_down {
                        continue;
                    }
                    guard.last_pixel = Some((x, y));
                    guard.last_size = Some((screen_width, screen_height));
                    guard.pointer_down = false;
                    let result = guard.write_or_close(encode_touch(
                        ACTION_UP,
                        x,
                        y,
                        screen_width,
                        screen_height,
                        0,
                        0,
                    ));
                    guard.last_pixel = None;
                    guard.last_size = None;
                    result?;
                }
            }
        }
        Ok(true)
    }
}

impl Inner {
    fn release_previous(&mut self) -> Result<(), String> {
        if !self.pointer_down {
            return Ok(());
        }
        self.pointer_down = false;
        let (Some((x, y)), Some((width, height))) = (self.last_pixel.take(), self.last_size.take())
        else {
            return Ok(());
        };
        self.write_or_close(encode_touch(ACTION_UP, x, y, width, height, 0, 0))
    }

    fn write_or_close(&mut self, frame: [u8; TOUCH_MESSAGE_LEN]) -> Result<(), String> {
        let Some(socket) = self.socket.as_mut() else {
            self.pointer_down = false;
            self.last_pixel = None;
            self.last_size = None;
            return Err("scrcpy control channel is closed".to_owned());
        };
        match write_frame(socket, &frame) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.socket = None;
                self.pointer_down = false;
                self.last_pixel = None;
                self.last_size = None;
                Err(error)
            }
        }
    }
}

fn validate_points(points: &[EmulatorTouchPoint]) -> Result<(), String> {
    for point in points {
        if !point.x.is_finite()
            || !point.y.is_finite()
            || !(0.0..=1.0).contains(&point.x)
            || !(0.0..=1.0).contains(&point.y)
        {
            return Err("touch coordinates must be normalized between 0 and 1".to_owned());
        }
    }
    Ok(())
}

fn to_pixel(value: f64, dimension: u32) -> i32 {
    if dimension == 0 {
        return 0;
    }
    let max = f64::from(dimension - 1);
    let rounded = (value * f64::from(dimension)).round();
    if rounded <= 0.0 {
        0
    } else if rounded >= max {
        dimension as i32 - 1
    } else {
        rounded as i32
    }
}

fn encode_touch(
    action: u8,
    x: i32,
    y: i32,
    screen_width: u16,
    screen_height: u16,
    pressure: u16,
    buttons: u32,
) -> [u8; TOUCH_MESSAGE_LEN] {
    let mut frame = [0u8; TOUCH_MESSAGE_LEN];
    frame[0] = TYPE_INJECT_TOUCH_EVENT;
    frame[1] = action;
    frame[2..10].copy_from_slice(&POINTER_ID_GENERIC_FINGER.to_be_bytes());
    frame[10..14].copy_from_slice(&x.to_be_bytes());
    frame[14..18].copy_from_slice(&y.to_be_bytes());
    frame[18..20].copy_from_slice(&screen_width.to_be_bytes());
    frame[20..22].copy_from_slice(&screen_height.to_be_bytes());
    frame[22..24].copy_from_slice(&pressure.to_be_bytes());
    frame[24..28].copy_from_slice(&BUTTON_PRIMARY.to_be_bytes());
    frame[28..32].copy_from_slice(&buttons.to_be_bytes());
    frame
}

fn write_frame(socket: &mut TcpStream, frame: &[u8; TOUCH_MESSAGE_LEN]) -> Result<(), String> {
    socket
        .write_all(frame)
        .map_err(|error| format!("scrcpy control write failed: {error}"))
}
