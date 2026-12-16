//! ADB input: touch gestures, tap/swipe/scroll, text, keys, hardware buttons and rotation.

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use crate::emulator::error::EmulatorError;
use crate::emulator::process::{TIMEOUT_INPUT, ensure_adb_ok, output_text, run_adb};
use crate::emulator::types::{
    EmulatorAccessibilityBounds, EmulatorButton, EmulatorInput, EmulatorTouchPhase,
    EmulatorTouchPoint,
};
use crate::emulator::validation::{shell_quote, validate_serial};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenSize {
    pub width: u32,
    pub height: u32,
}

fn lock_cache(cache: &Mutex<Option<ScreenSize>>) -> MutexGuard<'_, Option<ScreenSize>> {
    cache.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn oriented_size(size: ScreenSize, rotation: u32) -> ScreenSize {
    match rotation {
        90 | 270 => ScreenSize {
            width: size.height,
            height: size.width,
        },
        _ => size,
    }
}

/// Converts UIAutomator pixel bounds to normalized coordinates in the display's current rotation.
pub(crate) fn normalized_bounds_center(
    bounds: &EmulatorAccessibilityBounds,
    screen: ScreenSize,
    rotation: u32,
) -> Result<(f64, f64), EmulatorError> {
    if bounds.right <= bounds.left || bounds.bottom <= bounds.top {
        return Err(EmulatorError::InvalidInput(
            "the matched element has empty bounds".to_owned(),
        ));
    }
    let oriented = oriented_size(screen, rotation);
    if oriented.width == 0 || oriented.height == 0 {
        return Err(EmulatorError::InvalidInput(
            "the display size is unavailable".to_owned(),
        ));
    }
    let center_x = (f64::from(bounds.left) + f64::from(bounds.right)) / 2.0;
    let center_y = (f64::from(bounds.top) + f64::from(bounds.bottom)) / 2.0;
    let x = center_x / f64::from(oriented.width);
    let y = center_y / f64::from(oriented.height);
    if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
        return Err(EmulatorError::InvalidInput(format!(
            "element bounds [{},{}][{},{}] fall outside the {}x{} display",
            bounds.left, bounds.top, bounds.right, bounds.bottom, oriented.width, oriented.height
        )));
    }
    Ok((x, y))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RotationPreference {
    pub accelerometer_rotation: Option<String>,
    pub user_rotation: Option<String>,
}

fn read_setting(adb: &Path, serial: &str, key: &str) -> Result<Option<String>, EmulatorError> {
    validate_serial(serial)?;
    let output = run_adb(
        adb,
        &["-s", serial, "shell", "settings", "get", "system", key],
        TIMEOUT_INPUT,
        "adb settings get",
    )?;
    ensure_adb_ok(&output, "adb settings get")?;
    let value = output_text(&output.stdout);
    if value.is_empty() || value == "null" {
        return Ok(None);
    }
    if value.len() <= 2 && value.chars().all(|c| c.is_ascii_digit()) {
        Ok(Some(value))
    } else {
        Err(EmulatorError::Output(format!(
            "unexpected system setting {key}: {value}"
        )))
    }
}

pub(crate) fn read_device_rotation(adb: &Path, serial: &str) -> Option<u32> {
    validate_serial(serial).ok()?;
    let output = run_adb(
        adb,
        &[
            "-s",
            serial,
            "shell",
            "settings",
            "get",
            "system",
            "user_rotation",
        ],
        TIMEOUT_INPUT,
        "adb settings get",
    )
    .ok()?;
    if !output.status.success() {
        return None;
    }
    match output_text(&output.stdout).parse::<u32>().ok()? {
        0 => Some(0),
        1 => Some(90),
        2 => Some(180),
        3 => Some(270),
        _ => None,
    }
}

pub(crate) fn capture_rotation_preference(
    adb: &Path,
    serial: &str,
) -> Result<RotationPreference, EmulatorError> {
    Ok(RotationPreference {
        accelerometer_rotation: read_setting(adb, serial, "accelerometer_rotation")?,
        user_rotation: read_setting(adb, serial, "user_rotation")?,
    })
}

fn restore_setting(
    adb: &Path,
    serial: &str,
    key: &str,
    value: Option<&str>,
) -> Result<(), EmulatorError> {
    let command = match value {
        Some(value) => {
            if value.is_empty() || value.len() > 2 || !value.chars().all(|c| c.is_ascii_digit()) {
                return Err(EmulatorError::InvalidArgument(format!(
                    "invalid saved system setting {key}"
                )));
            }
            format!("settings put system {key} {value}")
        }
        None => format!("settings delete system {key}"),
    };
    run_shell_command(adb, serial, &command, "restore rotation setting")
}

pub(crate) fn restore_rotation_preference(
    adb: &Path,
    serial: &str,
    preference: &RotationPreference,
) -> Result<(), EmulatorError> {
    let user_result = restore_setting(
        adb,
        serial,
        "user_rotation",
        preference.user_rotation.as_deref(),
    );
    let accelerometer_result = restore_setting(
        adb,
        serial,
        "accelerometer_rotation",
        preference.accelerometer_rotation.as_deref(),
    );
    user_result.and(accelerometer_result)
}

pub(crate) fn parse_wm_size(stdout: &str) -> Option<ScreenSize> {
    let mut physical = None;
    for raw in stdout.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("Override size:") {
            if let Some(size) = parse_dimensions(rest) {
                return Some(size);
            }
        } else if let Some(rest) = line.strip_prefix("Physical size:")
            && physical.is_none()
        {
            physical = parse_dimensions(rest);
        }
    }
    physical
}

fn parse_dimensions(text: &str) -> Option<ScreenSize> {
    let token = text.split_whitespace().next()?;
    let (width, height) = token.split_once('x').or_else(|| token.split_once('X'))?;
    let width = width.parse::<u32>().ok()?;
    let height = height.parse::<u32>().ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    Some(ScreenSize { width, height })
}

pub(crate) fn read_screen_size(adb: &Path, serial: &str) -> Result<ScreenSize, EmulatorError> {
    validate_serial(serial)?;
    let output = run_adb(
        adb,
        &["-s", serial, "shell", "wm", "size"],
        TIMEOUT_INPUT,
        "adb wm size",
    )?;
    ensure_adb_ok(&output, "adb wm size")?;
    parse_wm_size(&String::from_utf8_lossy(&output.stdout))
        .ok_or_else(|| EmulatorError::Output(format!("could not read the screen size of {serial}")))
}

fn screen_size(
    adb: &Path,
    serial: &str,
    cache: &Mutex<Option<ScreenSize>>,
) -> Result<ScreenSize, EmulatorError> {
    if let Some(size) = *lock_cache(cache) {
        return Ok(size);
    }
    let size = read_screen_size(adb, serial)?;
    *lock_cache(cache) = Some(size);
    Ok(size)
}

fn validate_unit(value: f64, label: &str) -> Result<(), EmulatorError> {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return Err(EmulatorError::InvalidInput(format!(
            "{label} must be a normalized coordinate between 0 and 1"
        )));
    }
    Ok(())
}

fn to_pixel(value: f64, dimension: u32) -> u32 {
    if dimension == 0 {
        return 0;
    }
    let max = f64::from(dimension - 1);
    let rounded = (value * f64::from(dimension)).round();
    if rounded <= 0.0 {
        0
    } else if rounded >= max {
        dimension - 1
    } else {
        rounded as u32
    }
}

fn run_shell_command(
    adb: &Path,
    serial: &str,
    command: &str,
    operation: &str,
) -> Result<(), EmulatorError> {
    validate_serial(serial)?;
    let output = run_adb(
        adb,
        &["-s", serial, "shell", command],
        TIMEOUT_INPUT,
        operation,
    )?;
    ensure_adb_ok(&output, operation)
}

fn run_shell_args(
    adb: &Path,
    serial: &str,
    args: &[&str],
    operation: &str,
) -> Result<(), EmulatorError> {
    validate_serial(serial)?;
    let mut all = vec!["-s", serial, "shell"];
    all.extend_from_slice(args);
    let output = run_adb(adb, &all, TIMEOUT_INPUT, operation)?;
    ensure_adb_ok(&output, operation)
}

fn send_tap(
    adb: &Path,
    serial: &str,
    x: f64,
    y: f64,
    cache: &Mutex<Option<ScreenSize>>,
    rotation: u32,
) -> Result<(), EmulatorError> {
    validate_unit(x, "x")?;
    validate_unit(y, "y")?;
    let size = oriented_size(screen_size(adb, serial, cache)?, rotation);
    let px = to_pixel(x, size.width).to_string();
    let py = to_pixel(y, size.height).to_string();
    run_shell_args(adb, serial, &["input", "tap", &px, &py], "adb input tap")
}

fn send_swipe(
    adb: &Path,
    serial: &str,
    (from_x, from_y): (f64, f64),
    (to_x, to_y): (f64, f64),
    duration_ms: Option<u32>,
    cache: &Mutex<Option<ScreenSize>>,
    rotation: u32,
) -> Result<(), EmulatorError> {
    validate_unit(from_x, "from_x")?;
    validate_unit(from_y, "from_y")?;
    validate_unit(to_x, "to_x")?;
    validate_unit(to_y, "to_y")?;
    let size = oriented_size(screen_size(adb, serial, cache)?, rotation);
    let sx = to_pixel(from_x, size.width).to_string();
    let sy = to_pixel(from_y, size.height).to_string();
    let ex = to_pixel(to_x, size.width).to_string();
    let ey = to_pixel(to_y, size.height).to_string();
    let duration = duration_ms.unwrap_or(300).clamp(1, 10_000).to_string();
    run_shell_args(
        adb,
        serial,
        &["input", "swipe", &sx, &sy, &ex, &ey, &duration],
        "adb input swipe",
    )
}

fn send_scroll(
    adb: &Path,
    serial: &str,
    (x, y): (f64, f64),
    (delta_x, delta_y): (Option<f64>, Option<f64>),
    cache: &Mutex<Option<ScreenSize>>,
    rotation: u32,
) -> Result<(), EmulatorError> {
    validate_unit(x, "x")?;
    validate_unit(y, "y")?;
    let dx = delta_x.unwrap_or(0.0);
    let dy = delta_y.unwrap_or(0.0);
    if !dx.is_finite() || !dy.is_finite() {
        return Err(EmulatorError::InvalidInput(
            "scroll delta must be a finite number".to_owned(),
        ));
    }
    if dx == 0.0 && dy == 0.0 {
        return Ok(());
    }
    let end_x = (x - dx).clamp(0.0, 1.0);
    let end_y = (y - dy).clamp(0.0, 1.0);
    send_swipe(
        adb,
        serial,
        (x, y),
        (end_x, end_y),
        Some(250),
        cache,
        rotation,
    )
}

fn validate_text(text: &str) -> Result<(), EmulatorError> {
    if text.chars().any(char::is_control) {
        let allowed = text
            .chars()
            .all(|c| c == '\n' || c == '\r' || c == '\t' || (!c.is_control()));
        if !allowed {
            return Err(EmulatorError::InvalidInput(
                "text contains a control character that adb input text cannot send".to_owned(),
            ));
        }
    }
    if text
        .chars()
        .any(|c| c != '\n' && c != '\r' && c != '\t' && !(' '..='~').contains(&c))
    {
        return Err(EmulatorError::InvalidInput(
            "adb input text supports printable US ASCII only; use the stream view for other characters"
                .to_owned(),
        ));
    }
    Ok(())
}

fn send_text_segment(adb: &Path, serial: &str, segment: &str) -> Result<(), EmulatorError> {
    // `input text` replaces %s with a space and has no escape for a literal "%s": split between
    // the percent and the s so each call receives a literal.
    let bytes = segment.as_bytes();
    let mut split_points = Vec::new();
    let mut index = 0usize;
    while index + 1 < bytes.len() {
        if bytes[index] == b'%' && bytes[index + 1] == b's' {
            split_points.push(index + 1);
            index += 2;
        } else {
            index += 1;
        }
    }
    let mut start = 0usize;
    for point in split_points
        .into_iter()
        .chain(std::iter::once(segment.len()))
    {
        if point > start {
            let chunk = &segment[start..point];
            let escaped = chunk.replace(' ', "%s");
            let command = format!("input text {}", shell_quote(&escaped));
            run_shell_command(adb, serial, &command, "adb input text")?;
        }
        start = point;
    }
    Ok(())
}

fn send_text(adb: &Path, serial: &str, text: &str) -> Result<(), EmulatorError> {
    validate_text(text)?;
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    for (line_index, line) in normalized.split('\n').enumerate() {
        if line_index > 0 {
            send_keycode(adb, serial, 66)?;
        }
        for (tab_index, segment) in line.split('\t').enumerate() {
            if tab_index > 0 {
                send_keycode(adb, serial, 61)?;
            }
            if !segment.is_empty() {
                send_text_segment(adb, serial, segment)?;
            }
        }
    }
    Ok(())
}

fn send_keycode(adb: &Path, serial: &str, keycode: u32) -> Result<(), EmulatorError> {
    let command = format!("input keyevent {keycode}");
    run_shell_command(adb, serial, &command, "adb input keyevent")
}

pub(crate) fn keycode_for_key(key: &str) -> Result<u32, EmulatorError> {
    let raw = key.trim();
    if raw.is_empty() {
        return Err(EmulatorError::InvalidInput("key is empty".to_owned()));
    }
    if let Ok(code) = raw.parse::<u32>() {
        if code <= 400 {
            return Ok(code);
        }
        return Err(EmulatorError::InvalidInput(format!(
            "keycode {code} is out of range"
        )));
    }
    let lowered = raw.to_ascii_lowercase().replace([' ', '-'], "_");
    let name = lowered.strip_prefix("keycode_").unwrap_or(&lowered);
    if let Some(rest) = name.strip_prefix("key")
        && rest.len() == 1
        && rest.as_bytes()[0].is_ascii_alphabetic()
    {
        return letter_keycode(rest.as_bytes()[0]);
    }
    if let Some(rest) = name.strip_prefix("digit")
        && rest.len() == 1
        && rest.as_bytes()[0].is_ascii_digit()
    {
        return digit_keycode(rest.as_bytes()[0]);
    }
    if name.len() == 1 {
        let byte = name.as_bytes()[0];
        if byte.is_ascii_alphabetic() {
            return letter_keycode(byte);
        }
        if byte.is_ascii_digit() {
            return digit_keycode(byte);
        }
        return match byte {
            b' ' => Ok(62),
            b',' => Ok(55),
            b'.' => Ok(56),
            b'-' => Ok(69),
            b'=' => Ok(70),
            b'[' => Ok(71),
            b']' => Ok(72),
            b'\\' => Ok(73),
            b';' => Ok(74),
            b'\'' => Ok(75),
            b'/' => Ok(76),
            b'`' => Ok(68),
            b'@' => Ok(77),
            _ => Err(EmulatorError::InvalidInput(format!("unknown key: {key}"))),
        };
    }
    let code = match name {
        "enter" | "return" => 66,
        "backspace" => 67,
        "delete" | "del" | "forward_delete" | "forwarddelete" => 112,
        "tab" => 61,
        "escape" | "esc" => 111,
        "space" | "spacebar" => 62,
        "arrowup" | "up" | "dpad_up" => 19,
        "arrowdown" | "down" | "dpad_down" => 20,
        "arrowleft" | "left" | "dpad_left" => 21,
        "arrowright" | "right" | "dpad_right" => 22,
        "dpad_center" | "center" => 23,
        "home" | "move_home" => 122,
        "end" | "move_end" => 123,
        "pageup" | "page_up" => 92,
        "pagedown" | "page_down" => 93,
        "back" => 4,
        "recents" | "recent" | "overview" | "app_switch" => 187,
        "power" | "lock" => 26,
        "volumeup" | "volume_up" | "volup" => 24,
        "volumedown" | "volume_down" | "voldown" => 25,
        "mute" => 164,
        "menu" => 82,
        "search" => 84,
        "camera" => 27,
        "cut" => 277,
        "copy" => 278,
        "paste" => 279,
        "media_play_pause" => 85,
        "media_next" => 87,
        "media_previous" => 88,
        "media_play" => 126,
        "media_pause" => 127,
        _ => {
            return Err(EmulatorError::InvalidInput(format!("unknown key: {key}")));
        }
    };
    Ok(code)
}

fn letter_keycode(byte: u8) -> Result<u32, EmulatorError> {
    let lower = byte.to_ascii_lowercase();
    if lower.is_ascii_lowercase() {
        Ok(29 + u32::from(lower - b'a'))
    } else {
        Err(EmulatorError::InvalidInput(format!(
            "unknown key letter: {}",
            char::from(byte)
        )))
    }
}

fn digit_keycode(byte: u8) -> Result<u32, EmulatorError> {
    if byte.is_ascii_digit() {
        Ok(7 + u32::from(byte - b'0'))
    } else {
        Err(EmulatorError::InvalidInput(format!(
            "unknown key digit: {}",
            char::from(byte)
        )))
    }
}

struct KeyModifiers {
    shift: bool,
    control: bool,
    alt: bool,
    meta: bool,
}

fn send_key(
    adb: &Path,
    serial: &str,
    key: &str,
    code: Option<&str>,
    modifiers: KeyModifiers,
) -> Result<(), EmulatorError> {
    let KeyModifiers {
        shift,
        control,
        alt,
        meta,
    } = modifiers;
    let keycode = keycode_for_key(key).or_else(|first| match code {
        Some(code) if !code.trim().is_empty() => keycode_for_key(code).map_err(|_| first),
        _ => Err(first),
    })?;
    let mut modifiers = Vec::new();
    if shift {
        modifiers.push(59u32);
    }
    if control {
        modifiers.push(113u32);
    }
    if alt {
        modifiers.push(57u32);
    }
    if meta {
        modifiers.push(117u32);
    }
    if modifiers.is_empty() {
        return send_keycode(adb, serial, keycode);
    }
    let mut command = String::from("input keycombination");
    for modifier in modifiers {
        command.push(' ');
        command.push_str(&modifier.to_string());
    }
    command.push(' ');
    command.push_str(&keycode.to_string());
    run_shell_command(adb, serial, &command, "adb input keycombination")
}

fn send_button(adb: &Path, serial: &str, button: EmulatorButton) -> Result<(), EmulatorError> {
    let keycode = match button {
        EmulatorButton::Home => 3,
        EmulatorButton::Back => 4,
        EmulatorButton::Recents => 187,
        EmulatorButton::Power => 26,
        EmulatorButton::VolumeUp => 24,
        EmulatorButton::VolumeDown => 25,
    };
    send_keycode(adb, serial, keycode)
}

pub(crate) fn rotate(
    adb: &Path,
    serial: &str,
    rotation: u32,
    cache: &Mutex<Option<ScreenSize>>,
) -> Result<(), EmulatorError> {
    let value = match rotation {
        0 => 0,
        90 => 1,
        180 => 2,
        270 => 3,
        other => {
            return Err(EmulatorError::InvalidArgument(format!(
                "rotation must be 0, 90, 180 or 270, not {other}"
            )));
        }
    };
    run_shell_command(
        adb,
        serial,
        "settings put system accelerometer_rotation 0",
        "adb rotate",
    )?;
    run_shell_command(
        adb,
        serial,
        &format!("settings put system user_rotation {value}"),
        "adb rotate",
    )?;
    *lock_cache(cache) = None;
    Ok(())
}

#[derive(Debug, Clone, Default)]
pub(crate) struct GestureState {
    start: Option<(f64, f64)>,
    started_at: Option<Instant>,
}

#[derive(Debug, Clone)]
pub(crate) enum GestureCommand {
    Tap {
        x: f64,
        y: f64,
    },
    Swipe {
        from_x: f64,
        from_y: f64,
        to_x: f64,
        to_y: f64,
        duration_ms: u32,
    },
}

/// Folds a batch or stream of frontend touch points into tap/swipe ADB commands.
pub(crate) fn touch_commands(
    state: &mut Option<GestureState>,
    points: &[EmulatorTouchPoint],
    now: Instant,
) -> Result<Vec<GestureCommand>, EmulatorError> {
    let mut commands = Vec::new();
    for point in points {
        validate_unit(point.x, "x")?;
        validate_unit(point.y, "y")?;
        match point.phase {
            EmulatorTouchPhase::Begin => {
                *state = Some(GestureState {
                    start: Some((point.x, point.y)),
                    started_at: Some(now),
                });
            }
            EmulatorTouchPhase::Move => {
                // ADB input swipe is linear between the begin and end points.
            }
            EmulatorTouchPhase::End => {
                let Some(gesture) = state.take() else {
                    continue;
                };
                let (start_x, start_y) = gesture.start.unwrap_or((point.x, point.y));
                let (to_x, to_y) = (point.x, point.y);
                let distance_squared =
                    (to_x - start_x) * (to_x - start_x) + (to_y - start_y) * (to_y - start_y);
                if distance_squared < 0.0001 {
                    commands.push(GestureCommand::Tap { x: to_x, y: to_y });
                } else {
                    let elapsed = gesture
                        .started_at
                        .map(|started| now.duration_since(started))
                        .unwrap_or_default()
                        .as_millis() as u32;
                    let duration = if elapsed < 30 { 300 } else { elapsed.min(2000) };
                    commands.push(GestureCommand::Swipe {
                        from_x: start_x,
                        from_y: start_y,
                        to_x,
                        to_y,
                        duration_ms: duration,
                    });
                }
            }
        }
    }
    Ok(commands)
}

pub(crate) fn send(
    adb: &Path,
    serial: &str,
    input: &EmulatorInput,
    cache: &Mutex<Option<ScreenSize>>,
    rotation: u32,
) -> Result<(), EmulatorError> {
    validate_serial(serial)?;
    match input {
        EmulatorInput::Touch { points } => {
            let mut state = None;
            let commands = touch_commands(&mut state, points, Instant::now())?;
            for command in commands {
                send_gesture_command(adb, serial, &command, cache, rotation)?;
            }
            Ok(())
        }
        EmulatorInput::Tap { x, y } => send_tap(adb, serial, *x, *y, cache, rotation),
        EmulatorInput::Swipe {
            from_x,
            from_y,
            to_x,
            to_y,
            duration_ms,
        } => send_swipe(
            adb,
            serial,
            (*from_x, *from_y),
            (*to_x, *to_y),
            *duration_ms,
            cache,
            rotation,
        ),
        EmulatorInput::Scroll {
            x,
            y,
            delta_x,
            delta_y,
        } => send_scroll(adb, serial, (*x, *y), (*delta_x, *delta_y), cache, rotation),
        EmulatorInput::Text { text } => send_text(adb, serial, text),
        EmulatorInput::Key {
            key,
            code,
            shift,
            control,
            alt,
            meta,
        } => send_key(
            adb,
            serial,
            key,
            code.as_deref(),
            KeyModifiers {
                shift: shift.unwrap_or(false),
                control: control.unwrap_or(false),
                alt: alt.unwrap_or(false),
                meta: meta.unwrap_or(false),
            },
        ),
        EmulatorInput::Button { button } => send_button(adb, serial, *button),
        EmulatorInput::Rotate { rotation } => rotate(adb, serial, *rotation, cache),
    }
}

pub(crate) fn send_gesture_command(
    adb: &Path,
    serial: &str,
    command: &GestureCommand,
    cache: &Mutex<Option<ScreenSize>>,
    rotation: u32,
) -> Result<(), EmulatorError> {
    match command {
        GestureCommand::Tap { x, y } => send_tap(adb, serial, *x, *y, cache, rotation),
        GestureCommand::Swipe {
            from_x,
            from_y,
            to_x,
            to_y,
            duration_ms,
        } => send_swipe(
            adb,
            serial,
            (*from_x, *from_y),
            (*to_x, *to_y),
            Some(*duration_ms),
            cache,
            rotation,
        ),
    }
}
