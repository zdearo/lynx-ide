//! A page's picture over a network: only the rectangle that changed, as the XOR with what the
//! other side already has, deflated. Unchanged pixels become zeros, which cost almost nothing.

use std::io::{self, Read, Write};

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use serde::{Deserialize, Serialize};

use crate::frame_buffer::{MAX_HEIGHT, MAX_WIDTH};

/// The most raw pixels one patch carries, so a message never nears the frame limit.
const BAND_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone)]
pub struct Patch {
    pub rect: Rect,
    pub data: Vec<u8>,
}

/// What one side knows the other has. Both sides keep one per page.
#[derive(Debug, Default)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// BGRA, `width * height * 4` bytes.
    pub pixels: Vec<u8>,
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

fn size(width: u32, height: u32) -> io::Result<usize> {
    if width == 0 || height == 0 || width > MAX_WIDTH || height > MAX_HEIGHT {
        return Err(invalid("frame size out of range"));
    }
    Ok(width as usize * height as usize * 4)
}

/// The smallest rectangle holding every pixel that differs.
fn changed(previous: &[u8], next: &[u8], width: u32, height: u32) -> Option<Rect> {
    let stride = width as usize * 4;
    let (mut top, mut bottom, mut left, mut right) = (height, 0, width, 0);
    for y in 0..height {
        let row = y as usize * stride..(y as usize + 1) * stride;
        let (old, new) = (&previous[row.clone()], &next[row]);
        if old == new {
            continue;
        }
        let differs = |x: &u32| {
            let at = *x as usize * 4;
            old[at..at + 4] != new[at..at + 4]
        };
        top = top.min(y);
        bottom = y + 1;
        left = left.min((0..left).find(differs).unwrap_or(left));
        right = right.max((right..width).rev().find(differs).map_or(right, |x| x + 1));
    }
    (bottom > top).then(|| Rect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    })
}

impl Picture {
    /// The patches that turn this picture into `next`, and takes `next` as known. A picture of
    /// another size starts from black.
    pub fn diff(&mut self, next: &[u8], width: u32, height: u32) -> io::Result<Vec<Patch>> {
        let length = size(width, height)?;
        if next.len() != length {
            return Err(invalid("frame length does not match its size"));
        }
        if (self.width, self.height) != (width, height) {
            // The receiver starts from black too, so the first patch has to cover everything.
            *self = Picture {
                width,
                height,
                pixels: vec![0; length],
            };
            let all = Rect {
                x: 0,
                y: 0,
                width,
                height,
            };
            return self.patches(next, all);
        }
        match changed(&self.pixels, next, width, height) {
            Some(rect) => self.patches(next, rect),
            None => Ok(Vec::new()),
        }
    }

    fn patches(&mut self, next: &[u8], rect: Rect) -> io::Result<Vec<Patch>> {
        let stride = self.width as usize * 4;
        let row_bytes = rect.width as usize * 4;
        let rows_per_band = (BAND_BYTES / row_bytes).max(1) as u32;
        let mut patches = Vec::new();
        let mut y = rect.y;
        while y < rect.y + rect.height {
            let height = rows_per_band.min(rect.y + rect.height - y);
            let mut raw = Vec::with_capacity(row_bytes * height as usize);
            for row in y..y + height {
                let start = row as usize * stride + rect.x as usize * 4;
                let range = start..start + row_bytes;
                raw.extend(
                    self.pixels[range.clone()]
                        .iter()
                        .zip(&next[range.clone()])
                        .map(|(old, new)| old ^ new),
                );
                self.pixels[range.clone()].copy_from_slice(&next[range]);
            }
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
            encoder.write_all(&raw)?;
            patches.push(Patch {
                rect: Rect {
                    x: rect.x,
                    y,
                    width: rect.width,
                    height,
                },
                data: encoder.finish()?,
            });
            y += height;
        }
        Ok(patches)
    }

    /// Applies one patch of a picture `width` by `height`. Everything in it comes from the other
    /// machine, so sizes are checked before anything is allocated or written.
    pub fn apply(&mut self, width: u32, height: u32, rect: Rect, data: &[u8]) -> io::Result<()> {
        let length = size(width, height)?;
        let inside = rect.width > 0
            && rect.height > 0
            && rect
                .x
                .checked_add(rect.width)
                .is_some_and(|end| end <= width)
            && rect
                .y
                .checked_add(rect.height)
                .is_some_and(|end| end <= height);
        if !inside {
            return Err(invalid("patch outside the frame"));
        }
        if (self.width, self.height) != (width, height) {
            *self = Picture {
                width,
                height,
                pixels: vec![0; length],
            };
        }
        let row_bytes = rect.width as usize * 4;
        let expected = row_bytes * rect.height as usize;
        let mut raw = Vec::with_capacity(expected);
        ZlibDecoder::new(data)
            .take(expected as u64 + 1)
            .read_to_end(&mut raw)?;
        if raw.len() != expected {
            return Err(invalid("patch length does not match its rectangle"));
        }
        let stride = width as usize * 4;
        for (row, delta) in raw.chunks_exact(row_bytes).enumerate() {
            let start = (rect.y as usize + row) * stride + rect.x as usize * 4;
            for (pixel, delta) in self.pixels[start..start + row_bytes].iter_mut().zip(delta) {
                *pixel ^= delta;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(from: &mut Picture, to: &mut Picture, frame: &[u8], w: u32, h: u32) -> Vec<Patch> {
        let patches = from.diff(frame, w, h).unwrap();
        for patch in &patches {
            to.apply(w, h, patch.rect, &patch.data).unwrap();
        }
        patches
    }

    #[test]
    fn only_the_changed_rectangle_travels_and_the_picture_matches() {
        let (mut host, mut desktop) = (Picture::default(), Picture::default());
        let mut frame = vec![7; 64 * 32 * 4];
        send(&mut host, &mut desktop, &frame, 64, 32);
        assert_eq!(desktop.pixels, frame);

        assert!(send(&mut host, &mut desktop, &frame, 64, 32).is_empty());

        frame[(5 * 64 + 10) * 4] = 1;
        frame[(9 * 64 + 40) * 4 + 3] = 2;
        let patches = send(&mut host, &mut desktop, &frame, 64, 32);
        assert_eq!(
            patches.iter().map(|patch| patch.rect).collect::<Vec<_>>(),
            [Rect {
                x: 10,
                y: 5,
                width: 31,
                height: 5
            }]
        );
        assert_eq!(desktop.pixels, frame);

        let resized = vec![3; 16 * 16 * 4];
        send(&mut host, &mut desktop, &resized, 16, 16);
        assert_eq!(desktop.pixels, resized);
    }

    #[test]
    fn a_large_frame_is_split_into_bands() {
        let (mut host, mut desktop) = (Picture::default(), Picture::default());
        let frame = vec![9; 2048 * 1200 * 4];
        assert!(send(&mut host, &mut desktop, &frame, 2048, 1200).len() > 1);
        assert_eq!(desktop.pixels, frame);
    }

    #[test]
    fn a_patch_that_lies_about_itself_is_refused() {
        let mut picture = Picture::default();
        let rect = Rect {
            x: 0,
            y: 0,
            width: 2,
            height: 2,
        };
        let patch = Picture::default()
            .diff(&[1; 16 * 4], 4, 4)
            .unwrap()
            .remove(0);
        assert!(picture.apply(4, 4, rect, &patch.data).is_err());
        assert!(picture.apply(u32::MAX, 4, rect, &[]).is_err());
        let outside = Rect { x: 3, ..rect };
        assert!(picture.apply(4, 4, outside, &[]).is_err());
    }
}
