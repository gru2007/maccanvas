use std::{borrow::Cow, cell::RefCell};

use arboard::{Clipboard, ImageData};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::error::{Error, Result};

use super::{Content, MAX_TEXT, picture};

thread_local! {
    static CLIPBOARD: RefCell<Option<Clipboard>> = const { RefCell::new(None) };
    static REVISION: RefCell<(Option<[u8; 32]>, u32)> = const { RefCell::new((None, 0)) };
}

fn clipboard<T>(
    operation: impl FnOnce(&mut Clipboard) -> std::result::Result<T, arboard::Error>,
) -> Result<T> {
    CLIPBOARD.with_borrow_mut(|current| {
        if current.is_none() {
            *current = Some(Clipboard::new().map_err(unavailable)?);
        }
        operation(current.as_mut().expect("clipboard initialized")).map_err(unavailable)
    })
}

fn unavailable(error: arboard::Error) -> Error {
    Error::Clipboard(format!("Local clipboard is unavailable: {error}"))
}

enum Snapshot {
    Empty,
    Text(Zeroizing<String>),
    Image {
        width: usize,
        height: usize,
        data: Zeroizing<Vec<u8>>,
    },
}

impl Snapshot {
    fn read() -> Result<Self> {
        clipboard(|clipboard| {
            match clipboard.get_text() {
                Ok(text) => return Ok(Self::Text(Zeroizing::new(text))),
                Err(arboard::Error::ContentNotAvailable) => (),
                Err(error) => return Err(error),
            }
            match clipboard.get_image() {
                Ok(image) => Ok(Self::Image {
                    width: image.width,
                    height: image.height,
                    data: Zeroizing::new(image.bytes.into_owned()),
                }),
                Err(arboard::Error::ContentNotAvailable) => Ok(Self::Empty),
                Err(error) => Err(error),
            }
        })
    }

    fn revision(&self) -> u32 {
        // X11 and Wayland have no shared change counter. Compare supported
        // formats in memory and keep a counter compatible with the session API.
        let mut digest = Sha256::new();
        match self {
            Self::Empty => digest.update([0]),
            Self::Text(text) => {
                digest.update([1]);
                digest.update(text.as_bytes());
            }
            Self::Image {
                width,
                height,
                data,
            } => {
                digest.update([2]);
                digest.update(width.to_le_bytes());
                digest.update(height.to_le_bytes());
                digest.update(data.as_slice());
            }
        }
        let fingerprint = Some(digest.finalize().into());
        REVISION.with_borrow_mut(|(last, revision)| {
            if *last != fingerprint {
                *last = fingerprint;
                *revision = revision.wrapping_add(1);
            }
            *revision
        })
    }
}

pub fn revision() -> Result<u32> {
    Ok(Snapshot::read()?.revision())
}

pub fn read_snapshot(_: isize) -> Result<Option<(u32, Zeroizing<String>)>> {
    let snapshot = Snapshot::read()?;
    let revision = snapshot.revision();
    match snapshot {
        Snapshot::Text(text) if text.len() <= MAX_TEXT => Ok(Some((revision, text))),
        Snapshot::Text(_) => Err(Error::Clipboard("Plain text exceeds 1 MiB".into())),
        _ => Ok(None),
    }
}

pub fn write(_: isize, text: &str) -> Result<()> {
    clipboard(|clipboard| clipboard.set_text(text))
}

#[derive(Default)]
pub struct Watcher {
    sent: Option<u32>,
    remote: Option<u32>,
}

impl Watcher {
    pub fn changed_content(&self, _: isize, _: bool) -> Result<Option<(u32, Content)>> {
        let snapshot = Snapshot::read()?;
        let revision = snapshot.revision();
        if self.remote == Some(revision) || self.sent == Some(revision) {
            return Ok(None);
        }
        let content = match snapshot {
            Snapshot::Text(text) => Content::text(text),
            Snapshot::Image {
                width,
                height,
                data,
            } => {
                let dimensions = u32::try_from(width).ok().zip(u32::try_from(height).ok());
                let png = dimensions
                    .and_then(|(width, height)| {
                        picture::pixels(width, height)?;
                        picture::encode_rgba(width, height, &data)
                    })
                    .ok_or_else(|| {
                        Error::Clipboard("The clipboard image exceeds the sharing limits".into())
                    })?;
                Content {
                    png: Some(png),
                    ..Content::default()
                }
            }
            Snapshot::Empty => {
                return Err(Error::Clipboard(
                    "The local clipboard has no supported text or image".into(),
                ));
            }
        };
        content.validate()?;
        Ok(Some((revision, content)))
    }

    pub fn paste(&self, owner: isize) -> Result<Option<(u32, Zeroizing<String>)>> {
        let (revision, text) = read_snapshot(owner)?
            .ok_or_else(|| Error::Clipboard("The local clipboard has no plain text".into()))?;
        Ok(
            (self.remote != Some(revision) && self.sent != Some(revision))
                .then_some((revision, text)),
        )
    }

    pub fn sent(&mut self, sequence: u32) {
        self.sent = Some(sequence);
    }

    pub fn receive(&mut self, owner: isize, text: &str) -> Result<()> {
        self.receive_content(owner, &Content::text(Zeroizing::new(text.to_owned())))
    }

    pub fn receive_content(&mut self, _: isize, content: &Content) -> Result<()> {
        content.validate()?;
        if let Some(text) = &content.text {
            clipboard(|clipboard| clipboard.set_text(text.as_str()))?;
        } else if let Some(png) = &content.png {
            let rgba = picture::decode(png, image::ImageFormat::Png)
                .ok_or_else(|| {
                    Error::Clipboard("The Mac clipboard image could not be decoded".into())
                })?
                .into_rgba8();
            let (width, height) = rgba.dimensions();
            let data = Zeroizing::new(rgba.into_raw());
            clipboard(|clipboard| {
                clipboard.set_image(ImageData {
                    width: width as usize,
                    height: height as usize,
                    bytes: Cow::Borrowed(&data),
                })
            })?;
        } else {
            return Err(Error::Clipboard(
                "The Mac clipboard has no supported text or image".into(),
            ));
        }
        self.remote = Some(revision()?);
        Ok(())
    }
}
