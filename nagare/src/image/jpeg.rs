//! JPEG
use crate::{Error, Image, Result};
use alloc::vec::Vec;

pub fn decode(_: &[u8]) -> Result<Image> {
    Err(Error::Unsupported)
}

pub fn encode(_: &Image, _: u8) -> Result<Vec<u8>> {
    Err(Error::Unsupported)
}
