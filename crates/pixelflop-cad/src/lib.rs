//! 3D-Kern von PixelFlop: Skizzen mit Bedingungen, Volumenkörper, Verlauf und Austausch mit dem 3D-Druck.
//!
//! Maße in Millimetern und Grad, z zeigt nach oben.

pub mod area;
pub mod asm;
pub mod blend;
pub mod brick;
pub mod cage;
pub mod cam;
pub mod clay;
pub mod draw;
pub mod ecad;
pub mod error;
pub mod expr;
pub mod extra;
pub mod faces;
pub mod gcode;
pub mod gears;
pub mod joints;
pub mod inspect;
pub mod cloud;
pub mod house;
pub mod io;
pub mod laser;
pub mod make;
pub mod math;
pub mod fem;
pub mod frame;
pub mod metal;
pub mod model;
pub mod nest;
pub mod offset;
pub mod outline;
pub mod parts;
pub mod patch;
pub mod print;
pub mod refs;
pub mod scan;
pub mod region;
pub mod robot;
pub mod route;
pub mod sheet;
pub mod sizes;
pub mod sketch;
pub mod skin;
pub mod solid;
pub mod solve;
pub mod step;
pub mod surface;
pub mod trace;
pub mod view;
pub mod works;

pub use error::Error;
