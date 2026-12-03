//! Hikari (光): libreria foto. Documento: la raccolta (album, modifiche non distruttive).
//! Per ora solo lo scheletro: tipo del documento, testo e strumenti MCP.
use crate::mcp::Tool;
use alloc::string::String;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Library {}

impl Library {
    /// Forma testuale del documento (per salvare e per gli agenti).
    pub fn to_text(&self) -> String {
        String::new()
    }
    pub fn from_text(_s: &str) -> Result<Library, String> {
        Ok(Library::default())
    }
}

/// Strumenti MCP di questa app.
pub fn tools() -> &'static [Tool] {
    &[]
}
