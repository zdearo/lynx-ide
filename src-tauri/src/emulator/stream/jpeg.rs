//! Splits the concatenated JPEG stream emitted by ffmpeg's `image2pipe` muxer into frames.
//! Header segments are skipped by length and entropy-coded data is scanned with byte stuffing
//! and restart markers, so an `FF D9` byte pair inside quant tables does not end a frame.

const MAX_JPEG_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy)]
enum Phase {
    Start,
    Header { pos: usize },
    Entropy { pos: usize },
}

enum ParseStep {
    Progress(Phase),
    Wait(Phase),
    Complete(usize),
    Invalid,
}

pub(super) struct JpegSplitter {
    buffer: Vec<u8>,
    phase: Phase,
}

impl JpegSplitter {
    pub(super) fn new() -> Self {
        Self {
            buffer: Vec::new(),
            phase: Phase::Start,
        }
    }

    pub(super) fn push(&mut self, chunk: &[u8]) {
        if !chunk.is_empty() {
            self.buffer.extend_from_slice(chunk);
        }
    }

    pub(super) fn next_frame(&mut self) -> Option<Vec<u8>> {
        loop {
            if self.buffer.len() > MAX_JPEG_BYTES {
                self.buffer.clear();
                self.phase = Phase::Start;
                return None;
            }
            match self.phase {
                Phase::Start => match find_soi(&self.buffer) {
                    None => {
                        if self.buffer.last() == Some(&0xFF) {
                            let keep_from = self.buffer.len() - 1;
                            self.buffer.drain(..keep_from);
                        } else {
                            self.buffer.clear();
                        }
                        return None;
                    }
                    Some(start) => {
                        if start > 0 {
                            self.buffer.drain(..start);
                        }
                        self.phase = Phase::Header { pos: 2 };
                    }
                },
                Phase::Header { pos } => {
                    if pos >= self.buffer.len() {
                        return None;
                    }
                    match parse_header(&self.buffer, pos) {
                        ParseStep::Progress(next) => self.phase = next,
                        ParseStep::Wait(next) => {
                            self.phase = next;
                            return None;
                        }
                        ParseStep::Complete(end) => return Some(self.finish_frame(end)),
                        ParseStep::Invalid => self.reset_after_invalid(),
                    }
                }
                Phase::Entropy { pos } => {
                    if pos >= self.buffer.len() {
                        return None;
                    }
                    match scan_entropy(&self.buffer, pos) {
                        ParseStep::Progress(next) => self.phase = next,
                        ParseStep::Wait(next) => {
                            self.phase = next;
                            return None;
                        }
                        ParseStep::Complete(end) => return Some(self.finish_frame(end)),
                        ParseStep::Invalid => self.reset_after_invalid(),
                    }
                }
            }
        }
    }

    fn finish_frame(&mut self, end: usize) -> Vec<u8> {
        let end = end.min(self.buffer.len());
        let frame = self.buffer[..end].to_vec();
        self.buffer.drain(..end);
        self.phase = Phase::Start;
        frame
    }

    fn reset_after_invalid(&mut self) {
        if self.buffer.len() >= 2 {
            self.buffer.drain(..2);
        } else {
            self.buffer.clear();
        }
        self.phase = Phase::Start;
    }
}

pub(super) fn dimensions(frame: &[u8]) -> Option<(u32, u32)> {
    if frame.len() < 4 || frame[0] != 0xFF || frame[1] != 0xD8 {
        return None;
    }
    let mut pos = 2usize;
    while pos < frame.len() {
        if frame[pos] != 0xFF {
            return None;
        }
        let mut marker_index = pos + 1;
        while marker_index < frame.len() && frame[marker_index] == 0xFF {
            marker_index += 1;
        }
        if marker_index >= frame.len() {
            return None;
        }
        let marker = frame[marker_index];
        let segment_start = marker_index + 1;
        match marker {
            0xD9 | 0xDA => return None,
            0xD0..=0xD7 | 0x01 | 0xD8 => {
                pos = segment_start;
                continue;
            }
            _ => {}
        }
        if segment_start + 2 > frame.len() {
            return None;
        }
        let length = usize::from(u16::from_be_bytes([
            frame[segment_start],
            frame[segment_start + 1],
        ]));
        if length < 2 {
            return None;
        }
        let segment_end = segment_start.checked_add(length)?;
        if segment_end > frame.len() {
            return None;
        }
        if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            if segment_start + 7 > frame.len() {
                return None;
            }
            let height = u32::from(u16::from_be_bytes([
                frame[segment_start + 3],
                frame[segment_start + 4],
            ]));
            let width = u32::from(u16::from_be_bytes([
                frame[segment_start + 5],
                frame[segment_start + 6],
            ]));
            if width > 0 && height > 0 {
                return Some((width, height));
            }
            return None;
        }
        pos = segment_end;
    }
    None
}

fn find_soi(buffer: &[u8]) -> Option<usize> {
    if buffer.len() < 2 {
        return None;
    }
    for index in 0..buffer.len() - 1 {
        if buffer[index] == 0xFF && buffer[index + 1] == 0xD8 {
            return Some(index);
        }
    }
    None
}

fn parse_header(buffer: &[u8], start: usize) -> ParseStep {
    let mut pos = start;
    loop {
        if pos >= buffer.len() {
            return ParseStep::Wait(Phase::Header { pos });
        }
        if buffer[pos] != 0xFF {
            return ParseStep::Invalid;
        }
        if pos + 1 >= buffer.len() {
            return ParseStep::Wait(Phase::Header { pos });
        }
        if buffer[pos + 1] == 0xFF {
            pos += 1;
            continue;
        }
        let marker = buffer[pos + 1];
        let marker_pos = pos;
        let after_marker = pos + 2;
        match marker {
            0xD9 => return ParseStep::Complete(after_marker),
            0xD8 => return ParseStep::Invalid,
            0x01 => {
                pos = after_marker;
                continue;
            }
            0xD0..=0xD7 => {
                pos = after_marker;
                continue;
            }
            _ => {}
        }
        if after_marker + 2 > buffer.len() {
            return ParseStep::Wait(Phase::Header { pos: marker_pos });
        }
        let segment_length = usize::from(u16::from_be_bytes([
            buffer[after_marker],
            buffer[after_marker + 1],
        ]));
        if segment_length < 2 {
            return ParseStep::Invalid;
        }
        let Some(segment_end) = after_marker.checked_add(segment_length) else {
            return ParseStep::Invalid;
        };
        if segment_end > buffer.len() {
            return ParseStep::Wait(Phase::Header { pos: marker_pos });
        }
        if marker == 0xDA {
            return ParseStep::Progress(Phase::Entropy { pos: segment_end });
        }
        pos = segment_end;
    }
}

fn scan_entropy(buffer: &[u8], start: usize) -> ParseStep {
    let mut pos = start;
    loop {
        while pos < buffer.len() && buffer[pos] != 0xFF {
            pos += 1;
        }
        if pos >= buffer.len() {
            return ParseStep::Wait(Phase::Entropy { pos });
        }
        if pos + 1 >= buffer.len() {
            return ParseStep::Wait(Phase::Entropy { pos });
        }
        let following = buffer[pos + 1];
        match following {
            0x00 => pos += 2,
            0xFF => pos += 1,
            0xD0..=0xD7 => pos += 2,
            0xD9 => return ParseStep::Complete(pos + 2),
            _ => return ParseStep::Progress(Phase::Header { pos }),
        }
    }
}
