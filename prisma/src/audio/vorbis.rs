//! Ogg Vorbis (in scrittura).
use super::{Meta, Tags};
use crate::{Error, Pcm, Result};

pub fn decode(_b: &[u8]) -> Result<Pcm> {
    Err(Error::Unsupported)
}
pub fn meta(_b: &[u8]) -> Result<Meta> {
    Err(Error::Unsupported)
}
pub fn tags(_b: &[u8]) -> Tags {
    Tags::default()
}
