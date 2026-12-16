//! Binary, per-page surface transport for BrowserSurface views. One logical surface per page,
//! independent of the shown page, with bounded memory and delivery rate.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use lynx_browser_protocol::frame_buffer::{MAX_HEIGHT, MAX_WIDTH};
use lynx_browser_protocol::message::{
    EditCommand, KeyKind, MouseButton, PageCommand, PageId, modifiers,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri::ipc::{InvokeResponseBody, IpcResponse};

use crate::browser::BrowserError;
use crate::error::{AppError, IpcError};

use super::{BrowserService, Frame};

const MIN_FPS: u32 = 1;
const MAX_FPS: u32 = 60;
const MAX_SURFACES: usize = 16;
const MAX_FRAME_MEMORY_BYTES: usize = 128 * 1024 * 1024;
const MAX_TEXT_BYTES: usize = 64 * 1024;
const HEADER_BYTES: usize = 12;

const SURFACE_SHIFT: u32 = 1;
const SURFACE_CTRL: u32 = 2;
const SURFACE_ALT: u32 = 4;
const SURFACE_META: u32 = 8;

const _: () = assert!(MAX_SURFACES > 0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SurfaceMouseButton {
    Left,
    Middle,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SurfaceEditCommand {
    Copy,
    Paste,
    Cut,
    SelectAll,
    Undo,
    Redo,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SurfaceInput {
    MouseMove {
        x: f64,
        y: f64,
        modifiers: u32,
        leave: bool,
    },
    MouseButton {
        x: f64,
        y: f64,
        modifiers: u32,
        button: SurfaceMouseButton,
        pressed: bool,
        clicks: u32,
    },
    Wheel {
        x: f64,
        y: f64,
        modifiers: u32,
        delta_x: f64,
        delta_y: f64,
    },
    Key {
        key: String,
        code: String,
        pressed: bool,
        modifiers: u32,
        repeat: bool,
    },
    Text {
        text: String,
    },
    Focus {
        focused: bool,
    },
    Edit {
        command: SurfaceEditCommand,
    },
}

/// Raw frame response for the generated IPC contract.
#[derive(Type)]
pub struct SurfaceFrameBytes(#[specta(type = Vec<u8>)] Vec<u8>);

impl IpcResponse for SurfaceFrameBytes {
    fn body(self) -> tauri::Result<InvokeResponseBody> {
        Ok(InvokeResponseBody::Raw(self.0))
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ViewUpdate {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub resized: bool,
    pub visibility_changed: bool,
}

struct RawFrame {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

struct DeliveredImage {
    width: u32,
    height: u32,
    pixels: Arc<Vec<u8>>,
}

struct PageSurface {
    width: u32,
    height: u32,
    scale: f32,
    fps: u32,
    visible: bool,
    buttons: u32,
    pending: Option<RawFrame>,
    committed: Option<DeliveredImage>,
    converting: bool,
    reserved_bytes: usize,
    sequence: u32,
    last_delivered: Option<Instant>,
    last_used: Instant,
    epoch: u64,
}

impl PageSurface {
    fn new(width: u32, height: u32, scale: f32, visible: bool, fps: u32, now: Instant) -> Self {
        Self {
            width,
            height,
            scale,
            fps,
            visible,
            buttons: 0,
            pending: None,
            committed: None,
            converting: false,
            reserved_bytes: 0,
            sequence: 0,
            last_delivered: None,
            last_used: now,
            epoch: 1,
        }
    }

    fn clear_buffers(&mut self) {
        self.pending = None;
        self.committed = None;
        self.epoch = self.epoch.wrapping_add(1);
    }

    fn memory_bytes(&self) -> usize {
        self.reserved_bytes
            .saturating_add(self.pending.as_ref().map_or(0, |frame| frame.pixels.len()))
            .saturating_add(
                self.committed
                    .as_ref()
                    .map_or(0, |image| image.pixels.len()),
            )
    }

    fn clearable_bytes(&self) -> usize {
        self.pending
            .as_ref()
            .map_or(0, |frame| frame.pixels.len())
            .saturating_add(
                self.committed
                    .as_ref()
                    .map_or(0, |image| image.pixels.len()),
            )
    }
}

struct DeliveredFrame {
    sequence: u32,
    width: u32,
    height: u32,
    pixels: Arc<Vec<u8>>,
}

fn store() -> &'static Mutex<HashMap<PageId, PageSurface>> {
    static STORE: OnceLock<Mutex<HashMap<PageId, PageSurface>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock_store() -> MutexGuard<'static, HashMap<PageId, PageSurface>> {
    store().lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether a page has a visible surface that wants frames now.
pub(crate) fn wants_frame(page: PageId) -> bool {
    let map = lock_store();
    map.get(&page).is_some_and(|surface| surface.visible)
}

/// Whether an attached surface asks for the engine page to paint.
pub(crate) fn wants_visible(page: PageId) -> bool {
    let map = lock_store();
    map.get(&page).is_some_and(|surface| surface.visible)
}

/// Updates the view settings of one page with the default scale of 1.
#[cfg(test)]
pub(crate) fn set_view(
    page: PageId,
    width: u32,
    height: u32,
    visible: bool,
    fps: u32,
) -> ViewUpdate {
    set_view_with_scale(page, width, height, visible, fps, 1.0)
}

/// Updates the view settings of one page. Returns whether the engine needs a resize/visibility.
pub(crate) fn set_view_with_scale(
    page: PageId,
    width: u32,
    height: u32,
    visible: bool,
    fps: u32,
    scale: f32,
) -> ViewUpdate {
    let width = width.clamp(1, MAX_WIDTH);
    let height = height.clamp(1, MAX_HEIGHT);
    let scale = clamp_surface_scale(width, height, scale);
    let fps = fps.clamp(MIN_FPS, MAX_FPS);
    let now = Instant::now();
    let mut map = lock_store();

    let fresh = !map.contains_key(&page);
    if fresh && !visible {
        // A hidden view that was never visible takes no slot and never evicts a visible page.
        return ViewUpdate {
            width,
            height,
            scale,
            resized: false,
            visibility_changed: false,
        };
    }

    let surface = map
        .entry(page)
        .or_insert_with(|| PageSurface::new(width, height, scale, visible, fps, now));
    let resized = fresh
        || surface.width != width
        || surface.height != height
        || (surface.scale - scale).abs() > f32::EPSILON;
    let visibility_changed = fresh || surface.visible != visible;

    if surface.width != width
        || surface.height != height
        || (surface.scale - scale).abs() > f32::EPSILON
    {
        surface.width = width;
        surface.height = height;
        surface.scale = scale;
        surface.clear_buffers();
    }
    surface.fps = fps;
    surface.visible = visible;
    surface.last_used = now;

    if !visible {
        surface.clear_buffers();
        surface.buttons = 0;
        surface.last_delivered = None;
    } else if visibility_changed {
        surface.clear_buffers();
        surface.last_delivered = None;
    }

    ViewUpdate {
        width,
        height,
        scale,
        resized,
        visibility_changed,
    }
}

fn clamp_surface_scale(width: u32, height: u32, scale: f32) -> f32 {
    let minimum = 1.0_f32;
    if !scale.is_finite() || scale <= minimum {
        return minimum;
    }
    let max_scale =
        (f64::from(MAX_WIDTH) / f64::from(width)).min(f64::from(MAX_HEIGHT) / f64::from(height));
    let mut clamped = scale.min(max_scale as f32);
    while clamped > minimum {
        let width_fits = (f64::from(width) * f64::from(clamped)).ceil() <= f64::from(MAX_WIDTH);
        let height_fits = (f64::from(height) * f64::from(clamped)).ceil() <= f64::from(MAX_HEIGHT);
        if width_fits && height_fits {
            break;
        }
        clamped = f32::from_bits(clamped.to_bits() - 1);
    }
    clamped
}

/// Drops every resource held for a closed page.
pub(crate) fn forget(page: PageId) {
    lock_store().remove(&page);
}

fn valid_frame_size(width: u32, height: u32) -> Option<usize> {
    if width == 0 || height == 0 || width > MAX_WIDTH || height > MAX_HEIGHT {
        return None;
    }
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|length| length.checked_mul(4))
}

fn valid_frame(width: u32, height: u32, pixels: &[u8]) -> bool {
    valid_frame_size(width, height).is_some_and(|expected| pixels.len() == expected)
}

/// Total memory if `incoming` replaces the current page's pending buffer while keeping its
/// active conversion reservation, and how much can be freed from other pages' buffers.
fn budget_usage(
    map: &HashMap<PageId, PageSurface>,
    page: PageId,
    incoming: usize,
) -> (usize, usize) {
    let own_reserved = map.get(&page).map_or(0, |surface| surface.reserved_bytes);
    let mut needed = own_reserved.saturating_add(incoming);
    let mut clearable = 0usize;
    for (id, surface) in map {
        if *id == page {
            continue;
        }
        needed = needed.saturating_add(surface.memory_bytes());
        clearable = clearable.saturating_add(surface.clearable_bytes());
    }
    (needed, clearable)
}

fn can_store(page: PageId, incoming: usize) -> bool {
    let map = lock_store();
    let Some(surface) = map.get(&page) else {
        return false;
    };
    if !surface.visible {
        return false;
    }
    let (needed, clearable) = budget_usage(&map, page, incoming);
    needed <= MAX_FRAME_MEMORY_BYTES || needed.saturating_sub(clearable) <= MAX_FRAME_MEMORY_BYTES
}

fn store_raw(page: PageId, width: u32, height: u32, pixels: Vec<u8>) {
    if !valid_frame(width, height, &pixels) || !wants_frame(page) {
        return;
    }
    let now = Instant::now();
    let mut map = lock_store();
    if !map.get(&page).is_some_and(|surface| surface.visible) {
        return;
    }

    let (needed, clearable_total) = budget_usage(&map, page, pixels.len());
    if needed > MAX_FRAME_MEMORY_BYTES {
        // Do not evict anything when even clearing every buffer cannot make room: active
        // conversion reservations stay counted, and the incoming frame is dropped cleanly.
        if needed.saturating_sub(clearable_total) > MAX_FRAME_MEMORY_BYTES {
            return;
        }
        let mut victims: Vec<(PageId, Instant, usize)> = map
            .iter()
            .filter(|(id, _)| **id != page)
            .map(|(id, surface)| (*id, surface.last_used, surface.clearable_bytes()))
            .filter(|(_, _, clearable)| *clearable > 0)
            .collect();
        victims.sort_by_key(|(_, last_used, _)| *last_used);
        let mut current = needed;
        for (victim, _, clearable) in victims {
            if current <= MAX_FRAME_MEMORY_BYTES {
                break;
            }
            if let Some(surface) = map.get_mut(&victim) {
                surface.clear_buffers();
                current = current.saturating_sub(clearable);
            }
        }
        if current > MAX_FRAME_MEMORY_BYTES {
            return;
        }
    }

    let old_pending;
    let old_committed;
    {
        let Some(surface) = map.get_mut(&page) else {
            return;
        };
        if !surface.visible {
            return;
        }
        old_committed = surface.committed.take();
        old_pending = surface.pending.replace(RawFrame {
            width,
            height,
            pixels,
        });
        surface.last_used = now;
    }
    drop(map);
    drop(old_pending);
    drop(old_committed);
}

/// A frame source accepted by [`publish`]. Owned `Frame` avoids a copy; a borrowed `Frame` copies
/// only the raw BGRA bytes when the surface can actually keep it, and neither converts anything
/// until delivery.
pub(crate) trait SurfaceFrameSource {
    const NEEDS_COPY: bool;
    fn dimensions(&self) -> (u32, u32);
    fn into_raw_parts(self) -> (u32, u32, Vec<u8>);
}

impl SurfaceFrameSource for Frame {
    const NEEDS_COPY: bool = false;

    fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn into_raw_parts(self) -> (u32, u32, Vec<u8>) {
        (self.width, self.height, self.pixels)
    }
}

impl SurfaceFrameSource for &Frame {
    const NEEDS_COPY: bool = true;

    fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn into_raw_parts(self) -> (u32, u32, Vec<u8>) {
        (self.width, self.height, self.pixels.clone())
    }
}

/// Stores the newest BGRA frame without converting it on the link thread. The latest frame is
/// kept even faster than the view's FPS and converted only when actually delivered.
pub(crate) fn publish<F: SurfaceFrameSource>(page: PageId, frame: F) {
    if !wants_frame(page) {
        return;
    }
    let (width, height) = frame.dimensions();
    let Some(expected) = valid_frame_size(width, height) else {
        return;
    };
    if F::NEEDS_COPY && !can_store(page, expected) {
        return;
    }
    let (width, height, pixels) = frame.into_raw_parts();
    if pixels.len() != expected {
        return;
    }
    store_raw(page, width, height, pixels);
}

fn next_sequence(sequence: u32) -> u32 {
    let next = sequence.wrapping_add(1);
    if next == 0 { 1 } else { next }
}

fn take_frame(page: PageId, after: u32) -> Option<DeliveredFrame> {
    let now = Instant::now();
    let mut map = lock_store();
    let surface = map.get_mut(&page)?;
    if !surface.visible {
        return None;
    }
    surface.last_used = now;
    if surface.converting {
        return None;
    }

    if surface.pending.is_some() {
        let interval = Duration::from_secs_f64(1.0 / f64::from(surface.fps.max(MIN_FPS)));
        let due = surface
            .last_delivered
            .is_none_or(|last| now.saturating_duration_since(last) >= interval);
        if !due {
            return None;
        }
        let raw = surface.pending.take()?;
        surface.committed = None;
        surface.converting = true;
        surface.reserved_bytes = raw.pixels.len();
        surface.sequence = next_sequence(surface.sequence);
        surface.last_delivered = Some(now);
        let sequence = surface.sequence;
        let epoch = surface.epoch;
        let width = raw.width;
        let height = raw.height;
        let mut pixels = raw.pixels;
        drop(map);

        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let pixels = Arc::new(pixels);

        let mut map = lock_store();
        let Some(surface) = map.get_mut(&page) else {
            return None;
        };
        if surface.epoch != epoch {
            surface.converting = false;
            surface.reserved_bytes = 0;
            return None;
        }
        surface.converting = false;
        surface.reserved_bytes = 0;
        if !surface.visible {
            return None;
        }
        if surface.pending.is_none() {
            surface.committed = Some(DeliveredImage {
                width,
                height,
                pixels: Arc::clone(&pixels),
            });
        }
        return Some(DeliveredFrame {
            sequence,
            width,
            height,
            pixels,
        });
    }

    let committed = surface.committed.as_ref()?;
    if surface.sequence != 0 && after != surface.sequence {
        return Some(DeliveredFrame {
            sequence: surface.sequence,
            width: committed.width,
            height: committed.height,
            pixels: Arc::clone(&committed.pixels),
        });
    }
    None
}

fn frame_bytes(page: PageId, after: u32) -> Vec<u8> {
    let Some(frame) = take_frame(page, after) else {
        return Vec::new();
    };
    let mut bytes = Vec::with_capacity(HEADER_BYTES + frame.pixels.len());
    bytes.extend_from_slice(&frame.sequence.to_le_bytes());
    bytes.extend_from_slice(&frame.width.to_le_bytes());
    bytes.extend_from_slice(&frame.height.to_le_bytes());
    bytes.extend_from_slice(frame.pixels.as_slice());
    bytes
}

/// Turns one surface input into the protocol command, keeping the pressed mouse buttons across
/// moves so drags work in the off-screen page.
pub(crate) fn input_to_command(page: PageId, input: &SurfaceInput) -> Option<PageCommand> {
    match input {
        SurfaceInput::MouseMove {
            x,
            y,
            modifiers,
            leave,
        } => {
            let buttons = lock_store().get(&page).map_or(0, |surface| surface.buttons);
            Some(PageCommand::MouseMove {
                x: coordinate(*x),
                y: coordinate(*y),
                modifiers: protocol_modifiers(*modifiers) | buttons,
                leave: *leave,
            })
        }
        SurfaceInput::MouseButton {
            x,
            y,
            modifiers,
            button,
            pressed,
            clicks,
        } => {
            let bit = button_bit(*button);
            let buttons = {
                let mut map = lock_store();
                match map.get_mut(&page) {
                    Some(surface) => {
                        if *pressed {
                            surface.buttons |= bit;
                        } else {
                            surface.buttons &= !bit;
                        }
                        surface.buttons
                    }
                    None => {
                        if *pressed {
                            bit
                        } else {
                            0
                        }
                    }
                }
            };
            Some(PageCommand::MouseClick {
                x: coordinate(*x),
                y: coordinate(*y),
                button: mouse_button(*button),
                pressed: *pressed,
                clicks: (*clicks).clamp(1, 3) as u8,
                modifiers: protocol_modifiers(*modifiers) | buttons,
            })
        }
        SurfaceInput::Wheel {
            x,
            y,
            modifiers,
            delta_x,
            delta_y,
        } => {
            let buttons = lock_store().get(&page).map_or(0, |surface| surface.buttons);
            Some(PageCommand::MouseWheel {
                x: coordinate(*x),
                y: coordinate(*y),
                delta_x: coordinate(*delta_x),
                delta_y: coordinate(*delta_y),
                modifiers: protocol_modifiers(*modifiers) | buttons,
            })
        }
        SurfaceInput::Key {
            key,
            code,
            pressed,
            modifiers,
            repeat: _,
        } => {
            let windows_code = windows_code_of(key, code);
            if windows_code == 0 {
                return None;
            }
            Some(PageCommand::Key {
                kind: if *pressed { KeyKind::Down } else { KeyKind::Up },
                windows_code,
                native_code: windows_code,
                modifiers: protocol_modifiers(*modifiers),
                character: if *pressed {
                    control_character(windows_code)
                } else {
                    0
                },
            })
        }
        SurfaceInput::Text { text } => {
            if text.is_empty() || text.len() > MAX_TEXT_BYTES {
                return None;
            }
            Some(PageCommand::Text { text: text.clone() })
        }
        SurfaceInput::Focus { focused } => {
            if !*focused {
                let mut map = lock_store();
                if let Some(surface) = map.get_mut(&page) {
                    surface.buttons = 0;
                }
            }
            Some(PageCommand::Focus { focused: *focused })
        }
        SurfaceInput::Edit { command } => Some(PageCommand::Edit {
            command: edit_command(*command),
        }),
    }
}

fn coordinate(value: f64) -> i32 {
    if value.is_finite() {
        value
            .round()
            .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
    } else {
        0
    }
}

fn protocol_modifiers(mask: u32) -> u32 {
    let mut bits = 0;
    if mask & SURFACE_SHIFT != 0 {
        bits |= modifiers::SHIFT;
    }
    if mask & SURFACE_CTRL != 0 {
        bits |= modifiers::CONTROL;
    }
    if mask & SURFACE_ALT != 0 {
        bits |= modifiers::ALT;
    }
    if mask & SURFACE_META != 0 {
        bits |= modifiers::COMMAND;
    }
    bits
}

fn button_bit(button: SurfaceMouseButton) -> u32 {
    match button {
        SurfaceMouseButton::Left => modifiers::LEFT_BUTTON,
        SurfaceMouseButton::Middle => modifiers::MIDDLE_BUTTON,
        SurfaceMouseButton::Right => modifiers::RIGHT_BUTTON,
    }
}

fn mouse_button(button: SurfaceMouseButton) -> MouseButton {
    match button {
        SurfaceMouseButton::Left => MouseButton::Left,
        SurfaceMouseButton::Middle => MouseButton::Middle,
        SurfaceMouseButton::Right => MouseButton::Right,
    }
}

fn edit_command(command: SurfaceEditCommand) -> EditCommand {
    match command {
        SurfaceEditCommand::Copy => EditCommand::Copy,
        SurfaceEditCommand::Paste => EditCommand::Paste,
        SurfaceEditCommand::Cut => EditCommand::Cut,
        SurfaceEditCommand::SelectAll => EditCommand::SelectAll,
        SurfaceEditCommand::Undo => EditCommand::Undo,
        SurfaceEditCommand::Redo => EditCommand::Redo,
    }
}

fn windows_code_of(key: &str, code: &str) -> i32 {
    code_windows_code(code)
        .or_else(|| named_key_code(key))
        .or_else(|| single_character_code(key))
        .unwrap_or(0)
}

fn code_windows_code(code: &str) -> Option<i32> {
    if let Some(letter) = code.strip_prefix("Key") {
        let mut chars = letter.chars();
        if let (Some(character), None) = (chars.next(), chars.next())
            && character.is_ascii_alphabetic()
        {
            return Some(i32::from(character.to_ascii_uppercase() as u8));
        }
    }
    if let Some(digit) = code.strip_prefix("Digit") {
        let mut chars = digit.chars();
        if let (Some(character), None) = (chars.next(), chars.next())
            && character.is_ascii_digit()
        {
            return Some(48 + i32::from(character as u8 - b'0'));
        }
    }
    if let Some(digit) = code.strip_prefix("Numpad") {
        if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() {
            return Some(96 + i32::from(digit.as_bytes()[0] - b'0'));
        }
        match digit {
            "Add" => return Some(107),
            "Subtract" => return Some(109),
            "Multiply" => return Some(106),
            "Divide" => return Some(111),
            "Decimal" => return Some(110),
            "Enter" => return Some(13),
            _ => {}
        }
    }
    named_key_code(code)
}

fn named_key_code(name: &str) -> Option<i32> {
    let code = match name {
        "Space" | "Spacebar" | " " => 32,
        "Enter" | "Return" => 13,
        "Tab" => 9,
        "Backspace" => 8,
        "Escape" | "Esc" => 27,
        "Delete" | "Del" => 46,
        "Insert" => 45,
        "Home" => 36,
        "End" => 35,
        "PageUp" => 33,
        "PageDown" => 34,
        "ArrowLeft" | "Left" => 37,
        "ArrowUp" | "Up" => 38,
        "ArrowRight" | "Right" => 39,
        "ArrowDown" | "Down" => 40,
        "Shift" | "ShiftLeft" | "ShiftRight" => 16,
        "Control" | "ControlLeft" | "ControlRight" => 17,
        "Alt" | "AltLeft" | "AltRight" => 18,
        "Meta" | "MetaLeft" | "OSLeft" => 91,
        "MetaRight" | "OSRight" => 92,
        "CapsLock" => 20,
        "NumLock" => 144,
        "ScrollLock" => 145,
        "Pause" => 19,
        "PrintScreen" => 44,
        "ContextMenu" => 93,
        "Comma" | "," => 188,
        "Period" | "." => 190,
        "Slash" | "/" => 191,
        "Semicolon" | ";" => 186,
        "Quote" | "'" => 222,
        "BracketLeft" | "[" => 219,
        "BracketRight" | "]" => 221,
        "Backslash" | "\\" => 220,
        "IntlBackslash" => 226,
        "Minus" | "-" => 189,
        "Equal" | "=" | "+" => 187,
        "Backquote" | "`" => 192,
        other => return function_key_code(other),
    };
    Some(code)
}

fn function_key_code(name: &str) -> Option<i32> {
    let number = name.strip_prefix('F')?;
    if number.is_empty() || number.len() > 2 {
        return None;
    }
    let number: i32 = number.parse().ok()?;
    (1..=12).contains(&number).then_some(111 + number)
}

fn single_character_code(key: &str) -> Option<i32> {
    let mut chars = key.chars();
    let character = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    if character.is_ascii_alphabetic() {
        return Some(i32::from(character.to_ascii_uppercase() as u8));
    }
    if character.is_ascii_digit() {
        return Some(i32::from(character as u8));
    }
    None
}

fn control_character(windows_code: i32) -> u16 {
    match windows_code {
        8 => 8,
        9 => 9,
        13 => 13,
        _ => 0,
    }
}

fn check_supported() -> Result<(), IpcError> {
    if cfg!(not(any(target_os = "linux", windows))) {
        Err(IpcError::from(AppError::from(BrowserError::Unsupported)))
    } else {
        Ok(())
    }
}

fn ipc_error(error: BrowserError) -> IpcError {
    IpcError::from(AppError::from(error))
}

#[tauri::command]
#[specta::specta]
pub async fn browser_surface_view(
    service: State<'_, Arc<BrowserService>>,
    page: u32,
    width: u32,
    height: u32,
    visible: bool,
    fps: u32,
    scale: f32,
) -> Result<(), IpcError> {
    check_supported()?;
    service
        .surface_view(page, width, height, visible, fps, scale)
        .map_err(ipc_error)
}

#[tauri::command]
#[specta::specta]
pub async fn browser_surface_frame(
    service: State<'_, Arc<BrowserService>>,
    page: u32,
    after: u32,
) -> Result<SurfaceFrameBytes, IpcError> {
    check_supported()?;
    let _ = service;
    Ok(SurfaceFrameBytes(frame_bytes(page, after)))
}

#[tauri::command]
#[specta::specta]
pub async fn browser_surface_input(
    service: State<'_, Arc<BrowserService>>,
    page: u32,
    input: SurfaceInput,
) -> Result<(), IpcError> {
    check_supported()?;
    let service = Arc::clone(&service);
    service.surface_input(page, input).map_err(ipc_error)
}

#[cfg(test)]
#[path = "surface_tests.rs"]
mod tests;
