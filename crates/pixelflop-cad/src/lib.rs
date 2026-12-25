//! 3D-Kern von PixelFlop: Skizzen mit Bedingungen, Volumenkörper, Verlauf und Austausch mit dem 3D-Druck.
//!
//! Maße in Millimetern und Grad, z zeigt nach oben.

pub mod blend;
pub mod draw;
pub mod error;
pub mod expr;
pub mod inspect;
pub mod io;
pub mod make;
pub mod math;
pub mod model;
pub mod offset;
pub mod parts;
pub mod refs;
pub mod region;
pub mod sketch;
pub mod solid;
pub mod solve;
pub mod view;

pub use error::Error;
