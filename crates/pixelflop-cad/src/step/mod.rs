//! Austausch mit anderen CAD-Programmen über STEP: echte Flächen statt Dreiecke.

pub(crate) mod curve;
mod parse;
mod read;
mod skin;
mod write;

pub use read::{Piece, read};
pub use write::write;
