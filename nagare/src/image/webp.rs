use crate::{Error, Image, Result};
pub fn decode(_: &[u8]) -> Result<Image> { Err(Error::Unsupported) }
