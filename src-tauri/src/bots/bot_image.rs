//! A private PNG attached to one conversation. History and events carry only its small card.

use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::{ImageFormat, ImageReader, Limits};
use serde::{Deserialize, Serialize};
use specta::Type;
use uuid::Uuid;

use super::bot_folder::BotError;
use crate::files::file_image::FileImage;
use crate::private_file;

pub(super) const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;
const MAX_BASE64: usize = MAX_IMAGE_BYTES.div_ceil(3) * 4;
pub(super) const MIME: &str = "image/png";
const MAX_SIDE: u32 = 4096;
const DIR: &str = "images";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatImage {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// User attachments are sent only to the provider chosen when the turn was queued.
    pub provider: Option<String>,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImageUpload {
    pub name: String,
    pub data: String,
}

/// Validated once before the turn is admitted or a bot's image is published.
pub(super) struct PreparedImage {
    name: String,
    data: Vec<u8>,
    width: u32,
    height: u32,
}

impl PreparedImage {
    /// For the chat core, which keeps the picture in its own history.
    pub(super) fn into_shown(self) -> (String, lynx_core::chat::PromptImage) {
        let data = STANDARD.encode(self.data);
        let image = lynx_core::chat::PromptImage {
            mime: MIME.to_owned(),
            data,
        };
        (self.name, image)
    }

    pub(super) fn upload(upload: ImageUpload) -> Result<Self, BotError> {
        if upload.data.len() > MAX_BASE64 {
            return Err(BotError::InvalidImage);
        }
        let data = STANDARD
            .decode(upload.data)
            .map_err(|_| BotError::InvalidImage)?;
        Self::new(&upload.name, MIME, data)
    }

    pub(super) fn new(name: &str, mime: &str, data: Vec<u8>) -> Result<Self, BotError> {
        if mime != MIME || data.len() > MAX_IMAGE_BYTES || !data.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(BotError::InvalidImage);
        }
        let mut reader = ImageReader::with_format(Cursor::new(&data), ImageFormat::Png);
        let mut limits = Limits::default();
        limits.max_image_width = Some(MAX_SIDE);
        limits.max_image_height = Some(MAX_SIDE);
        limits.max_alloc = Some(80 * 1024 * 1024);
        reader.limits(limits);
        let image = reader.decode().map_err(|_| BotError::InvalidImage)?;
        let name: String = name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
            .chars()
            .filter(|ch| !ch.is_control())
            .take(120)
            .collect();
        let name = name.trim();
        let name = if name.is_empty() { "image.png" } else { name };
        Ok(Self {
            name: name.to_owned(),
            data,
            width: image.width(),
            height: image.height(),
        })
    }

    pub(super) fn save(&self, dir: &Path, provider: Option<String>) -> Result<ChatImage, BotError> {
        let id = Uuid::new_v4().simple().to_string();
        private_file::write(&path(dir, &id)?, &self.data)?;
        Ok(ChatImage {
            id,
            name: self.name.clone(),
            width: self.width,
            height: self.height,
            provider,
        })
    }
}

fn path(dir: &Path, id: &str) -> Result<PathBuf, BotError> {
    if id.len() != 32 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(BotError::ImageUnavailable);
    }
    Ok(dir.join(DIR).join(format!("{id}.png")))
}

pub(super) fn read_bytes(dir: &Path, id: &str) -> Result<Vec<u8>, BotError> {
    let path = path(dir, id)?;
    // These files are app-owned. Do not follow a substituted link into another directory.
    if !path
        .parent()
        .is_some_and(|parent| fs::symlink_metadata(parent).is_ok_and(|m| m.is_dir()))
        || !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file())
    {
        return Err(BotError::ImageUnavailable);
    }
    let mut data = Vec::new();
    fs::File::open(path)?
        .take((MAX_IMAGE_BYTES + 1) as u64)
        .read_to_end(&mut data)?;
    if data.len() > MAX_IMAGE_BYTES || !data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(BotError::InvalidImage);
    }
    Ok(data)
}

pub(super) fn read(dir: &Path, id: &str) -> Result<FileImage, BotError> {
    Ok(FileImage {
        mime: MIME.to_owned(),
        data: STANDARD.encode(read_bytes(dir, id)?),
    })
}

pub(super) fn remove(dir: &Path, id: &str) {
    if let Ok(path) = path(dir, id) {
        let _ = fs::remove_file(path);
    }
}

pub(super) fn copy(source: &Path, target: &Path, image: &ChatImage) -> Result<(), BotError> {
    private_file::write(&path(target, &image.id)?, &read_bytes(source, &image.id)?)?;
    Ok(())
}

pub struct TurnImage {
    pub data: String,
    pub provider: String,
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in crate::bots) fn png() -> Vec<u8> {
        let mut data = Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(2, 3)
            .write_to(&mut data, ImageFormat::Png)
            .unwrap();
        data.into_inner()
    }

    #[test]
    fn a_png_is_private_per_thread_and_history_only_needs_metadata() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let bytes = png();
        let prepared = PreparedImage::new("../plot.png", MIME, bytes.clone()).unwrap();
        let image = prepared.save(a.path(), Some("chatgpt".to_owned())).unwrap();
        assert_eq!(
            (image.name.as_str(), image.width, image.height),
            ("plot.png", 2, 3)
        );
        assert_eq!(
            read(a.path(), &image.id).unwrap().data,
            STANDARD.encode(&bytes)
        );
        assert!(read(b.path(), &image.id).is_err());
        assert!(read(a.path(), "../plot.png").is_err());
        copy(a.path(), b.path(), &image).unwrap();
        assert_eq!(
            read(b.path(), &image.id).unwrap().data,
            STANDARD.encode(bytes)
        );
        remove(a.path(), &image.id);
        assert!(read(a.path(), &image.id).is_err());
    }

    #[test]
    fn rejects_truncated_disguised_and_over_budget_images() {
        assert!(PreparedImage::new("bad.png", MIME, b"\x89PNG\r\n\x1a\n".to_vec()).is_err());
        assert!(PreparedImage::new("bad.svg", "image/svg+xml", png()).is_err());
        assert!(
            PreparedImage::upload(ImageUpload {
                name: "large.png".to_owned(),
                data: "A".repeat(MAX_BASE64 + 1),
            })
            .is_err()
        );
    }
}
