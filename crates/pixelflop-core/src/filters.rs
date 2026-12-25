//! Filter. Jeder Filter beschreibt seine Regler selbst; die Oberfläche baut daraus den Dialog.

use crate::blend::lum;
use crate::buffer::{Mask, PixelBuf, Tint, lumaf};
use rayon::prelude::*;

pub(crate) type Px = [f32; 4];

pub struct Param {
    pub de: &'static str,
    pub en: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: &'static str,
}
const fn p(de: &'static str, en: &'static str, min: f32, max: f32, default: f32, unit: &'static str) -> Param {
    Param { de, en, min, max, default, unit }
}

pub struct FilterDef {
    pub id: &'static str,
    pub de: &'static str,
    pub en: &'static str,
    pub group: Group,
    pub params: &'static [Param],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    Blur,
    Sharpen,
    Noise,
    Distort,
    Pixelate,
    Stylize,
    Render,
    Artistic,
    Strokes,
    Sketch,
    Texture,
    Video,
    Other,
}
impl Group {
    pub const ALL: [Group; 13] = [
        Group::Blur,
        Group::Sharpen,
        Group::Noise,
        Group::Distort,
        Group::Pixelate,
        Group::Stylize,
        Group::Render,
        Group::Artistic,
        Group::Strokes,
        Group::Sketch,
        Group::Texture,
        Group::Video,
        Group::Other,
    ];
    pub fn name(self, de: bool) -> &'static str {
        let (d, e) = match self {
            Group::Blur => ("Weichzeichnungsfilter", "Blur"),
            Group::Sharpen => ("Scharfzeichnungsfilter", "Sharpen"),
            Group::Noise => ("Rauschfilter", "Noise"),
            Group::Distort => ("Verzerrungsfilter", "Distort"),
            Group::Pixelate => ("Vergröberungsfilter", "Pixelate"),
            Group::Stylize => ("Stilisierungsfilter", "Stylize"),
            Group::Render => ("Renderfilter", "Render"),
            Group::Artistic => ("Kunstfilter", "Artistic"),
            Group::Strokes => ("Malfilter", "Brush Strokes"),
            Group::Sketch => ("Zeichenfilter", "Sketch"),
            Group::Texture => ("Strukturierungsfilter", "Texture"),
            Group::Video => ("Videofilter", "Video"),
            Group::Other => ("Sonstige Filter", "Other"),
        };
        if de { d } else { e }
    }
}

macro_rules! filters {
    ($($id:literal, $de:literal, $en:literal, $g:ident, [$($par:expr),*];)*) => {
        pub static FILTERS: &[FilterDef] = &[$(FilterDef { id: $id, de: $de, en: $en, group: Group::$g, params: &[$($par),*] }),*];
    };
}

filters! {
    "gaussian", "Gaußscher Weichzeichner", "Gaussian Blur", Blur, [p("Radius", "Radius", 0.1, 250.0, 5.0, "px")];
    "box", "Feld weichzeichnen", "Box Blur", Blur, [p("Radius", "Radius", 1.0, 200.0, 8.0, "px")];
    "motion", "Bewegungsunschärfe", "Motion Blur", Blur, [p("Winkel", "Angle", -180.0, 180.0, 0.0, "°"), p("Abstand", "Distance", 1.0, 300.0, 24.0, "px")];
    "spin", "Radialer Weichzeichner: Drehen", "Radial Blur: Spin", Blur, [p("Stärke", "Amount", 1.0, 90.0, 10.0, "°"), p("Mitte X", "Center X", 0.0, 100.0, 50.0, "%"), p("Mitte Y", "Center Y", 0.0, 100.0, 50.0, "%")];
    "zoomblur", "Radialer Weichzeichner: Zoomen", "Radial Blur: Zoom", Blur, [p("Stärke", "Amount", 1.0, 100.0, 20.0, "%"), p("Mitte X", "Center X", 0.0, 100.0, 50.0, "%"), p("Mitte Y", "Center Y", 0.0, 100.0, 50.0, "%")];
    "surface", "Matter machen", "Surface Blur", Blur, [p("Radius", "Radius", 1.0, 40.0, 8.0, "px"), p("Schwellenwert", "Threshold", 2.0, 255.0, 25.0, "")];
    "lens", "Tiefenschärfe abmildern", "Lens Blur", Blur, [p("Radius", "Radius", 1.0, 30.0, 8.0, "px"), p("Spitzlichter", "Highlights", 0.0, 100.0, 30.0, "%")];
    "tiltshift", "Tilt-Shift", "Tilt-Shift", Blur, [p("Weichzeichnen", "Blur", 1.0, 100.0, 15.0, "px"), p("Position", "Position", 0.0, 100.0, 50.0, "%"), p("Schärfebereich", "Focus Area", 0.0, 100.0, 15.0, "%"), p("Übergang", "Transition", 1.0, 100.0, 25.0, "%"), p("Winkel", "Angle", -90.0, 90.0, 0.0, "°")];
    "iris", "Iris-Weichzeichnung", "Iris Blur", Blur, [p("Weichzeichnen", "Blur", 1.0, 100.0, 15.0, "px"), p("Mitte X", "Center X", 0.0, 100.0, 50.0, "%"), p("Mitte Y", "Center Y", 0.0, 100.0, 50.0, "%"), p("Größe", "Size", 1.0, 100.0, 35.0, "%"), p("Übergang", "Transition", 1.0, 100.0, 40.0, "%")];
    "average", "Durchschnitt", "Average", Blur, [];
    "blur", "Weichzeichnen", "Blur", Blur, [];
    "blurmore", "Stark weichzeichnen", "Blur More", Blur, [];
    "smartblur", "Selektiver Weichzeichner", "Smart Blur", Blur, [p("Radius", "Radius", 1.0, 40.0, 4.0, "px"), p("Schwellenwert", "Threshold", 2.0, 255.0, 30.0, "")];
    "shapeblur", "Form weichzeichnen", "Shape Blur", Blur, [p("Radius", "Radius", 1.0, 60.0, 12.0, "px"), p("Ecken", "Sides", 3.0, 12.0, 6.0, "")];
    "fieldblur", "Feld-Weichzeichnung", "Field Blur", Blur, [p("Am Anfang", "At the Start", 0.0, 100.0, 0.0, "px"), p("Am Ende", "At the End", 0.0, 100.0, 20.0, "px"), p("Winkel", "Angle", -180.0, 180.0, 90.0, "°")];
    "pathblur", "Pfad-Weichzeichnung", "Path Blur", Blur, [p("Länge", "Length", 1.0, 300.0, 40.0, "px"), p("Biegung", "Bend", -100.0, 100.0, 40.0, "%"), p("Winkel", "Angle", -180.0, 180.0, 0.0, "°")];

    "sharpen", "Scharfzeichnen", "Sharpen", Sharpen, [p("Stärke", "Amount", 1.0, 300.0, 60.0, "%")];
    "unsharp", "Unscharf maskieren", "Unsharp Mask", Sharpen, [p("Stärke", "Amount", 1.0, 500.0, 100.0, "%"), p("Radius", "Radius", 0.1, 100.0, 1.5, "px"), p("Schwellenwert", "Threshold", 0.0, 255.0, 2.0, "")];
    "smartsharpen", "Selektiver Scharfzeichner", "Smart Sharpen", Sharpen, [p("Stärke", "Amount", 1.0, 500.0, 150.0, "%"), p("Radius", "Radius", 0.1, 20.0, 1.2, "px"), p("Rauschen reduzieren", "Reduce Noise", 0.0, 100.0, 20.0, "%")];
    "clarity", "Klarheit", "Clarity", Sharpen, [p("Stärke", "Amount", -100.0, 100.0, 35.0, "%")];
    "dehaze", "Dunst entfernen", "Dehaze", Sharpen, [p("Stärke", "Amount", -100.0, 100.0, 40.0, "%")];
    "sharpenmore", "Stark scharfzeichnen", "Sharpen More", Sharpen, [];
    "sharpenedges", "Konturen scharfzeichnen", "Sharpen Edges", Sharpen, [];

    "addnoise", "Rauschen hinzufügen", "Add Noise", Noise, [p("Stärke", "Amount", 0.0, 200.0, 12.0, "%"), p("Monochrom", "Monochromatic", 0.0, 1.0, 1.0, "bool"), p("Gaußsche Verteilung", "Gaussian", 0.0, 1.0, 1.0, "bool")];
    "median", "Helligkeit interpolieren", "Median", Noise, [p("Radius", "Radius", 1.0, 25.0, 2.0, "px")];
    "dust", "Staub und Kratzer", "Dust & Scratches", Noise, [p("Radius", "Radius", 1.0, 25.0, 2.0, "px"), p("Schwellenwert", "Threshold", 0.0, 255.0, 12.0, "")];
    "denoise", "Rauschen reduzieren", "Reduce Noise", Noise, [p("Stärke", "Strength", 1.0, 100.0, 40.0, "%"), p("Farbrauschen", "Color Noise", 0.0, 100.0, 50.0, "%")];
    "despeckle", "Störungen entfernen", "Despeckle", Noise, [];

    "twirl", "Strudel", "Twirl", Distort, [p("Winkel", "Angle", -999.0, 999.0, 90.0, "°"), p("Radius", "Radius", 1.0, 100.0, 100.0, "%")];
    "pinch", "Distorsion", "Pinch", Distort, [p("Stärke", "Amount", -100.0, 100.0, 50.0, "%")];
    "spherize", "Wölben", "Spherize", Distort, [p("Stärke", "Amount", -100.0, 100.0, 60.0, "%")];
    "wave", "Schwingungen", "Wave", Distort, [p("Wellenlänge", "Wavelength", 2.0, 500.0, 80.0, "px"), p("Amplitude X", "Amplitude X", 0.0, 200.0, 12.0, "px"), p("Amplitude Y", "Amplitude Y", 0.0, 200.0, 12.0, "px")];
    "ripple", "Kräuseln", "Ripple", Distort, [p("Stärke", "Amount", -100.0, 100.0, 30.0, ""), p("Größe", "Size", 2.0, 60.0, 12.0, "px")];
    "zigzag", "Wellen", "ZigZag", Distort, [p("Stärke", "Amount", -100.0, 100.0, 20.0, "%"), p("Wellenkämme", "Ridges", 1.0, 20.0, 5.0, "")];
    "polar", "Polarkoordinaten", "Polar Coordinates", Distort, [p("Polar zu rechteckig", "Polar to Rectangular", 0.0, 1.0, 0.0, "bool")];
    "lenscorrect", "Objektivkorrektur", "Lens Correction", Distort, [p("Verzerrung", "Distortion", -100.0, 100.0, 0.0, "%"), p("Farbrand", "Fringe", -20.0, 20.0, 0.0, "px"), p("Vignette", "Vignette", -100.0, 100.0, 0.0, "%"),
        p("Mittelpunkt der Vignette", "Vignette Midpoint", -100.0, 100.0, 0.0, ""), p("Farbsaum Rot/Cyan", "Red/Cyan Fringe", -20.0, 20.0, 0.0, "px"), p("Farbsaum Blau/Gelb", "Blue/Yellow Fringe", -20.0, 20.0, 0.0, "px"),
        p("Senkrechte Perspektive", "Vertical Perspective", -100.0, 100.0, 0.0, ""), p("Waagerechte Perspektive", "Horizontal Perspective", -100.0, 100.0, 0.0, ""), p("Drehung", "Rotation", -45.0, 45.0, 0.0, "°"), p("Größe", "Scale", -50.0, 100.0, 0.0, "%")];
    "wideangle", "Weitwinkelkorrektur", "Wide Angle Correction", Distort, [p("Art (0 Fischauge entzerren, 1 Ränder stauchen, 2 Zylinder)", "Type (0 Straighten Fisheye, 1 Compress Edges, 2 Cylinder)", 0.0, 2.0, 0.0, ""), p("Bildwinkel", "Angle of View", 20.0, 175.0, 110.0, "°"), p("Stärke", "Amount", 0.0, 100.0, 100.0, "%"), p("Größe", "Scale", 25.0, 300.0, 100.0, "%")];
    "shear", "Verbiegen", "Shear", Distort, [p("Stärke", "Amount", -100.0, 100.0, 30.0, "%"), p("Senkrecht", "Vertical", 0.0, 1.0, 0.0, "bool"), p("Umlaufend", "Wrap Around", 0.0, 1.0, 0.0, "bool")];
    "displace", "Versetzen", "Displace", Distort, [p("Horizontal", "Horizontal", -200.0, 200.0, 20.0, "px"), p("Vertikal", "Vertical", -200.0, 200.0, 20.0, "px"), p("Größe", "Scale", 4.0, 500.0, 60.0, "px")];
    "glass", "Glas", "Glass", Distort, [p("Verzerrung", "Distortion", 0.0, 40.0, 10.0, ""), p("Größe", "Size", 1.0, 60.0, 6.0, "px")];
    "oceanripple", "Ozeanwellen", "Ocean Ripple", Distort, [p("Größe", "Size", 1.0, 60.0, 9.0, "px"), p("Stärke", "Amount", 0.0, 60.0, 9.0, "px")];
    "diffuseglow", "Weiches Licht", "Diffuse Glow", Distort, [p("Körnung", "Grain", 0.0, 10.0, 3.0, ""), p("Lichtstärke", "Glow", 0.0, 20.0, 10.0, ""), p("Lichter", "Highlights", 0.0, 20.0, 12.0, "")];

    "mosaic", "Mosaikeffekt", "Mosaic", Pixelate, [p("Zellgröße", "Cell Size", 2.0, 200.0, 12.0, "px")];
    "crystallize", "Kristallisieren", "Crystallize", Pixelate, [p("Zellgröße", "Cell Size", 3.0, 200.0, 16.0, "px")];
    "pointillize", "Punktieren", "Pointillize", Pixelate, [p("Zellgröße", "Cell Size", 3.0, 100.0, 10.0, "px")];
    "halftone", "Farbraster", "Color Halftone", Pixelate, [p("Rasterweite", "Cell Size", 4.0, 60.0, 9.0, "px"), p("Schwarzweiß", "Black & White", 0.0, 1.0, 0.0, "bool")];
    "facet", "Facetteneffekt", "Facet", Pixelate, [];
    "fragment", "Verwackelungseffekt", "Fragment", Pixelate, [p("Abstand", "Distance", 1.0, 40.0, 4.0, "px")];
    "mezzotint", "Mezzotint", "Mezzotint", Pixelate, [p("Strichlänge", "Stroke Length", 1.0, 60.0, 1.0, "px")];

    "emboss", "Relief", "Emboss", Stylize, [p("Winkel", "Angle", -180.0, 180.0, 135.0, "°"), p("Höhe", "Height", 1.0, 20.0, 2.0, "px"), p("Stärke", "Amount", 1.0, 500.0, 100.0, "%")];
    "findedges", "Konturen finden", "Find Edges", Stylize, [];
    "glowedges", "Leuchtende Konturen", "Glowing Edges", Stylize, [p("Helligkeit", "Brightness", 1.0, 20.0, 6.0, ""), p("Glättung", "Smoothness", 0.0, 15.0, 1.5, "px")];
    "oilpaint", "Ölfarbe", "Oil Paint", Stylize, [p("Pinselgröße", "Brush Size", 1.0, 14.0, 4.0, "px"), p("Glanz", "Shine", 0.0, 100.0, 25.0, "%")];
    "diffuse", "Diffus", "Diffuse", Stylize, [p("Stärke", "Amount", 1.0, 50.0, 4.0, "px")];
    "wind", "Windeffekt", "Wind", Stylize, [p("Länge", "Length", 2.0, 200.0, 30.0, "px"), p("Von links", "From the Left", 0.0, 1.0, 0.0, "bool")];
    "solarize", "Solarisation", "Solarize", Stylize, [];
    "sepia", "Sepia", "Sepia", Stylize, [p("Stärke", "Amount", 0.0, 100.0, 100.0, "%")];
    "extrude", "Extrudieren", "Extrude", Stylize, [p("Größe", "Size", 4.0, 200.0, 30.0, "px"), p("Tiefe", "Depth", 1.0, 100.0, 40.0, "%")];
    "tiles", "Kacheleffekt", "Tiles", Stylize, [p("Anzahl", "Count", 2.0, 99.0, 10.0, ""), p("Versatz", "Offset", 0.0, 90.0, 10.0, "%")];
    "contour", "Konturwerte finden", "Trace Contour", Stylize, [p("Tonwert", "Level", 1.0, 255.0, 128.0, "")];

    "clouds", "Wolken", "Clouds", Render, [p("Größe", "Scale", 8.0, 1000.0, 250.0, "px"), p("Zufall", "Seed", 0.0, 999.0, 1.0, "")];
    "diffclouds", "Differenz-Wolken", "Difference Clouds", Render, [p("Größe", "Scale", 8.0, 1000.0, 250.0, "px"), p("Zufall", "Seed", 0.0, 999.0, 1.0, "")];
    "fibers", "Fasern", "Fibers", Render, [p("Varianz", "Variance", 1.0, 64.0, 16.0, ""), p("Stärke", "Strength", 1.0, 64.0, 8.0, ""), p("Zufall", "Seed", 0.0, 999.0, 1.0, "")];
    "flare", "Blendenflecke", "Lens Flare", Render, [p("Helligkeit", "Brightness", 10.0, 300.0, 100.0, "%"), p("Mitte X", "Center X", 0.0, 100.0, 30.0, "%"), p("Mitte Y", "Center Y", 0.0, 100.0, 30.0, "%")];
    "vignette", "Vignette", "Vignette", Render, [p("Stärke", "Amount", -100.0, 100.0, -50.0, "%"), p("Mittelpunkt", "Midpoint", 0.0, 100.0, 50.0, "%")];
    "spotlight", "Beleuchtung", "Lighting", Render, [p("Intensität", "Intensity", 0.0, 200.0, 100.0, "%"), p("Umgebung", "Ambient", 0.0, 100.0, 25.0, "%"), p("Mitte X", "Center X", 0.0, 100.0, 50.0, "%"), p("Mitte Y", "Center Y", 0.0, 100.0, 40.0, "%"), p("Größe", "Size", 1.0, 150.0, 60.0, "%")];
    "lightspot", "Beleuchtung: Strahler", "Lighting: Spotlight", Render, [p("Intensität", "Intensity", 0.0, 300.0, 130.0, "%"), p("Umgebung", "Ambient", 0.0, 100.0, 20.0, "%"), p("Lichtfarbe", "Warmth", -100.0, 100.0, 20.0, "%"), p("Relief", "Relief", 0.0, 100.0, 25.0, "%"), p("Glanz", "Gloss", 0.0, 100.0, 15.0, "%"), p("Mitte X", "Center X", -20.0, 120.0, 10.0, "%"), p("Mitte Y", "Center Y", -20.0, 120.0, 0.0, "%"), p("Reichweite", "Range", 5.0, 200.0, 110.0, "%"), p("Winkel", "Angle", -180.0, 180.0, -45.0, "°"), p("Öffnung", "Cone", 2.0, 90.0, 32.0, "°")];
    "lightpoint", "Beleuchtung: Punktlicht", "Lighting: Point Light", Render, [p("Intensität", "Intensity", 0.0, 300.0, 130.0, "%"), p("Umgebung", "Ambient", 0.0, 100.0, 20.0, "%"), p("Lichtfarbe", "Warmth", -100.0, 100.0, 20.0, "%"), p("Relief", "Relief", 0.0, 100.0, 25.0, "%"), p("Glanz", "Gloss", 0.0, 100.0, 15.0, "%"), p("Mitte X", "Center X", -20.0, 120.0, 40.0, "%"), p("Mitte Y", "Center Y", -20.0, 120.0, 35.0, "%"), p("Reichweite", "Range", 5.0, 200.0, 60.0, "%")];
    "lightsun", "Beleuchtung: Sonnenlicht", "Lighting: Sunlight", Render, [p("Intensität", "Intensity", 0.0, 300.0, 85.0, "%"), p("Umgebung", "Ambient", 0.0, 100.0, 20.0, "%"), p("Lichtfarbe", "Warmth", -100.0, 100.0, 20.0, "%"), p("Relief", "Relief", 0.0, 100.0, 25.0, "%"), p("Glanz", "Gloss", 0.0, 100.0, 15.0, "%"), p("Richtung", "Direction", -180.0, 180.0, 135.0, "°"), p("Höhe", "Elevation", 2.0, 90.0, 40.0, "°")];
    "relight", "Neu beleuchten", "Relight", Render, [p("Stärke", "Amount", 0.0, 200.0, 80.0, "%"), p("Richtung", "Direction", -180.0, 180.0, 160.0, "°"), p("Höhe", "Elevation", 5.0, 90.0, 35.0, "°"), p("Lichtfarbe", "Warmth", -100.0, 100.0, 35.0, "%"), p("Altes Licht ausgleichen", "Even Out Old Light", 0.0, 100.0, 25.0, "%"), p("Schatten", "Shadows", 0.0, 100.0, 50.0, "%"), p("Details", "Details", 0.0, 100.0, 40.0, "%")];
    "tree", "Baum", "Tree", Render, [p("Höhe", "Height", 5.0, 150.0, 85.0, "%"), p("Mitte X", "Center X", 0.0, 100.0, 50.0, "%"), p("Fuß", "Base", 0.0, 120.0, 98.0, "%"), p("Stamm", "Trunk", 0.5, 15.0, 4.0, "%"), p("Verzweigung", "Branching", 2.0, 8.0, 6.0, ""), p("Blätter", "Leaves", 0.0, 200.0, 100.0, "%"), p("Blattgröße", "Leaf Size", 2.0, 60.0, 14.0, ""), p("Herbst", "Autumn", 0.0, 100.0, 0.0, "%"), p("Zufall", "Seed", 0.0, 999.0, 1.0, ""), p("Nadelbaum", "Conifer", 0.0, 1.0, 0.0, "bool")];
    "ornament", "Verzierter Rahmen", "Ornamental Frame", Render, [p("Breite", "Width", 1.0, 40.0, 10.0, "%"), p("Muster", "Pattern", 1.0, 6.0, 3.0, ""), p("Glanz", "Gloss", 0.0, 100.0, 40.0, "%")];
    "bevelmat", "Passepartout", "Mat Board", Render, [p("Breite", "Width", 1.0, 40.0, 12.0, "%"), p("Schnittkante", "Bevel", 0.1, 5.0, 0.6, "%"), p("Schatten", "Shadow", 0.0, 100.0, 45.0, "%")];
    "deckle", "Büttenrand", "Deckle Edge", Render, [p("Breite", "Width", 0.5, 25.0, 4.0, "%"), p("Rauheit", "Roughness", 0.0, 100.0, 60.0, "%"), p("Weichheit", "Softness", 0.0, 100.0, 15.0, "%"), p("Zufall", "Seed", 0.0, 999.0, 1.0, ""), p("Durchsichtig", "Transparent", 0.0, 1.0, 0.0, "bool")];
    "flame", "Flamme", "Flame", Render, [p("Höhe", "Height", 5.0, 100.0, 75.0, "%"), p("Breite", "Width", 5.0, 100.0, 40.0, "%"), p("Mitte X", "Center X", 0.0, 100.0, 50.0, "%"), p("Zufall", "Seed", 0.0, 999.0, 1.0, "")];
    "pictureframe", "Bilderrahmen", "Picture Frame", Render, [p("Breite", "Width", 1.0, 40.0, 8.0, "%"), p("Holzmaserung", "Wood Grain", 0.0, 1.0, 1.0, "bool")];

    "coloredpencil", "Buntstiftschraffur", "Colored Pencil", Artistic, [p("Breite", "Width", 1.0, 24.0, 4.0, ""), p("Druck", "Pressure", 1.0, 15.0, 8.0, ""), p("Papierhelligkeit", "Paper Brightness", 0.0, 50.0, 45.0, "")];
    "cutout", "Farbpapier-Collage", "Cutout", Artistic, [p("Stufen", "Levels", 2.0, 8.0, 5.0, ""), p("Vereinfachung", "Simplicity", 0.0, 10.0, 4.0, "")];
    "drybrush", "Grobe Malerei", "Dry Brush", Artistic, [p("Pinselgröße", "Brush Size", 1.0, 14.0, 3.0, "px"), p("Detail", "Detail", 0.0, 20.0, 8.0, "")];
    "filmgrain", "Körnung und Aufhellung", "Film Grain", Artistic, [p("Körnung", "Grain", 0.0, 20.0, 5.0, ""), p("Lichter", "Highlights", 0.0, 20.0, 6.0, ""), p("Stärke", "Amount", 0.0, 10.0, 4.0, "")];
    "fresco", "Fresko", "Fresco", Artistic, [p("Pinselgröße", "Brush Size", 1.0, 14.0, 3.0, "px"), p("Detail", "Detail", 0.0, 10.0, 7.0, ""), p("Struktur", "Texture", 0.0, 3.0, 1.0, "")];
    "neonglow", "Neonschein", "Neon Glow", Artistic, [p("Größe", "Size", 1.0, 24.0, 3.0, "px"), p("Lichtstärke", "Glow", 0.0, 50.0, 30.0, "")];
    "paintdaubs", "Ölfarbe getupft", "Paint Daubs", Artistic, [p("Pinselgröße", "Brush Size", 1.0, 14.0, 6.0, "px"), p("Schärfe", "Sharpness", 0.0, 40.0, 12.0, "")];
    "palette", "Malmesser", "Palette Knife", Artistic, [p("Größe", "Size", 1.0, 14.0, 8.0, "px")];
    "plasticwrap", "Kunststofffolie", "Plastic Wrap", Artistic, [p("Glanz", "Shine", 0.0, 20.0, 12.0, ""), p("Glättung", "Smoothness", 1.0, 15.0, 5.0, "")];
    "posteredges", "Tontrennung und Kantenbetonung", "Poster Edges", Artistic, [p("Kantenbreite", "Edge Width", 0.0, 10.0, 2.0, ""), p("Kantenstärke", "Edge Strength", 0.0, 10.0, 6.0, ""), p("Stufen", "Levels", 2.0, 12.0, 5.0, "")];
    "roughpastels", "Grobes Pastell", "Rough Pastels", Artistic, [p("Strichlänge", "Stroke Length", 1.0, 40.0, 8.0, ""), p("Struktur", "Texture", 0.0, 20.0, 6.0, "")];
    "smudgestick", "Diagonal verwischen", "Smudge Stick", Artistic, [p("Strichlänge", "Stroke Length", 1.0, 20.0, 6.0, ""), p("Lichter", "Highlights", 0.0, 20.0, 6.0, ""), p("Stärke", "Amount", 0.0, 10.0, 4.0, "")];
    "sponge", "Schwamm", "Sponge", Artistic, [p("Größe", "Size", 0.0, 10.0, 2.0, ""), p("Schärfe", "Definition", 0.0, 25.0, 10.0, ""), p("Glättung", "Smoothness", 1.0, 15.0, 3.0, "")];
    "underpainting", "Malgrund", "Underpainting", Artistic, [p("Pinselgröße", "Brush Size", 1.0, 14.0, 6.0, "px"), p("Struktur", "Texture", 0.0, 20.0, 6.0, "")];
    "watercolor", "Aquarell", "Watercolor", Artistic, [p("Pinselgröße", "Brush Size", 1.0, 14.0, 5.0, "px"), p("Farbrand", "Color Edge", 0.0, 10.0, 4.0, ""), p("Struktur", "Texture", 0.0, 3.0, 1.0, "")];

    "accented", "Kanten betonen", "Accented Edges", Strokes, [p("Kantenbreite", "Edge Width", 1.0, 14.0, 2.0, ""), p("Kantenhelligkeit", "Edge Brightness", 0.0, 50.0, 38.0, ""), p("Glättung", "Smoothness", 1.0, 14.0, 3.0, "")];
    "angled", "Gekreuzte Malstriche", "Angled Strokes", Strokes, [p("Strichlänge", "Stroke Length", 3.0, 40.0, 14.0, ""), p("Balance", "Balance", 0.0, 100.0, 50.0, ""), p("Schärfe", "Sharpness", 0.0, 10.0, 3.0, "")];
    "crosshatch", "Kreuzschraffur", "Crosshatch", Strokes, [p("Strichlänge", "Stroke Length", 3.0, 40.0, 9.0, ""), p("Schärfe", "Sharpness", 0.0, 20.0, 6.0, "")];
    "darkstrokes", "Dunkle Malstriche", "Dark Strokes", Strokes, [p("Balance", "Balance", 0.0, 10.0, 5.0, ""), p("Schwarz", "Black", 0.0, 10.0, 5.0, ""), p("Weiß", "White", 0.0, 10.0, 2.0, "")];
    "inkoutlines", "Konturen mit Tinte", "Ink Outlines", Strokes, [p("Strichlänge", "Stroke Length", 1.0, 40.0, 4.0, ""), p("Dunkelheit", "Darkness", 0.0, 50.0, 20.0, ""), p("Helligkeit", "Brightness", 0.0, 50.0, 10.0, "")];
    "spatter", "Spritzer", "Spatter", Strokes, [p("Radius", "Radius", 0.0, 25.0, 10.0, "px"), p("Glättung", "Smoothness", 0.0, 15.0, 4.0, "")];
    "sprayed", "Verwackelte Striche", "Sprayed Strokes", Strokes, [p("Strichlänge", "Stroke Length", 1.0, 30.0, 12.0, ""), p("Radius", "Radius", 0.0, 25.0, 7.0, "px"), p("Winkel", "Angle", -180.0, 180.0, 45.0, "°")];
    "sumie", "Sumi-e", "Sumi-e", Strokes, [p("Breite", "Width", 3.0, 15.0, 8.0, ""), p("Druck", "Pressure", 0.0, 15.0, 3.0, ""), p("Kontrast", "Contrast", 0.0, 40.0, 14.0, "")];

    "basrelief", "Basrelief", "Bas Relief", Sketch, [p("Detail", "Detail", 1.0, 15.0, 12.0, ""), p("Glättung", "Smoothness", 1.0, 15.0, 3.0, "")];
    "chalk", "Kreide und Kohle", "Chalk & Charcoal", Sketch, [p("Kohle", "Charcoal", 0.0, 20.0, 8.0, ""), p("Kreide", "Chalk", 0.0, 20.0, 8.0, "")];
    "charcoal", "Kohleumsetzung", "Charcoal", Sketch, [p("Breite", "Width", 1.0, 7.0, 2.0, ""), p("Dunkelheit", "Darkness", 0.0, 100.0, 55.0, "")];
    "chrome", "Chrom", "Chrome", Sketch, [p("Detail", "Detail", 0.0, 10.0, 4.0, ""), p("Glättung", "Smoothness", 0.0, 10.0, 6.0, "")];
    "conte", "Conté-Stifte", "Conté Crayon", Sketch, [p("Vordergrund", "Foreground", 1.0, 15.0, 10.0, ""), p("Hintergrund", "Background", 1.0, 15.0, 8.0, ""), p("Struktur", "Texture", 0.0, 20.0, 6.0, "")];
    "graphicpen", "Strichumsetzung", "Graphic Pen", Sketch, [p("Strichlänge", "Stroke Length", 1.0, 30.0, 15.0, ""), p("Hell/Dunkel", "Light/Dark", 0.0, 100.0, 50.0, ""), p("Winkel", "Angle", -90.0, 90.0, 45.0, "°")];
    "halftonepattern", "Rasterungseffekt", "Halftone Pattern", Sketch, [p("Größe", "Size", 1.0, 12.0, 3.0, "px"), p("Kontrast", "Contrast", 0.0, 50.0, 8.0, ""), p("Muster (0 Punkte, 1 Kreise, 2 Linien)", "Pattern (0 Dots, 1 Circles, 2 Lines)", 0.0, 2.0, 0.0, "")];
    "notepaper", "Prägepapier", "Note Paper", Sketch, [p("Balance", "Balance", 0.0, 50.0, 25.0, ""), p("Körnung", "Grain", 0.0, 20.0, 8.0, ""), p("Reliefhöhe", "Relief", 0.0, 25.0, 11.0, "")];
    "photocopy", "Fotokopie", "Photocopy", Sketch, [p("Detail", "Detail", 1.0, 24.0, 7.0, ""), p("Dunkelheit", "Darkness", 1.0, 50.0, 12.0, "")];
    "plaster", "Gips", "Plaster", Sketch, [p("Balance", "Balance", 0.0, 50.0, 25.0, ""), p("Glättung", "Smoothness", 1.0, 15.0, 3.0, "")];
    "reticulation", "Punktierstich", "Reticulation", Sketch, [p("Dichte", "Density", 0.0, 50.0, 32.0, ""), p("Vordergrund", "Foreground", 0.0, 50.0, 20.0, ""), p("Hintergrund", "Background", 0.0, 50.0, 5.0, "")];
    "stamp", "Stempel", "Stamp", Sketch, [p("Balance", "Balance", 0.0, 50.0, 25.0, ""), p("Glättung", "Smoothness", 1.0, 50.0, 5.0, "")];
    "tornedges", "Gerissene Kanten", "Torn Edges", Sketch, [p("Balance", "Balance", 0.0, 50.0, 25.0, ""), p("Glättung", "Smoothness", 1.0, 15.0, 11.0, ""), p("Kontrast", "Contrast", 1.0, 25.0, 17.0, "")];
    "waterpaper", "Feuchtes Papier", "Water Paper", Sketch, [p("Faserlänge", "Fiber Length", 3.0, 50.0, 15.0, ""), p("Helligkeit", "Brightness", 0.0, 100.0, 60.0, ""), p("Kontrast", "Contrast", 0.0, 100.0, 80.0, "")];

    "craquelure", "Risse", "Craquelure", Texture, [p("Abstand", "Spacing", 4.0, 100.0, 20.0, "px"), p("Tiefe", "Depth", 0.0, 10.0, 6.0, ""), p("Helligkeit", "Brightness", 0.0, 10.0, 5.0, "")];
    "grain", "Korn", "Grain", Texture, [p("Stärke", "Amount", 0.0, 100.0, 40.0, ""), p("Kontrast", "Contrast", 0.0, 100.0, 50.0, ""), p("Art (0 fein, 1 klumpig, 2 waagerecht, 3 senkrecht)", "Type (0 Fine, 1 Clumped, 2 Horizontal, 3 Vertical)", 0.0, 3.0, 0.0, "")];
    "mosaictiles", "Kachelmosaik", "Mosaic Tiles", Texture, [p("Größe", "Size", 4.0, 100.0, 18.0, "px"), p("Fugenbreite", "Grout Width", 1.0, 15.0, 3.0, ""), p("Fugen aufhellen", "Lighten Grout", 0.0, 10.0, 6.0, "")];
    "patchwork", "Patchwork", "Patchwork", Texture, [p("Größe", "Size", 3.0, 60.0, 10.0, "px"), p("Reliefhöhe", "Relief", 0.0, 25.0, 8.0, "")];
    "stainedglass", "Buntglas", "Stained Glass", Texture, [p("Zellgröße", "Cell Size", 4.0, 100.0, 24.0, "px"), p("Randbreite", "Border Width", 1.0, 20.0, 4.0, ""), p("Helligkeit", "Brightness", 0.0, 10.0, 3.0, "")];
    "texturizer", "Mit Struktur versehen", "Texturizer", Texture, [p("Struktur (0 Papier, 1 Leinwand, 2 Ziegel, 3 Sandstein)", "Texture (0 Paper, 1 Canvas, 2 Brick, 3 Sandstone)", 0.0, 3.0, 1.0, ""), p("Skalierung", "Scaling", 50.0, 400.0, 100.0, "%"), p("Reliefhöhe", "Relief", 0.0, 50.0, 8.0, "")];

    "deinterlace", "De-Interlace", "De-Interlace", Video, [p("Ungerade Zeilen ersetzen", "Replace Odd Lines", 0.0, 1.0, 1.0, "bool")];
    "ntsc", "NTSC-Farben", "NTSC Colors", Video, [];

    "highpass", "Hochpass", "High Pass", Other, [p("Radius", "Radius", 0.1, 250.0, 10.0, "px")];
    "maximum", "Helle Bereiche vergrößern", "Maximum", Other, [p("Radius", "Radius", 1.0, 100.0, 2.0, "px")];
    "minimum", "Dunkle Bereiche vergrößern", "Minimum", Other, [p("Radius", "Radius", 1.0, 100.0, 2.0, "px")];
    "offset", "Verschiebungseffekt", "Offset", Other, [p("Horizontal", "Horizontal", -4000.0, 4000.0, 100.0, "px"), p("Vertikal", "Vertical", -4000.0, 4000.0, 100.0, "px")];
    "develop", "Foto entwickeln", "Develop Photo", Other, [p("Temperatur", "Temperature", -100.0, 100.0, 0.0, ""), p("Tönung", "Tint", -100.0, 100.0, 0.0, ""),
        p("Belichtung", "Exposure", -5.0, 5.0, 0.0, "EV"), p("Kontrast", "Contrast", -100.0, 100.0, 0.0, ""), p("Lichter", "Highlights", -100.0, 100.0, 0.0, ""), p("Tiefen", "Shadows", -100.0, 100.0, 0.0, ""), p("Weiß", "Whites", -100.0, 100.0, 0.0, ""), p("Schwarz", "Blacks", -100.0, 100.0, 0.0, ""),
        p("Klarheit", "Clarity", -100.0, 100.0, 0.0, ""), p("Dynamik", "Vibrance", -100.0, 100.0, 0.0, ""), p("Sättigung", "Saturation", -100.0, 100.0, 0.0, ""),
        p("Schärfe", "Sharpness", 0.0, 100.0, 0.0, ""), p("Rauschen glätten", "Reduce Noise", 0.0, 100.0, 0.0, ""), p("Farbrauschen glätten", "Reduce Color Noise", 0.0, 100.0, 0.0, ""),
        p("Verzerrung", "Distortion", -100.0, 100.0, 0.0, "%"), p("Vignette", "Vignette", -100.0, 100.0, 0.0, "%"), p("Farbrand", "Fringe", -20.0, 20.0, 0.0, "px")];
    "custom", "Eigener Filter", "Custom", Other, [p("Feld 1", "Cell 1", -20.0, 20.0, 0.0, ""), p("Feld 2", "Cell 2", -20.0, 20.0, -1.0, ""), p("Feld 3", "Cell 3", -20.0, 20.0, 0.0, ""), p("Feld 4", "Cell 4", -20.0, 20.0, -1.0, ""), p("Feld 5", "Cell 5", -20.0, 20.0, 5.0, ""), p("Feld 6", "Cell 6", -20.0, 20.0, -1.0, ""), p("Feld 7", "Cell 7", -20.0, 20.0, 0.0, ""), p("Feld 8", "Cell 8", -20.0, 20.0, -1.0, ""), p("Feld 9", "Cell 9", -20.0, 20.0, 0.0, ""), p("Teiler", "Divisor", -50.0, 50.0, 1.0, ""), p("Versatz", "Offset", -255.0, 255.0, 0.0, "")];
    "hsb", "HSB/HSL", "HSB/HSL", Other, [p("HSL statt HSB", "HSL Instead of HSB", 0.0, 1.0, 0.0, "bool"), p("Zurück nach RGB", "Back to RGB", 0.0, 1.0, 0.0, "bool")];
    "coloralpha", "Vordergrundfarbe zu Transparenz", "Foreground Color to Alpha", Other, [p("Toleranz", "Tolerance", 0.0, 95.0, 0.0, "%")];
    "replacecolor", "Vordergrundfarbe ersetzen", "Replace Foreground Color", Other, [p("Toleranz", "Tolerance", 1.0, 200.0, 40.0, ""), p("Farbton", "Hue", -180.0, 180.0, 120.0, "°"), p("Sättigung", "Saturation", -100.0, 100.0, 0.0, "%"), p("Helligkeit", "Lightness", -100.0, 100.0, 0.0, "%")];
    "hdrtoning", "HDR-Tonung", "HDR Toning", Other, [p("Radius", "Radius", 2.0, 40.0, 16.0, "px"), p("Stärke", "Amount", 0.0, 100.0, 50.0, "%"), p("Detail", "Detail", 0.0, 200.0, 60.0, "%"), p("Gamma", "Gamma", 0.2, 3.0, 1.0, ""), p("Sättigung", "Saturation", -100.0, 100.0, 10.0, "%")];
}

pub fn find(id: &str) -> Option<&'static FilterDef> {
    FILTERS.iter().find(|f| f.id == id)
}
pub fn defaults(f: &FilterDef) -> Vec<f32> {
    f.params.iter().map(|p| p.default).collect()
}

/// Wie weit ein Filter über den Rand der Ebene hinaus Pixel erzeugt.
pub fn margin(id: &str, v: &[f32]) -> i32 {
    let g = |i: usize| v.get(i).copied().unwrap_or(0.0);
    let m = match id {
        "gaussian" => g(0) * 3.0,
        "box" | "lens" => g(0) * 1.5,
        "motion" => g(1) / 2.0,
        "tiltshift" | "iris" => g(0) * 2.0,
        "maximum" => g(0),
        "wave" => g(1).max(g(2)),
        "blur" => 2.0,
        "blurmore" => 6.0,
        "shapeblur" | "fragment" => g(0) + 1.0,
        "fieldblur" => g(0).max(g(1)) * 2.0,
        _ => 0.0,
    };
    m.ceil().min(800.0) as i32
}

// ---------------------------------------------------------------- Grundbausteine

fn hash(x: i32, y: i32, s: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ s.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7FEB_352D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846C_A68B);
    h ^ (h >> 16)
}
/// Zufallswert zwischen 0 und 1, für gleiche Eingaben immer gleich.
pub fn rnd(x: i32, y: i32, s: u32) -> f32 {
    hash(x, y, s) as f32 / u32::MAX as f32
}

/// Drei Kastenfilter hintereinander nähern einen Gauß an; Laufzeit unabhängig vom Radius.
pub fn box_blur_planes(a: &mut Vec<f32>, w: usize, h: usize, ch: usize, sigma: f32) {
    if w == 0 || h == 0 || sigma <= 0.0 {
        return;
    }
    let ideal = (12.0 * sigma * sigma / 3.0 + 1.0).sqrt();
    let mut lo = ideal.floor() as i32;
    if lo % 2 == 0 {
        lo -= 1;
    }
    let lo = lo.max(1);
    let m = ((12.0 * sigma * sigma - (3 * lo * lo + 12 * lo + 9) as f32) / (-4 * lo - 4) as f32).round() as i32;
    let radii: Vec<usize> = (0..3).map(|i| ((if i < m { lo } else { lo + 2 }) as usize - 1) / 2).collect();
    let rows = |a: &mut Vec<f32>, w: usize| {
        a.par_chunks_mut(w * ch).for_each_init(
            || vec![0f32; w * ch],
            |tmp, row| {
                for &r in &radii {
                    if r > 0 {
                        box_row(row, tmp, w, ch, r);
                        row.copy_from_slice(tmp);
                    }
                }
            },
        );
    };
    rows(a, w);
    let mut t = transpose_ch(a, w, h, ch);
    rows(&mut t, h);
    *a = transpose_ch(&t, h, w, ch);
}
fn box_row(src: &[f32], dst: &mut [f32], w: usize, ch: usize, r: usize) {
    let k = 1.0 / (2 * r + 1) as f32;
    for c in 0..ch {
        let at = |i: isize| src[i.clamp(0, w as isize - 1) as usize * ch + c] as f64;
        let mut s: f64 = (-(r as isize)..=r as isize).map(at).sum();
        for x in 0..w {
            dst[x * ch + c] = s as f32 * k;
            s += at(x as isize + r as isize + 1) - at(x as isize - r as isize);
        }
    }
}
fn transpose_ch(a: &[f32], w: usize, h: usize, ch: usize) -> Vec<f32> {
    let mut o = vec![0f32; a.len()];
    o.par_chunks_mut(h * ch).enumerate().for_each(|(x, col)| {
        for y in 0..h {
            let s = (y * w + x) * ch;
            col[y * ch..y * ch + ch].copy_from_slice(&a[s..s + ch]);
        }
    });
    o
}

fn to_premul(b: &PixelBuf) -> Vec<f32> {
    let mut v = vec![0f32; b.data.len()];
    v.par_chunks_exact_mut(4).with_min_len(8192).enumerate().for_each(|(i, o)| {
        let p = b.at(i * 4);
        let a = p[3] / 255.0;
        o.copy_from_slice(&[p[0] * a, p[1] * a, p[2] * a, p[3]]);
    });
    v
}
/// Baut aus vormultiplizierten Werten wieder ein Bild mit der Farbtiefe von `b`.
fn from_premul(b: &PixelBuf, v: &[f32]) -> PixelBuf {
    let w = b.w as usize;
    // Darunter wäre die Deckkraft gerundet ohnehin null.
    let min = if b.deep() { 0.002 } else { 0.25 };
    per_px(b, |x, y| {
        let i = (y as usize * w + x as usize) * 4;
        if v[i + 3] <= min {
            return [0.0; 4];
        }
        let k = 255.0 / v[i + 3];
        [q(v[i] * k), q(v[i + 1] * k), q(v[i + 2] * k), v[i + 3]]
    })
}

pub fn gaussian(b: &PixelBuf, sigma: f32) -> PixelBuf {
    if sigma < 0.05 || b.data.is_empty() {
        return b.clone();
    }
    let mut v = to_premul(b);
    if sigma < 1.2 {
        // Kleine Radien exakt falten, Kastenfilter wären dort zu grob.
        let r = (sigma * 3.0).ceil() as i32;
        let k: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
        let s: f32 = k.iter().sum();
        let (w, h) = (b.w as usize, b.h as usize);
        let conv = |a: &[f32], w: usize| {
            let mut o = vec![0f32; a.len()];
            o.par_chunks_mut(w * 4).zip(a.par_chunks(w * 4)).for_each(|(o, a)| {
                for x in 0..w as i32 {
                    for (j, kv) in k.iter().enumerate() {
                        let q = (x + j as i32 - r).clamp(0, w as i32 - 1) as usize;
                        for c in 0..4 {
                            o[x as usize * 4 + c] += a[q * 4 + c] * kv / s;
                        }
                    }
                }
            });
            o
        };
        v = transpose_ch(&conv(&v, w), w, h, 4);
        v = transpose_ch(&conv(&v, h), h, w, 4);
    } else {
        box_blur_planes(&mut v, b.w as usize, b.h as usize, 4, sigma);
    }
    from_premul(b, &v)
}

/// Baut ein Bild in Größe und Farbtiefe von `b` aus einer Funktion je Pixel, parallel über die Zeilen.
pub(crate) fn per_px(b: &PixelBuf, f: impl Fn(i32, i32) -> Px + Sync) -> PixelBuf {
    let mut o = b.plane_like(b.w, b.h);
    o.rows(|y, r| (0..r.len()).for_each(|x| r.put(x, f(x as i32, y as i32))));
    o
}
pub(crate) fn q(v: f32) -> f32 {
    v.clamp(0.0, 255.0)
}
/// Verzerrung: `f` liefert zu jedem Zielpunkt die Quellposition.
pub(crate) fn warp(b: &PixelBuf, clamp: bool, f: impl Fn(f32, f32) -> (f32, f32) + Sync) -> PixelBuf {
    per_px(b, |x, y| {
        let (sx, sy) = f(x as f32 + 0.5, y as f32 + 0.5);
        b.sample(sx, sy, clamp)
    })
}
/// Mittelt mehrere Proben entlang eines Pfades.
pub(crate) fn streak(b: &PixelBuf, n: usize, f: impl Fn(f32, f32, f32) -> (f32, f32) + Sync) -> PixelBuf {
    per_px(b, |x, y| {
        let mut s = [0f32; 4];
        for i in 0..n {
            let t = if n == 1 { 0.0 } else { i as f32 / (n - 1) as f32 - 0.5 };
            let (sx, sy) = f(x as f32 + 0.5, y as f32 + 0.5, t);
            let c = b.sample(sx, sy, true);
            for k in 0..3 {
                s[k] += c[k] * c[3];
            }
            s[3] += c[3];
        }
        if s[3] <= 0.0 {
            return [0.0; 4];
        }
        [q(s[0] / s[3]), q(s[1] / s[3]), q(s[2] / s[3]), q(s[3] / n as f32)]
    })
}
/// Kombiniert Original und bearbeitete Fassung je Farbkanal, die Deckkraft bleibt.
pub(crate) fn zip(a: &PixelBuf, b: &PixelBuf, f: impl Fn(f32, f32) -> f32 + Sync) -> PixelBuf {
    per_px(a, |x, y| {
        let (p, s) = (a.px(x, y), b.px(x, y));
        [q(f(p[0], s[0])), q(f(p[1], s[1])), q(f(p[2], s[2])), p[3]]
    })
}
pub(crate) fn map_rgb(a: &PixelBuf, f: impl Fn([f32; 3]) -> [f32; 3] + Sync) -> PixelBuf {
    per_px(a, |x, y| {
        let p = a.px(x, y);
        let r = f([p[0], p[1], p[2]]);
        [q(r[0]), q(r[1]), q(r[2]), p[3]]
    })
}

pub(crate) fn value_noise(x: f32, y: f32, s: u32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let f = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (tx, ty) = (f(x - x0), f(y - y0));
    let (i, j) = (x0 as i32, y0 as i32);
    let a = rnd(i, j, s) + (rnd(i + 1, j, s) - rnd(i, j, s)) * tx;
    let b = rnd(i, j + 1, s) + (rnd(i + 1, j + 1, s) - rnd(i, j + 1, s)) * tx;
    a + (b - a) * ty
}
pub(crate) fn fbm(x: f32, y: f32, s: u32) -> f32 {
    let (mut v, mut a, mut f, mut n) = (0.0, 0.5, 1.0, 0.0);
    for o in 0..7 {
        v += value_noise(x * f, y * f, s + o * 131) * a;
        n += a;
        a *= 0.5;
        f *= 2.0;
    }
    ((v / n - 0.5) * 1.9 + 0.5).clamp(0.0, 1.0)
}

/// Median über gleitende Histogramme. Je Stufe wird die Summe der genauen Werte mitgeführt,
/// damit bei 16 Bit keine Abstufungen verloren gehen.
pub(crate) fn median(b: &PixelBuf, r: i32) -> PixelBuf {
    let mut o = b.plane_like(b.w, b.h);
    let w = b.w as i32;
    o.rows(|y, row| {
        let y = y as i32;
        let mut h = vec![[(0u32, 0f64); 256]; 3];
        let mut n = 0u32;
        let col = |h: &mut Vec<[(u32, f64); 256]>, n: &mut u32, x: i32, add: bool| {
            for dy in -r..=r {
                let p = b.px_clamped(x, y + dy);
                if p[3] == 0.0 {
                    continue;
                }
                for c in 0..3 {
                    let e = &mut h[c][p[c] as usize];
                    let v = p[c] as f64;
                    *e = if add { (e.0 + 1, e.1 + v) } else { (e.0 - 1, e.1 - v) };
                }
                *n = if add { *n + 1 } else { *n - 1 };
            }
        };
        for x in -r..=r {
            col(&mut h, &mut n, x, true);
        }
        for x in 0..w {
            let mut p = b.px(x, y);
            if n > 0 {
                for c in 0..3 {
                    let mut acc = 0;
                    for (k, sum) in h[c].iter() {
                        acc += k;
                        if acc * 2 >= n {
                            p[c] = (sum / *k as f64) as f32;
                            break;
                        }
                    }
                }
            }
            row.put(x as usize, p);
            col(&mut h, &mut n, x - r, false);
            col(&mut h, &mut n, x + r + 1, true);
        }
    });
    o
}

/// Bilateraler Filter: glättet Flächen und lässt Kanten stehen.
pub(crate) fn bilateral(b: &PixelBuf, r: i32, th: f32) -> PixelBuf {
    let step = (r / 7).max(1);
    let s2 = 2.0 * (r as f32 / 2.0).powi(2).max(0.5);
    let t2 = 2.0 * (th / 2.0).powi(2).max(1.0);
    per_px(b, |x, y| {
        let c = b.px(x, y);
        if c[3] == 0.0 {
            return c;
        }
        let (mut s, mut n) = ([0f32; 3], 0f32);
        let mut dy = -r;
        while dy <= r {
            let mut dx = -r;
            while dx <= r {
                let p = b.px_clamped(x + dx, y + dy);
                let d = (0..3).map(|i| (p[i] - c[i]).powi(2)).sum::<f32>() / 3.0;
                let w = (-((dx * dx + dy * dy) as f32) / s2 - d / t2).exp() * p[3];
                for i in 0..3 {
                    s[i] += p[i] * w;
                }
                n += w;
                dx += step;
            }
            dy += step;
        }
        if n <= 0.0 { c } else { [q(s[0] / n), q(s[1] / n), q(s[2] / n), c[3]] }
    })
}

/// Gleitendes Maximum oder Minimum in einem Quadrat.
pub(crate) fn extreme(b: &PixelBuf, r: usize, max: bool) -> PixelBuf {
    let pass = |b: &PixelBuf| {
        let mut o = b.plane_like(b.w, b.h);
        let w = b.w as usize;
        o.rows(|y, o| {
            let s: Vec<Px> = (0..w).map(|x| b.at((y * w + x) * 4)).collect();
            let mut out = s.clone();
            for c in 0..4 {
                let mut dq = std::collections::VecDeque::new();
                for i in 0..w + r {
                    if i < w {
                        let v = s[i][c];
                        while dq.back().is_some_and(|j: &usize| if max { s[*j][c] <= v } else { s[*j][c] >= v }) {
                            dq.pop_back();
                        }
                        dq.push_back(i);
                    }
                    if i >= r {
                        let x = i - r;
                        while dq.front().is_some_and(|j| j + r < x) {
                            dq.pop_front();
                        }
                        if let Some(j) = dq.front() {
                            out[x][c] = s[*j][c];
                        }
                    }
                }
            }
            out.iter().enumerate().for_each(|(x, p)| o.put(x, *p));
        });
        o
    };
    pass(&pass(b).rot90()).rot90().rot90().rot90()
}

pub(crate) fn sobel(b: &PixelBuf, x: i32, y: i32) -> [f32; 3] {
    let g = |dx, dy| b.px_clamped(x + dx, y + dy);
    let (a, c, d, e, f, h, i, j) = (g(-1, -1), g(0, -1), g(1, -1), g(-1, 0), g(1, 0), g(-1, 1), g(0, 1), g(1, 1));
    [0, 1, 2].map(|k| {
        let v = |p: Px| p[k];
        let gx = v(d) + 2.0 * v(f) + v(j) - v(a) - 2.0 * v(e) - v(h);
        let gy = v(h) + 2.0 * v(i) + v(j) - v(a) - 2.0 * v(c) - v(d);
        gx.hypot(gy)
    })
}

/// Zellmittelpunkte für Kristall- und Punktmuster.
fn cell(x: i32, y: i32, s: f32) -> ([f32; 2], f32, (i32, i32)) {
    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
    let (cx, cy) = ((px / s).floor() as i32, (py / s).floor() as i32);
    let mut best = ([0.0, 0.0], f32::MAX, (0, 0));
    for j in -1..=1 {
        for i in -1..=1 {
            let (gx, gy) = (cx + i, cy + j);
            let c = [(gx as f32 + rnd(gx, gy, 11)) * s, (gy as f32 + rnd(gx, gy, 12)) * s];
            let d = (c[0] - px).hypot(c[1] - py);
            if d < best.1 {
                best = (c, d, (gx, gy));
            }
        }
    }
    best
}

pub(crate) fn blend_by(b: &PixelBuf, sigma: f32, f: impl Fn(f32, f32) -> f32 + Sync) -> PixelBuf {
    let a = gaussian(b, sigma * 0.35);
    let c = gaussian(b, sigma);
    per_px(b, |x, y| {
        let t = f(x as f32 + 0.5, y as f32 + 0.5).clamp(0.0, 1.0) * 2.0;
        if t < 1.0 {
            crate::adjust::lerp_px(b.px(x, y), a.px(x, y), t)
        } else {
            crate::adjust::lerp_px(a.px(x, y), c.px(x, y), t - 1.0)
        }
    })
}

// ---------------------------------------------------------------- Anwendung

/// Führt einen Filter aus. Unbekannte Kennungen lassen das Bild unverändert.
///
/// Bei CMYK-Bildern läuft Schwarz als eigener Kanal mit. Filter, die ein neues Grundgrau schaffen oder
/// Farben umrechnen, brauchen das ganze Bild; dort wird Schwarz vorher in die Buntfarben eingerechnet.
pub fn apply(id: &str, b: &PixelBuf, v: &[f32], fg: impl Into<Tint>, bg: impl Into<Tint>) -> PixelBuf {
    let (fg, bg) = (fg.into(), bg.into());
    if b.lab {
        use crate::color::{lab_as_wide, tint_to_wide, wide_as_lab};
        let mut o = wide_as_lab(&apply(id, &lab_as_wide(b), v, tint_to_wide(fg), tint_to_wide(bg)));
        o.set_depth(b.depth());
        return o;
    }
    let Some(k) = &b.k else { return apply_plane(id, b, v, fg.px, bg.px) };
    let whole = matches!(id, "emboss" | "highpass" | "glowedges" | "sepia") || id == "halftone" && v.get(1).is_some_and(|m| *m >= 0.5) || crate::scene::OWN.contains(&id) || crate::gallery::own(id) && !crate::gallery::keeps_inks(id);
    if whole {
        let folded = per_px(b, |x, y| {
            let (p, k) = (b.px(x, y), k.px(x, y)[0] / 255.0);
            [p[0] * k, p[1] * k, p[2] * k, p[3]]
        });
        let mut o = apply_plane(id, &folded, v, fg.px, bg.px);
        o.k = Some(Box::new(per_px(&o, |x, y| [255.0, 255.0, 255.0, o.px(x, y)[3]])));
        return o;
    }
    let grey = |t: Tint| [t.k, t.k, t.k, 255.0];
    let mut o = apply_plane(id, b, v, fg.px, bg.px);
    let k = apply_plane(id, k, v, grey(fg), grey(bg));
    o.k = Some(Box::new(per_px(&k, |x, y| {
        let p = k.px(x, y);
        [p[0], p[0], p[0], p[3]]
    })));
    o
}

fn apply_plane(id: &str, b: &PixelBuf, v: &[f32], fg: Px, bg: Px) -> PixelBuf {
    if b.w == 0 || b.h == 0 {
        return b.clone();
    }
    let def = find(id);
    let g = |i: usize| {
        v.get(i).copied().filter(|x| x.is_finite()).unwrap_or_else(|| def.and_then(|d| d.params.get(i)).map_or(0.0, |p| p.default))
    };
    let (w, h) = (b.w as f32, b.h as f32);
    let (cx, cy) = (w / 2.0, h / 2.0);
    let rad = cx.min(cy).max(1.0);
    match id {
        "gaussian" => gaussian(b, g(0)),
        "box" => {
            let r = g(0).round().max(1.0) as usize;
            let mut a = to_premul(b);
            let pass = |a: &Vec<f32>, w: usize| {
                let mut o = vec![0f32; a.len()];
                o.par_chunks_mut(w * 4).zip(a.par_chunks(w * 4)).for_each(|(o, s)| box_row(s, o, w, 4, r));
                o
            };
            a = transpose_ch(&pass(&a, b.w as usize), b.w as usize, b.h as usize, 4);
            a = transpose_ch(&pass(&a, b.h as usize), b.h as usize, b.w as usize, 4);
            from_premul(b, &a)
        }
        "motion" => {
            let a = g(0).to_radians();
            let (dx, dy) = (a.cos() * g(1), -a.sin() * g(1));
            streak(b, (g(1).ceil() as usize + 1).min(160), |x, y, t| (x + dx * t, y + dy * t))
        }
        "spin" => {
            let c = (w * g(1) / 100.0, h * g(2) / 100.0);
            let n = ((g(0).to_radians() * w.max(h) / 2.0).ceil() as usize).clamp(4, 96);
            let a = g(0).to_radians();
            streak(b, n, |x, y, t| {
                let (s, k) = (a * t).sin_cos();
                let (u, v) = (x - c.0, y - c.1);
                (c.0 + u * k - v * s, c.1 + u * s + v * k)
            })
        }
        "zoomblur" => {
            let c = (w * g(1) / 100.0, h * g(2) / 100.0);
            let a = g(0) / 100.0;
            let n = ((a * w.max(h) / 2.0).ceil() as usize).clamp(4, 96);
            streak(b, n, |x, y, t| {
                let k = 1.0 + a * t;
                (c.0 + (x - c.0) * k, c.1 + (y - c.1) * k)
            })
        }
        "surface" => bilateral(b, g(0) as i32, g(1)),
        "lens" => {
            let r = g(0).max(1.0);
            let boost = g(1) / 100.0 * 6.0;
            let n = ((r * r * 0.9) as usize).clamp(24, 220);
            // Sonnenblumenspirale: gleichmäßig verteilte Proben auf der Blendenfläche.
            let pts: Vec<(f32, f32)> = (0..n)
                .map(|i| {
                    let (a, d) = (i as f32 * 2.399_963, ((i as f32 + 0.5) / n as f32).sqrt() * r);
                    (a.cos() * d, a.sin() * d)
                })
                .collect();
            per_px(b, |x, y| {
                let (mut s, mut k, mut al) = ([0f32; 3], 0f32, 0f32);
                for (dx, dy) in &pts {
                    let p = b.px_clamped(x + dx.round() as i32, y + dy.round() as i32);
                    let l = lumaf(p) / 255.0;
                    let wt = (1.0 + boost * l.powi(6)) * p[3];
                    for i in 0..3 {
                        s[i] += p[i] * wt;
                    }
                    k += wt;
                    al += p[3];
                }
                if k <= 0.0 { [0.0; 4] } else { [q(s[0] / k), q(s[1] / k), q(s[2] / k), q(al / n as f32)] }
            })
        }
        "tiltshift" => {
            let a = g(4).to_radians();
            let (nx, ny) = (-a.sin(), a.cos());
            let c = h * g(1) / 100.0;
            let (f, t) = (h * g(2) / 200.0, h * g(3) / 100.0);
            blend_by(b, g(0), |x, y| (((x - cx) * nx + (y - c) * ny).abs() - f) / t.max(1.0))
        }
        "iris" => {
            let c = (w * g(1) / 100.0, h * g(2) / 100.0);
            let (s, t) = (g(3) / 100.0, g(4) / 100.0);
            blend_by(b, g(0), |x, y| (((x - c.0) / w).hypot((y - c.1) / h) - s * 0.7) / t.max(0.01))
        }
        "average" => {
            let (mut s, mut n) = ([0f64; 3], 0f64);
            for i in (0..b.data.len()).step_by(4) {
                let p = b.at(i);
                let a = p[3] as f64;
                (0..3).for_each(|i| s[i] += p[i] as f64 * a);
                n += a;
            }
            let c = s.map(|v| if n > 0.0 { (v / n) as f32 } else { 0.0 });
            map_rgb(b, |_| c)
        }
        "sharpen" => {
            let k = g(0) / 100.0;
            zip(b, &gaussian(b, 0.8), |a, s| a + (a - s) * k * 2.0)
        }
        "unsharp" => {
            let (k, t) = (g(0) / 100.0, g(2));
            zip(b, &gaussian(b, g(1)), |a, s| if (a - s).abs() < t { a } else { a + (a - s) * k })
        }
        "smartsharpen" => {
            let (k, n) = (g(0) / 100.0, g(2) / 100.0 * 14.0);
            zip(b, &gaussian(b, g(1)), |a, s| {
                let d = a - s;
                // Kleine Unterschiede sind meist Rauschen, sehr große würden Säume erzeugen.
                let gate = (d.abs() / (n + 0.01)).min(1.0);
                a + (d * k * gate).clamp(-70.0, 70.0)
            })
        }
        "clarity" => {
            let k = g(0) / 100.0;
            zip(b, &gaussian(b, (w.max(h) * 0.02).clamp(4.0, 80.0)), |a, s| {
                let mid = 1.0 - ((a - 127.5) / 127.5).powi(2);
                a + (a - s) * k * mid
            })
        }
        "dehaze" => dehaze(b, g(0) / 100.0),
        "addnoise" => {
            let k = g(0) * 1.275;
            let (mono, gauss) = (g(1) >= 0.5, g(2) >= 0.5);
            let n = |x, y, s| {
                if gauss {
                    (rnd(x, y, s) + rnd(x, y, s + 100) + rnd(x, y, s + 200) - 1.5) * 1.6
                } else {
                    rnd(x, y, s) * 2.0 - 1.0
                }
            };
            per_px(b, |x, y| {
                let p = b.px(x, y);
                let m = n(x, y, 1);
                let c = [0usize, 1, 2].map(|i| q(p[i] + k * if mono { m } else { n(x, y, 2 + i as u32) }));
                [c[0], c[1], c[2], p[3]]
            })
        }
        "median" => median(b, g(0) as i32),
        "dust" => zip(b, &median(b, g(0) as i32), |a, m| if (a - m).abs() > g(1) { m } else { a }),
        "denoise" => {
            let s = bilateral(b, 4, 4.0 + g(0) * 0.5);
            let c = gaussian(&s, 0.5 + g(1) / 20.0);
            let k = g(1) / 100.0;
            per_px(b, |x, y| {
                let (p, q2) = (s.px(x, y), c.px(x, y));
                let l = |p: Px| lum([p[0], p[1], p[2]]);
                let d = l(p) - l(q2);
                let o = [0usize, 1, 2].map(|i| q(p[i] * (1.0 - k) + (q2[i] + d) * k));
                [o[0], o[1], o[2], p[3]]
            })
        }
        "twirl" => {
            let (a, r) = (g(0).to_radians(), w.max(h) / 2.0 * g(1) / 100.0);
            warp(b, true, |x, y| {
                let (u, v) = (x - cx, y - cy);
                let d = u.hypot(v) / r.max(1.0);
                if d >= 1.0 {
                    return (x, y);
                }
                let (s, k) = (a * (1.0 - d) * (1.0 - d)).sin_cos();
                (cx + u * k + v * s, cy - u * s + v * k)
            })
        }
        "pinch" => warp(b, true, |x, y| {
            let (u, v) = ((x - cx) / cx, (y - cy) / cy);
            let d = u.hypot(v);
            if d >= 1.0 || d == 0.0 {
                return (x, y);
            }
            let k = (d * std::f32::consts::FRAC_PI_2).sin().powf(-g(0) / 100.0);
            (cx + u * k * cx, cy + v * k * cy)
        }),
        "spherize" => warp(b, true, |x, y| {
            let (u, v) = ((x - cx) / cx, (y - cy) / cy);
            let d = u.hypot(v);
            if d >= 1.0 || d == 0.0 {
                return (x, y);
            }
            let bulge = d.asin() / std::f32::consts::FRAC_PI_2 / d;
            let a = g(0) / 100.0;
            let k = if a >= 0.0 { 1.0 + (bulge - 1.0) * a } else { 1.0 + (1.0 / bulge - 1.0) * -a };
            (cx + u * k * cx, cy + v * k * cy)
        }),
        "wave" => {
            let k = std::f32::consts::TAU / g(0).max(1.0);
            warp(b, false, |x, y| (x + (y * k).sin() * g(1), y + (x * k).sin() * g(2)))
        }
        "ripple" => {
            let k = std::f32::consts::TAU / g(1).max(1.0);
            let a = g(0) / 100.0 * g(1) * 0.5;
            warp(b, true, |x, y| {
                (x + ((y * k).sin() + (y * k * 0.37 + x * k * 0.2).sin()) * a, y + ((x * k).sin() + (x * k * 0.41 - y * k * 0.2).sin()) * a)
            })
        }
        "zigzag" => warp(b, true, |x, y| {
            let (u, v) = (x - cx, y - cy);
            let d = u.hypot(v) / rad;
            if d >= 1.0 || d == 0.0 {
                return (x, y);
            }
            let k = 1.0 + (d * g(1) * std::f32::consts::TAU).sin() * g(0) / 100.0 * (1.0 - d) * 0.5;
            (cx + u * k, cy + v * k)
        }),
        "polar" => {
            let tau = std::f32::consts::TAU;
            if g(0) < 0.5 {
                warp(b, true, |x, y| {
                    let (u, v) = ((x - cx) / cx, (y - cy) / cy);
                    let a = (u.atan2(-v) / tau).rem_euclid(1.0);
                    (a * w, u.hypot(v) * h)
                })
            } else {
                warp(b, true, |x, y| {
                    let a = x / w * tau;
                    (cx + a.sin() * y / h * cx, cy - a.cos() * y / h * cy)
                })
            }
        }
        "lenscorrect" => crate::photo::lens_fix(b, v),
        "wideangle" => crate::photo::wide_angle(b, g(0), g(1), g(2), g(3)),
        "develop" => crate::photo::develop(b, v),
        "mosaic" => {
            let s = g(0).max(2.0) as i32;
            let (gw, gh) = ((b.w as i32 + s - 1) / s, (b.h as i32 + s - 1) / s);
            let mut t = b.plane_like(gw as u32, gh as u32);
            t.rows(|gy, row| {
                let gy = gy as i32;
                for gx in 0..gw {
                    let (mut a, mut n, mut c) = ([0f32; 3], 0f32, 0f32);
                    for y in gy * s..((gy + 1) * s).min(b.h as i32) {
                        for x in gx * s..((gx + 1) * s).min(b.w as i32) {
                            let p = b.px(x, y);
                            (0..3).for_each(|i| a[i] += p[i] * p[3]);
                            n += p[3];
                            c += 1.0;
                        }
                    }
                    row.put(gx as usize, if n <= 0.0 { [0.0; 4] } else { [a[0] / n, a[1] / n, a[2] / n, n / c] });
                }
            });
            per_px(b, |x, y| t.px(x / s, y / s))
        }
        "crystallize" => per_px(b, |x, y| {
            let (c, _, _) = cell(x, y, g(0));
            b.px_clamped(c[0] as i32, c[1] as i32)
        }),
        "pointillize" => per_px(b, |x, y| {
            let (c, d, id) = cell(x, y, g(0));
            let p = b.px_clamped(c[0] as i32, c[1] as i32);
            let r = g(0) * (0.42 + 0.2 * rnd(id.0, id.1, 5));
            let k = (r - d + 0.5).clamp(0.0, 1.0);
            let o = [0usize, 1, 2].map(|i| q(bg[i] + (p[i] - bg[i]) * k));
            [o[0], o[1], o[2], b.px(x, y)[3]]
        }),
        "halftone" => {
            let s = g(0).max(3.0);
            let soft = gaussian(b, s / 3.0);
            let dot = |x: i32, y: i32, deg: f32, ink: &dyn Fn(Px) -> f32| {
                let (sn, cs) = deg.to_radians().sin_cos();
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let (u, v) = ((px * cs + py * sn) / s, (-px * sn + py * cs) / s);
                let (cu, cv) = (u.floor() + 0.5, v.floor() + 0.5);
                let (sx, sy) = ((cu * cs - cv * sn) * s, (cu * sn + cv * cs) * s);
                let r = ink(soft.px_clamped(sx as i32, sy as i32)).clamp(0.0, 1.0).sqrt() * 0.72;
                (((u - cu).hypot(v - cv) - r) * s + 0.5).clamp(0.0, 1.0)
            };
            let bw = g(1) >= 0.5;
            per_px(b, |x, y| {
                let a = b.px(x, y)[3];
                if bw {
                    let v = q(255.0 * dot(x, y, 45.0, &|p| 1.0 - lumaf(p) / 255.0));
                    return [v, v, v, a];
                }
                let c = [(0usize, 15.0), (1, 75.0), (2, 0.0)].map(|(i, d)| q(255.0 * dot(x, y, d, &|p| 1.0 - p[i] / 255.0)));
                [c[0], c[1], c[2], a]
            })
        }
        "emboss" => {
            let a = g(0).to_radians();
            let (dx, dy) = (a.cos() * g(1) / 2.0, -a.sin() * g(1) / 2.0);
            per_px(b, |x, y| {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let (m, n) = (b.sample(fx + dx, fy + dy, true), b.sample(fx - dx, fy - dy, true));
                let c = [0usize, 1, 2].map(|i| q(128.0 + (n[i] - m[i]) * g(2) / 100.0));
                [c[0], c[1], c[2], b.px(x, y)[3]]
            })
        }
        "findedges" => per_px(b, |x, y| {
            let e = sobel(b, x, y);
            [q(255.0 - e[0]), q(255.0 - e[1]), q(255.0 - e[2]), b.px(x, y)[3]]
        }),
        "glowedges" => {
            let s = gaussian(b, g(1));
            per_px(b, |x, y| {
                let e = sobel(&s, x, y).map(|v| q(v * g(0) / 6.0));
                [e[0], e[1], e[2], b.px(x, y)[3]]
            })
        }
        "oilpaint" => oil(b, g(0) as i32, g(1) / 100.0),
        "diffuse" => per_px(b, |x, y| {
            let a = rnd(x, y, 1) * std::f32::consts::TAU;
            let d = rnd(x, y, 2) * g(0);
            b.px_clamped(x + (a.cos() * d).round() as i32, y + (a.sin() * d).round() as i32)
        }),
        "wind" => {
            let dir = if g(1) >= 0.5 { -1 } else { 1 };
            per_px(b, |x, y| {
                let len = (g(0) * rnd(0, y, 3)) as i32;
                let mut o = b.px(x, y);
                let l0 = lumaf(o);
                let mut best = l0 + 8.0;
                let step = (len / 24).max(1);
                let mut d = step;
                while d <= len {
                    let p = b.px_clamped(x + d * dir, y);
                    let l = lumaf(p);
                    let k = 1.0 - d as f32 / (len + 1) as f32;
                    if l0 + (l - l0) * k > best {
                        best = l0 + (l - l0) * k;
                        for i in 0..3 {
                            o[i] = q(b.px(x, y)[i] * (1.0 - k) + p[i] * k);
                        }
                    }
                    d += step;
                }
                o
            })
        }
        "solarize" => map_rgb(b, |c| c.map(|v| if v > 127.5 { 255.0 - v } else { v })),
        "sepia" => {
            let k = g(0) / 100.0;
            map_rgb(b, |c| {
                let s = [
                    0.393 * c[0] + 0.769 * c[1] + 0.189 * c[2],
                    0.349 * c[0] + 0.686 * c[1] + 0.168 * c[2],
                    0.272 * c[0] + 0.534 * c[1] + 0.131 * c[2],
                ];
                [0, 1, 2].map(|i| c[i] + (s[i].min(255.0) - c[i]) * k)
            })
        }
        "clouds" | "diffclouds" => {
            let s = g(0).max(1.0);
            per_px(b, |x, y| {
                let t = fbm(x as f32 / s, y as f32 / s, g(1) as u32);
                let c = [0usize, 1, 2].map(|i| bg[i] + (fg[i] - bg[i]) * t);
                if id == "clouds" {
                    [q(c[0]), q(c[1]), q(c[2]), 255.0]
                } else {
                    let p = b.px(x, y);
                    [q((p[0] - c[0]).abs()), q((p[1] - c[1]).abs()), q((p[2] - c[2]).abs()), p[3]]
                }
            })
        }
        "fibers" => per_px(b, |x, y| {
            let s = g(2) as u32;
            let n = value_noise(x as f32 * g(0) / 16.0, y as f32 / (g(1) * 12.0), s) * 0.6
                + value_noise(x as f32 * g(0) / 8.0, y as f32 / (g(1) * 4.0), s + 7) * 0.4;
            let t = ((n - 0.5) * 1.8 + 0.5).clamp(0.0, 1.0);
            let c = [0usize, 1, 2].map(|i| q(bg[i] + (fg[i] - bg[i]) * t));
            [c[0], c[1], c[2], 255.0]
        }),
        "flare" => {
            let (fx, fy, k) = (w * g(1) / 100.0, h * g(2) / 100.0, g(0) / 100.0);
            let s = w.max(h);
            let ghosts = [(0.6, 0.03, [90.0, 160.0, 255.0]), (1.2, 0.05, [120.0, 255.0, 170.0]), (1.5, 0.025, [255.0, 190.0, 90.0]), (1.9, 0.08, [200.0, 110.0, 255.0])];
            per_px(b, |x, y| {
                let p = b.px(x, y);
                let (px, py) = (x as f32, y as f32);
                let d = (px - fx).hypot(py - fy) / s;
                let a = (py - fy).atan2(px - fx);
                let rays = 0.75 + 0.25 * (a * 9.0).sin() * (a * 5.0 + 1.0).cos();
                let core = (-d * 28.0).exp() * 1.6 + (-d * 6.0).exp() * 0.45 * rays;
                let ring = (-((d - 0.14) * 70.0).powi(2)).exp() * 0.16;
                let mut c = [core * 255.0 + ring * 255.0, core * 235.0 + ring * 150.0, core * 200.0 + ring * 90.0];
                for (t, r, col) in &ghosts {
                    let (gx, gy) = (fx + (cx - fx) * t, fy + (cy - fy) * t);
                    let q = (px - gx).hypot(py - gy) / s;
                    let v = ((r - q) / 0.004).clamp(0.0, 1.0) * (0.08 + 0.12 * (q / r).min(1.0).powi(3));
                    (0..3).for_each(|i| c[i] += col[i] * v);
                }
                let o = [0usize, 1, 2].map(|i| {
                    let l = (c[i] * k).min(255.0);
                    q(255.0 - (255.0 - p[i]) * (255.0 - l) / 255.0)
                });
                [o[0], o[1], o[2], p[3]]
            })
        }
        "vignette" => {
            let (k, m) = (g(0) / 100.0, g(1) / 100.0);
            per_px(b, |x, y| {
                let p = b.px(x, y);
                let d = ((x as f32 - cx) / cx).hypot((y as f32 - cy) / cy) / std::f32::consts::SQRT_2;
                let t = ((d - m * 0.8) / (1.0 - m * 0.8).max(0.05)).clamp(0.0, 1.0);
                let t = t * t * (3.0 - 2.0 * t) * k;
                let c = [0usize, 1, 2].map(|i| {
                    let v = p[i];
                    q(if t < 0.0 { v * (1.0 + t) } else { v + (255.0 - v) * t })
                });
                [c[0], c[1], c[2], p[3]]
            })
        }
        "spotlight" => {
            let (lx, ly, r) = (w * g(2) / 100.0, h * g(3) / 100.0, w.max(h) * g(4) / 100.0);
            per_px(b, |x, y| {
                let p = b.px(x, y);
                let d = ((x as f32 - lx).hypot(y as f32 - ly) / r.max(1.0)).min(1.0);
                let l = g(1) / 100.0 + g(0) / 100.0 * (1.0 - d * d).powi(2);
                [q(p[0] * l), q(p[1] * l), q(p[2] * l), p[3]]
            })
        }
        "highpass" => zip(b, &gaussian(b, g(0)), |a, s| 128.0 + a - s),
        "maximum" => extreme(b, g(0) as usize, true),
        "minimum" => {
            // Nur Farben, sonst würden transparente Ränder die Ebene ausdünnen.
            let o = extreme(b, g(0) as usize, false);
            per_px(b, |x, y| {
                let p = o.px(x, y);
                [p[0], p[1], p[2], b.px(x, y)[3]]
            })
        }
        "offset" => {
            let (dx, dy) = (g(0) as i32, g(1) as i32);
            per_px(b, |x, y| b.px((x - dx).rem_euclid(b.w as i32), (y - dy).rem_euclid(b.h as i32)))
        }
        _ if crate::scene::OWN.contains(&id) => crate::scene::apply(id, b, &g, fg, bg),
        _ => crate::gallery::apply(id, b, &g, fg, bg),
    }
}

/// Dunkelkanalverfahren, vereinfacht.
fn dehaze(b: &PixelBuf, k: f32) -> PixelBuf {
    if k < 0.0 {
        return map_rgb(b, |c| c.map(|v| v + (225.0 - v) * -k * 0.6));
    }
    let dark = Mask { w: b.w, h: b.h, data: b.data.chunks_exact(4).map(|p| p[0].min(p[1]).min(p[2])).collect() };
    let dark = dark.blur((b.w.max(b.h) as f32 * 0.015).max(2.0));
    let mut hist = [0usize; 256];
    dark.data.iter().for_each(|v| hist[*v as usize] += 1);
    let mut acc = 0;
    let air = (0..256).rev().find(|i| {
        acc += hist[*i];
        acc * 200 > dark.data.len()
    });
    let air = (air.unwrap_or(255) as f32).max(120.0);
    per_px(b, |x, y| {
        let t = (1.0 - k * 0.85 * dark.get(x, y) as f32 / air).max(0.2);
        let p = b.px(x, y);
        [q((p[0] - air) / t + air), q((p[1] - air) / t + air), q((p[2] - air) / t + air), p[3]]
    })
}

/// Kuwahara-Filter: vier Viertel um jeden Pixel, das ruhigste gewinnt.
pub(crate) fn oil(b: &PixelBuf, r: i32, shine: f32) -> PixelBuf {
    let r = r.max(1);
    let o = per_px(b, |x, y| {
        let mut best = (f32::MAX, [0f32; 3]);
        for (sx, sy) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
            let (mut s, mut s2, mut n) = ([0f32; 3], 0f32, 0f32);
            let mut m = 0f32;
            for j in 0..=r {
                for i in 0..=r {
                    let p = b.px_clamped(x + i * sx, y + j * sy);
                    let l = lumaf(p);
                    (0..3).for_each(|k| s[k] += p[k]);
                    m += l;
                    s2 += l * l;
                    n += 1.0;
                }
            }
            let var = s2 / n - (m / n).powi(2);
            if var < best.0 {
                best = (var, s.map(|v| v / n));
            }
        }
        [q(best.1[0]), q(best.1[1]), q(best.1[2]), b.px(x, y)[3]]
    });
    if shine <= 0.0 {
        return o;
    }
    let l = Mask::from_luma(&o);
    per_px(b, |x, y| {
        let p = o.px(x, y);
        let d = l.get_or(x - 1, y - 1, 0) as f32 - l.get_or(x + 1, y + 1, 0) as f32;
        let d = d * shine * 0.6;
        [q(p[0] - d), q(p[1] - d), q(p[2] - d), p[3]]
    })
}
