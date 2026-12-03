//! Kanade (奏): composizione musicale. Documento: il brano (tracce, note, strumenti).
//! Per ora solo lo scheletro: tipo del documento, testo e strumenti MCP.
use crate::mcp::Tool;
use alloc::string::String;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Song {}

impl Song {
    /// Forma testuale del documento (per salvare e per gli agenti).
    pub fn to_text(&self) -> String {
        String::new()
    }
    pub fn from_text(_s: &str) -> Result<Song, String> {
        Ok(Song::default())
    }
}

/// Strumenti MCP di questa app.
pub fn tools() -> &'static [Tool] {
    &[]
}
