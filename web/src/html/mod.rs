//! HTML: tokenizer e costruzione dell'albero secondo lo standard WHATWG (§13.2).

pub mod entities;
pub mod tokenizer;
pub mod tree;

pub(crate) use tree::read;
pub use tree::{parse, parse_live, parse_with_errors, parse_within};
