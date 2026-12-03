//! Utsushi (映): montaggio video. Documento: il progetto (clip, tracce, transizioni).
//! Per ora solo lo scheletro: tipo del documento, testo e strumenti MCP.
use crate::mcp::Tool;
use alloc::string::String;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Project {}

impl Project {
    /// Forma testuale del documento (per salvare e per gli agenti).
    pub fn to_text(&self) -> String {
        String::new()
    }
    pub fn from_text(_s: &str) -> Result<Project, String> {
        Ok(Project::default())
    }
}

/// Strumenti MCP di questa app.
pub fn tools() -> &'static [Tool] {
    &[]
}
