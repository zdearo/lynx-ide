//! Moods and colours of an avatar, made by the person or by an agent: checked before they are
//! stored, numbers and `#rrggbb` only.

use serde::{Deserialize, Serialize};

use crate::bots::avatar_shape::{clean_name, is_shape_id};

pub const MOOD_PROMPT: &str = include_str!("avatar_mood_prompt.md");

/// The eyes and posture a bot holds under whatever it is doing.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Mood {
    pub version: u8,
    pub id: String,
    pub name: String,
    pub arc: f64,
    pub slit: f64,
    pub open_left: f64,
    pub open_right: f64,
    pub gaze_x: f64,
    pub gaze_y: f64,
    pub tilt: f64,
    pub turn: f64,
    pub lift: f64,
    pub flat: f64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Color {
    pub version: u8,
    pub id: String,
    pub name: String,
    pub hex: String,
}

fn heading(version: u8, id: &str) -> Result<(), String> {
    if version != 1 {
        return Err("version must be 1".to_owned());
    }
    if !is_shape_id(id) {
        return Err("id must be a lowercase slug of 1 to 40 characters".to_owned());
    }
    Ok(())
}

pub fn parse_mood(json: &str) -> Result<Mood, String> {
    let mut mood: Mood = serde_json::from_str(json).map_err(|error| error.to_string())?;
    heading(mood.version, &mood.id)?;
    mood.name = clean_name(&mood.name)?;
    for (field, value, min, max) in [
        ("arc", mood.arc, 0.0, 1.0),
        ("slit", mood.slit, 0.0, 1.0),
        ("openLeft", mood.open_left, 0.0, 1.0),
        ("openRight", mood.open_right, 0.0, 1.0),
        ("gazeX", mood.gaze_x, -1.0, 1.0),
        ("gazeY", mood.gaze_y, -1.0, 1.0),
        ("tilt", mood.tilt, -20.0, 20.0),
        ("turn", mood.turn, -0.6, 0.6),
        ("lift", mood.lift, -6.0, 6.0),
        ("flat", mood.flat, -0.2, 0.3),
    ] {
        if !(min..=max).contains(&value) {
            return Err(format!("{field} must be {min} to {max}"));
        }
    }
    Ok(mood)
}

pub fn parse_color(json: &str) -> Result<Color, String> {
    let mut color: Color = serde_json::from_str(json).map_err(|error| error.to_string())?;
    heading(color.version, &color.id)?;
    color.name = clean_name(&color.name)?;
    color.hex.make_ascii_lowercase();
    let digits = color.hex.strip_prefix('#').unwrap_or_default();
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("hex must be #rrggbb".to_owned());
    }
    Ok(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) const SLEEPY: &str = r#"{"version":1,"id":"sleepy","name":"Sleepy","arc":0,"slit":0,"openLeft":0.3,"openRight":0.3,"gazeX":0,"gazeY":0.4,"tilt":6,"turn":0,"lift":0,"flat":0.05}"#;

    #[test]
    fn a_mood_and_a_colour_are_bounded_numbers_and_nothing_else() {
        assert!(parse_mood(SLEEPY).is_ok());
        for bad in [
            SLEEPY.replace(r#""tilt":6"#, r#""tilt":90"#),
            SLEEPY.replace(r#""tilt":6"#, r#""tilt":"6""#),
            SLEEPY.replace(r#""flat":0.05"#, r#""flat":0.05,"css":"x""#),
            SLEEPY.replace("Sleepy", "<i>"),
        ] {
            assert!(parse_mood(&bad).is_err(), "{bad}");
        }
        let lime = r##"{"version":1,"id":"lime","name":"Lime","hex":"#A0E020"}"##;
        assert_eq!(parse_color(lime).unwrap().hex, "#a0e020");
        for bad in ["red", "#fff", "#gggggg", "url(x)"] {
            assert!(parse_color(&lime.replace("#A0E020", bad)).is_err(), "{bad}");
        }
    }
}
