//! Austausch mit anderen CAD-Programmen über STEP, IGES und BREP: echte Flächen statt Dreiecke.

mod brep;
mod build;
pub(crate) mod curve;
mod iges;
mod parse;
mod read;
mod skin;
mod write;

pub use brep::{fcstd, read as brep};
pub use iges::read as iges;
pub use read::{Piece, read};
pub use write::write;
