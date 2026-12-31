//! The geometry rules of open-bot-avatar's `validateAvatar` (0.5.2, MIT), so a shape saved from
//! the command line is checked like one saved from the screen. Text is read into numbers and
//! written back from them: nothing of the input reaches markup.

use std::f64::consts::PI;

const MAX_PATH: usize = 6000;
const MAX_SEGMENTS: usize = 400;
const MAX_SUBPATHS: usize = 16;
const FLATNESS: f64 = 0.02;
const EYE_W: f64 = 4.0;
const EYE_H: f64 = 11.0;
const EYE_MARGIN: f64 = 1.2;

type Point = (f64, f64);
/// A command in absolute form: its letter and its numbers, the end point last.
type Segment = (char, Vec<f64>);

#[derive(Debug, Clone, Copy)]
pub struct Eyes {
    pub x: f64,
    pub y: f64,
    pub spacing: f64,
    pub scale: f64,
}

/// The path rewritten from its numbers, when the body and the eyes follow the rules.
pub fn check(path: &str, eyes: Eyes) -> Result<String, String> {
    let segments = parse(path)?;
    let normalized = serialize(&segments);
    let polygons = flatten(&parse(&normalized)?);
    if !(0.6..=1.8).contains(&eyes.scale) {
        return Err("eyes.scale must be 0.6 to 1.8".to_owned());
    }
    if !(EYE_W * eyes.scale * 1.75..=40.0).contains(&eyes.spacing) {
        return Err("eyes.spacing must be from 7 × scale to 40".to_owned());
    }
    if polygons.is_empty() {
        return Err("body.path draws no area".to_owned());
    }
    let (mut min, mut max) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
    for &(x, y) in polygons.iter().flatten() {
        min = (min.0.min(x), min.1.min(y));
        max = (max.0.max(x), max.1.max(y));
    }
    if min.0 < 6.0 || min.1 < 6.0 || max.0 > 94.0 || max.1 > 94.0 {
        return Err("body.path leaves the safe area; keep geometry within 8..92".to_owned());
    }
    let (width, height) = (max.0 - min.0, max.1 - min.1);
    if width.max(height) < 40.0 || width.min(height) < 14.0 {
        return Err("the body is too small: at least 40 units long and 14 short".to_owned());
    }
    if area(&polygons, min, max) < 600 {
        return Err("the body fill must be at least 600 units²".to_owned());
    }
    for center in [eyes.x - eyes.spacing / 2.0, eyes.x + eyes.spacing / 2.0] {
        if eye_outline(center, eyes)
            .into_iter()
            .any(|point| winding(&polygons, point) == 0)
        {
            return Err("the eyes must sit inside the body, not in a hole".to_owned());
        }
    }
    Ok(normalized)
}

fn numbers_of(command: char) -> Option<usize> {
    Some(match command.to_ascii_uppercase() {
        'M' | 'L' | 'T' => 2,
        'H' | 'V' => 1,
        'C' => 6,
        'S' | 'Q' => 4,
        'A' => 7,
        'Z' => 0,
        _ => return None,
    })
}

enum Token {
    Command(char),
    Number(f64),
}

fn tokenize(path: &str) -> Result<Vec<Token>, String> {
    let bytes = path.as_bytes();
    let digits = |mut at: usize| {
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        at
    };
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let byte = bytes[at];
        if byte.is_ascii_whitespace() || byte == b',' {
            at += 1;
        } else if numbers_of(byte as char).is_some() {
            tokens.push(Token::Command(byte as char));
            at += 1;
        } else {
            let start = at;
            if matches!(byte, b'+' | b'-') {
                at += 1;
            }
            let whole = digits(at);
            let mut end = whole;
            if bytes.get(end) == Some(&b'.') {
                end = digits(end + 1);
            }
            let has_digit = bytes[at..end].iter().any(u8::is_ascii_digit);
            if !has_digit {
                return Err("body.path may only use M L H V C S Q T A Z and numbers".to_owned());
            }
            if matches!(bytes.get(end), Some(b'e' | b'E')) {
                let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
                let exponent = digits(end + 1 + sign);
                if exponent > end + 1 + sign {
                    end = exponent;
                }
            }
            at = end;
            let number = path[start..at]
                .parse::<f64>()
                .ok()
                .filter(|number| number.is_finite())
                .ok_or("body.path holds a bad number")?;
            tokens.push(Token::Number(number));
        }
    }
    Ok(tokens)
}

fn parse(path: &str) -> Result<Vec<Segment>, String> {
    if path.trim().is_empty() || path.len() > MAX_PATH {
        return Err(format!("body.path needs 1 to {MAX_PATH} characters"));
    }
    let tokens = tokenize(path)?;
    let mut out: Vec<Segment> = Vec::new();
    let (mut at, mut start) = ((0.0, 0.0), (0.0, 0.0));
    // The last control point of a cubic and of a quadratic, for S and T.
    let (mut cubic, mut quadratic): (Option<Point>, Option<Point>) = (None, None);
    let (mut command, mut open, mut subpaths, mut index) = (None::<char>, false, 0, 0);
    while index < tokens.len() {
        if let Token::Command(next) = tokens[index] {
            command = Some(next);
            index += 1;
            if next.eq_ignore_ascii_case(&'z') {
                if !open {
                    return Err("Z without an open subpath".to_owned());
                }
                out.push(('Z', Vec::new()));
                (at, cubic, quadratic, open) = (start, None, None, false);
                continue;
            }
        }
        let current = command
            .filter(|command| !command.eq_ignore_ascii_case(&'z'))
            .ok_or("body.path must start with M and hold no numbers after Z")?;
        let upper = current.to_ascii_uppercase();
        if out.is_empty() && upper != 'M' {
            return Err("body.path must start with M".to_owned());
        }
        let count = numbers_of(upper).unwrap_or_default();
        let mut values = Vec::with_capacity(count);
        for offset in 0..count {
            match tokens.get(index + offset) {
                Some(Token::Number(number)) => values.push(*number),
                _ => return Err(format!("command {current} expects {count} numbers")),
            }
        }
        index += count;
        let origin = if current == upper { (0.0, 0.0) } else { at };
        let pair = |i: usize| (values[i] + origin.0, values[i + 1] + origin.1);
        let mirror = |last: Option<Point>| {
            last.map_or(at, |last| (2.0 * at.0 - last.0, 2.0 * at.1 - last.1))
        };
        let (mut next_cubic, mut next_quadratic) = (None, None);
        match upper {
            'M' => {
                if open {
                    out.push(('Z', Vec::new()));
                }
                at = pair(0);
                start = at;
                out.push(('M', vec![at.0, at.1]));
                subpaths += 1;
                open = true;
                command = Some(if current == upper { 'L' } else { 'l' });
            }
            'L' | 'H' | 'V' => {
                at = match upper {
                    'L' => pair(0),
                    'H' => (values[0] + origin.0, at.1),
                    _ => (at.0, values[0] + origin.1),
                };
                out.push(('L', vec![at.0, at.1]));
            }
            'C' | 'S' => {
                let (first, second, end) = if upper == 'C' {
                    (pair(0), pair(2), pair(4))
                } else {
                    (mirror(cubic), pair(0), pair(2))
                };
                out.push((
                    'C',
                    vec![first.0, first.1, second.0, second.1, end.0, end.1],
                ));
                (next_cubic, at) = (Some(second), end);
            }
            'Q' | 'T' => {
                let (control, end) = if upper == 'Q' {
                    (pair(0), pair(2))
                } else {
                    (mirror(quadratic), pair(0))
                };
                out.push(('Q', vec![control.0, control.1, end.0, end.1]));
                (next_quadratic, at) = (Some(control), end);
            }
            _ => {
                let flag = |value: f64| value == 0.0 || value == 1.0;
                if values[0] < 0.0 || values[1] < 0.0 || !flag(values[3]) || !flag(values[4]) {
                    return Err("an arc needs positive radii and flags of 0 or 1".to_owned());
                }
                at = pair(5);
                let mut numbers = values[..5].to_vec();
                numbers.extend([at.0, at.1]);
                out.push(('A', numbers));
            }
        }
        (cubic, quadratic) = (next_cubic, next_quadratic);
        if out.len() > MAX_SEGMENTS {
            return Err(format!("body.path has more than {MAX_SEGMENTS} segments"));
        }
    }
    if open {
        out.push(('Z', Vec::new()));
    }
    if subpaths > MAX_SUBPATHS {
        return Err(format!("body.path has more than {MAX_SUBPATHS} subpaths"));
    }
    let far = out.iter().any(|(kind, numbers)| {
        // An arc's rotation and flags are not coordinates.
        numbers
            .iter()
            .enumerate()
            .filter(|(i, _)| *kind != 'A' || !(2..5).contains(i))
            .any(|(_, value)| !(-20.0..=120.0).contains(value))
    });
    if far {
        return Err("body.path has coordinates far outside the 0..100 box".to_owned());
    }
    Ok(out)
}

fn serialize(segments: &[Segment]) -> String {
    let mut out = String::new();
    for (kind, numbers) in segments {
        out.push(*kind);
        let text = numbers
            .iter()
            .map(|number| ((number * 100.0 + 0.5).floor() / 100.0 + 0.0).to_string())
            .collect::<Vec<_>>();
        out.push_str(&text.join(" "));
    }
    out
}

fn flatten(segments: &[Segment]) -> Vec<Vec<Point>> {
    let mut polygons = Vec::new();
    let mut polygon: Vec<Point> = Vec::new();
    let mut at = (0.0, 0.0);
    let chords = |size: f64| (size / FLATNESS).sqrt().ceil().clamp(2.0, 128.0) as u32;
    for (kind, n) in segments {
        match kind {
            'M' => {
                polygons.push(std::mem::take(&mut polygon));
                at = (n[0], n[1]);
                polygon.push(at);
            }
            'L' => {
                at = (n[0], n[1]);
                polygon.push(at);
            }
            'C' => {
                let bend = (at.0 - 2.0 * n[0] + n[2])
                    .hypot(at.1 - 2.0 * n[1] + n[3])
                    .max((n[0] - 2.0 * n[2] + n[4]).hypot(n[1] - 2.0 * n[3] + n[5]));
                let steps = chords(0.75 * bend);
                for k in 1..=steps {
                    let t = f64::from(k) / f64::from(steps);
                    let u = 1.0 - t;
                    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    polygon.push((
                        a * at.0 + b * n[0] + c * n[2] + d * n[4],
                        a * at.1 + b * n[1] + c * n[3] + d * n[5],
                    ));
                }
                at = (n[4], n[5]);
            }
            'Q' => {
                let steps =
                    chords(0.25 * (at.0 - 2.0 * n[0] + n[2]).hypot(at.1 - 2.0 * n[1] + n[3]));
                for k in 1..=steps {
                    let t = f64::from(k) / f64::from(steps);
                    let u = 1.0 - t;
                    polygon.push((
                        u * u * at.0 + 2.0 * u * t * n[0] + t * t * n[2],
                        u * u * at.1 + 2.0 * u * t * n[1] + t * t * n[3],
                    ));
                }
                at = (n[2], n[3]);
            }
            'A' => {
                arc(at, n, &mut polygon);
                at = (n[5], n[6]);
            }
            _ => {
                if let Some(&first) = polygon.first() {
                    at = first;
                }
                polygons.push(std::mem::take(&mut polygon));
            }
        }
    }
    polygons.push(polygon);
    polygons.retain(|polygon| polygon.len() >= 3);
    polygons
}

/// Endpoint arc to sampled points (SVG implementation notes, F.6.5).
fn arc(from: Point, n: &[f64], out: &mut Vec<Point>) {
    let (mut rx, mut ry, x, y) = (n[0], n[1], n[5], n[6]);
    if rx == 0.0 || ry == 0.0 || from == (x, y) {
        out.push((x, y));
        return;
    }
    let (sin, cos) = (n[2] * PI / 180.0).sin_cos();
    let (dx, dy) = ((from.0 - x) / 2.0, (from.1 - y) / 2.0);
    let (xp, yp) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    let lambda = xp * xp / (rx * rx) + yp * yp / (ry * ry);
    if lambda > 1.0 {
        rx *= lambda.sqrt();
        ry *= lambda.sqrt();
    }
    let num = rx * rx * ry * ry - rx * rx * yp * yp - ry * ry * xp * xp;
    let den = rx * rx * yp * yp + ry * ry * xp * xp;
    let sign = if n[3] == n[4] { -1.0 } else { 1.0 };
    let coef = sign * (num / den).max(0.0).sqrt();
    let (cxp, cyp) = (coef * rx * yp / ry, -coef * ry * xp / rx);
    let cx = cos * cxp - sin * cyp + (from.0 + x) / 2.0;
    let cy = sin * cxp + cos * cyp + (from.1 + y) / 2.0;
    let angle = |u: Point, v: Point| (u.0 * v.1 - u.1 * v.0).atan2(u.0 * v.0 + u.1 * v.1);
    let first = ((xp - cxp) / rx, (yp - cyp) / ry);
    let start = angle((1.0, 0.0), first);
    let mut turn = angle(first, ((-xp - cxp) / rx, (-yp - cyp) / ry));
    if n[4] == 0.0 && turn > 0.0 {
        turn -= 2.0 * PI;
    } else if n[4] == 1.0 && turn < 0.0 {
        turn += 2.0 * PI;
    }
    let step = 2.0 * (1.0 - FLATNESS / rx.max(ry)).max(-1.0).acos();
    let steps = (turn.abs() / step).ceil().clamp(4.0, 256.0) as u32;
    for k in 1..=steps {
        let t = start + turn * f64::from(k) / f64::from(steps);
        let (ex, ey) = (rx * t.cos(), ry * t.sin());
        out.push((cos * ex - sin * ey + cx, sin * ex + cos * ey + cy));
    }
}

/// Where the edges cross the row at `y`, with the direction of each.
fn crossings(polygons: &[Vec<Point>], y: f64) -> Vec<(f64, i32)> {
    let mut hits = Vec::new();
    for polygon in polygons {
        let mut j = polygon.len() - 1;
        for i in 0..polygon.len() {
            let ((xj, yj), (xi, yi)) = (polygon[j], polygon[i]);
            let direction = if yj <= y && yi > y {
                1
            } else if yi <= y && yj > y {
                -1
            } else {
                0
            };
            if direction != 0 {
                hits.push((xj + (y - yj) * (xi - xj) / (yi - yj), direction));
            }
            j = i;
        }
    }
    hits
}

/// Nonzero winding number, the SVG default fill rule.
fn winding(polygons: &[Vec<Point>], (x, y): Point) -> i32 {
    crossings(polygons, y)
        .iter()
        .filter(|hit| hit.0 > x)
        .map(|hit| hit.1)
        .sum()
}

/// Filled area on a 1-unit grid.
fn area(polygons: &[Vec<Point>], min: Point, max: Point) -> usize {
    let mut filled = 0;
    let mut y = min.1.floor() + 0.5;
    while y < max.1 {
        let hits = crossings(polygons, y);
        let mut x = min.0.floor() + 0.5;
        while x < max.0 {
            let inside: i32 = hits.iter().filter(|hit| hit.0 < x).map(|hit| hit.1).sum();
            filled += usize::from(inside != 0);
            x += 1.0;
        }
        y += 1.0;
    }
    filled
}

/// Points on the outline of an eye pill grown by the margin, and its center.
fn eye_outline(cx: f64, eyes: Eyes) -> Vec<Point> {
    let cy = eyes.y;
    let half_width = EYE_W * eyes.scale / 2.0 + EYE_MARGIN;
    let straight = EYE_H * eyes.scale / 2.0 + EYE_MARGIN - half_width;
    let mut points = (0..16)
        .map(|k| {
            let (sin, cos) = (f64::from(k) / 16.0 * PI * 2.0).sin_cos();
            let side = if sin.abs() < 1e-9 { 0.0 } else { sin.signum() };
            (
                cx + cos * half_width,
                cy + sin * half_width + side * straight.max(0.0),
            )
        })
        .collect::<Vec<_>>();
    for f in [-0.5, 0.0, 0.5] {
        points.push((cx - half_width, cy + f * straight));
        points.push((cx + half_width, cy + f * straight));
    }
    points.push((cx, cy));
    points
}
