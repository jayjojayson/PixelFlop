//! Werkzeuge, ihre Gruppen in der Werkzeugleiste und ihre Optionen.

use crate::icons::Icon;
use crate::lang::t;
use pixelflop_core::adjust::GradientStop;
use pixelflop_core::document::{GradientKind, StrokePos};
use pixelflop_core::paint::{Brush, Tone};
use pixelflop_core::selection::Combine;
use std::collections::HashMap;

macro_rules! tools {
    ($($name:ident, $icon:ident, $key:literal, $de:literal, $en:literal, $tip_de:literal, $tip_en:literal;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Tool { $($name),* }
        impl Tool {
            pub const ALL: &'static [Tool] = &[$(Tool::$name),*];
            pub fn icon(self) -> Icon { match self { $(Tool::$name => Icon::$icon),* } }
            pub fn key(self) -> &'static str { match self { $(Tool::$name => $key),* } }
            pub fn name(self) -> &'static str { match self { $(Tool::$name => t($de, $en)),* } }
            /// Kurze Bedienhilfe für die Statusleiste.
            pub fn tip(self) -> &'static str { match self { $(Tool::$name => t($tip_de, $tip_en)),* } }
        }
    };
}

tools! {
    Move, Move, "V", "Verschieben", "Move", "Ziehen verschiebt, Alt kopiert, Umschalt hält die Achse, Pfeiltasten rücken pixelweise", "Drag to move, Alt copies, Shift constrains, arrow keys nudge";
    MarqueeRect, MarqueeRect, "M", "Auswahlrechteck", "Rectangular Marquee", "Umschalt addiert, Alt zieht ab, während des Ziehens: Quadrat und Mittelpunkt", "Shift adds, Alt subtracts; while dragging: square and center";
    MarqueeEllipse, MarqueeEllipse, "M", "Auswahlellipse", "Elliptical Marquee", "Umschalt addiert, Alt zieht ab, während des Ziehens: Kreis und Mittelpunkt", "Shift adds, Alt subtracts; while dragging: circle and center";
    MarqueeRow, MarqueeRow, "", "Einzelne Zeile", "Single Row Marquee", "Klick wählt eine Pixelzeile", "Click selects one pixel row";
    MarqueeCol, MarqueeCol, "", "Einzelne Spalte", "Single Column Marquee", "Klick wählt eine Pixelspalte", "Click selects one pixel column";
    Lasso, Lasso, "L", "Lasso", "Lasso", "Freihand um den Bereich ziehen", "Draw freehand around the area";
    LassoPoly, LassoPoly, "L", "Polygon-Lasso", "Polygonal Lasso", "Klicks setzen Ecken, Eingabe oder Doppelklick schließt, Rücktaste löscht die letzte Ecke", "Click corners, Enter or double-click closes, Backspace removes the last one";
    LassoMagnet, LassoMagnet, "L", "Magnetisches Lasso", "Magnetic Lasso", "An einer Kante entlang ziehen, die Linie rastet ein", "Drag along an edge, the line snaps to it";
    QuickSelect, QuickSelect, "W", "Schnellauswahl", "Quick Selection", "Über das Motiv malen, Alt zieht ab", "Paint over the subject, Alt subtracts";
    Wand, Wand, "W", "Zauberstab", "Magic Wand", "Klick wählt ähnliche Farben", "Click selects similar colors";
    Crop, Crop, "C", "Freistellen", "Crop", "Rahmen ziehen, Eingabe übernimmt, Esc verwirft", "Drag the frame, Enter applies, Esc cancels";
    Eyedropper, Eyedropper, "I", "Pipette", "Eyedropper", "Klick setzt die Vordergrundfarbe, Alt die Hintergrundfarbe", "Click sets foreground, Alt sets background";
    Ruler, Ruler, "I", "Lineal", "Ruler", "Strecke ziehen; Werte stehen in der Optionsleiste", "Drag a line; values appear in the options bar";
    SpotHeal, SpotHeal, "J", "Bereichsreparatur", "Spot Healing Brush", "Über den Makel malen, der Inhalt wird aus der Umgebung ergänzt", "Paint over a blemish, content is filled from the surroundings";
    Heal, Heal, "J", "Reparaturpinsel", "Healing Brush", "Alt-Klick setzt die Quelle, dann malen", "Alt-click sets the source, then paint";
    RedEye, RedEye, "J", "Rote Augen", "Red Eye", "Kreis über das Auge ziehen", "Drag a circle over the eye";
    Brush, Brush, "B", "Pinsel", "Brush", "Umschalt-Klick zieht eine Gerade, Alt nimmt Farbe auf, [ und ] ändern die Größe", "Shift-click draws a line, Alt picks color, [ and ] change size";
    Pencil, Pencil, "B", "Buntstift", "Pencil", "Malt harte Pixelkanten", "Paints with hard pixel edges";
    ColorReplace, ColorReplace, "B", "Farbe ersetzen", "Color Replacement", "Ersetzt Farbton und Sättigung, die Helligkeit bleibt", "Replaces hue and saturation, keeps brightness";
    Stamp, Stamp, "S", "Kopierstempel", "Clone Stamp", "Alt-Klick setzt die Quelle, dann malen", "Alt-click sets the source, then paint";
    HistoryBrush, HistoryBrush, "Y", "Protokollpinsel", "History Brush", "Malt den im Protokoll markierten Stand zurück", "Paints back the state marked in the history";
    Eraser, Eraser, "E", "Radiergummi", "Eraser", "Löscht Pixel bis zur Transparenz", "Erases to transparency";
    EraserMagic, EraserMagic, "E", "Magischer Radiergummi", "Magic Eraser", "Klick löscht ähnliche Farben", "Click erases similar colors";
    Gradient, Gradient, "G", "Verlauf", "Gradient", "Vom Anfang zum Ende ziehen, Umschalt rastet auf 45°", "Drag from start to end, Shift snaps to 45°";
    Bucket, Bucket, "G", "Füllwerkzeug", "Paint Bucket", "Klick füllt ähnliche Farben", "Click fills similar colors";
    Blur, Blur, "", "Weichzeichner", "Blur", "Weichzeichnen beim Malen", "Blurs while painting";
    Sharpen, Sharpen, "", "Scharfzeichner", "Sharpen", "Schärfen beim Malen", "Sharpens while painting";
    Smudge, Smudge, "", "Wischfinger", "Smudge", "Verwischt nasse Farbe", "Smears like wet paint";
    Dodge, Dodge, "O", "Abwedler", "Dodge", "Hellt beim Malen auf", "Lightens while painting";
    Burn, Burn, "O", "Nachbelichter", "Burn", "Dunkelt beim Malen ab", "Darkens while painting";
    Sponge, Sponge, "O", "Schwamm", "Sponge", "Ändert die Sättigung beim Malen", "Changes saturation while painting";
    Pen, Pen, "P", "Zeichenstift", "Pen", "Klick setzt Ecken, Ziehen Kurven, der erste Punkt schließt den Pfad", "Click for corners, drag for curves, first point closes the path";
    PenFree, PenFree, "P", "Freiform-Zeichenstift", "Freeform Pen", "Freihand zeichnen, daraus wird ein Pfad", "Draw freehand to create a path";
    PathSelect, PathSelect, "A", "Direktauswahl", "Direct Selection", "Ankerpunkte und Griffe ziehen, Rücktaste löscht", "Drag anchors and handles, Backspace deletes";
    Text, Text, "T", "Text", "Type", "Klick setzt Punkttext, Ziehen einen Absatz, Klick auf Text bearbeitet ihn", "Click for point text, drag for a paragraph, click text to edit";
    ShapeRect, Rect, "U", "Rechteck", "Rectangle", "Umschalt: Quadrat, Alt: aus der Mitte", "Shift: square, Alt: from center";
    ShapeEllipse, Ellipse, "U", "Ellipse", "Ellipse", "Umschalt: Kreis, Alt: aus der Mitte", "Shift: circle, Alt: from center";
    ShapeTriangle, Triangle, "U", "Dreieck", "Triangle", "Umschalt hält die Proportion", "Shift keeps proportions";
    ShapePolygon, Polygon, "U", "Polygon", "Polygon", "Seitenzahl in der Optionsleiste", "Number of sides in the options bar";
    ShapeStar, Star, "U", "Stern", "Star", "Zacken und Tiefe in der Optionsleiste", "Points and depth in the options bar";
    ShapeLine, Line, "U", "Linie", "Line", "Umschalt rastet auf 45°", "Shift snaps to 45°";
    ShapeArrow, Arrow, "U", "Pfeil", "Arrow", "Umschalt hält die Proportion", "Shift keeps proportions";
    ShapeHeart, Heart, "U", "Herz", "Heart", "Umschalt hält die Proportion", "Shift keeps proportions";
    ShapeBubble, Bubble, "U", "Sprechblase", "Speech Bubble", "Umschalt hält die Proportion", "Shift keeps proportions";
    Hand, Hand, "H", "Hand", "Hand", "Ziehen verschiebt die Ansicht, auch mit gedrückter Leertaste", "Drag to pan, also with Space held";
    Zoom, Zoom, "Z", "Zoom", "Zoom", "Klick vergrößert, Alt verkleinert, Ziehen zoomt stufenlos", "Click zooms in, Alt zooms out, drag for continuous zoom";
}

pub const GROUPS: &[&[Tool]] = {
    use Tool::*;
    &[
        &[Move],
        &[MarqueeRect, MarqueeEllipse, MarqueeRow, MarqueeCol],
        &[Lasso, LassoPoly, LassoMagnet],
        &[QuickSelect, Wand],
        &[Crop],
        &[Eyedropper, Ruler],
        &[SpotHeal, Heal, RedEye],
        &[Brush, Pencil, ColorReplace],
        &[Stamp],
        &[HistoryBrush],
        &[Eraser, EraserMagic],
        &[Gradient, Bucket],
        &[Blur, Sharpen, Smudge],
        &[Dodge, Burn, Sponge],
        &[Pen, PenFree],
        &[Text],
        &[PathSelect],
        &[ShapeRect, ShapeEllipse, ShapeTriangle, ShapePolygon, ShapeStar, ShapeLine, ShapeArrow, ShapeHeart, ShapeBubble],
        &[Hand],
        &[Zoom],
    ]
};
/// Nach diesen Gruppen folgt in der Leiste eine Trennlinie.
pub const BREAKS: &[usize] = &[0, 3, 5, 13, 17];

impl Tool {
    pub fn paints(self) -> bool {
        use Tool::*;
        matches!(self, SpotHeal | Heal | Brush | Pencil | ColorReplace | Stamp | HistoryBrush | Eraser | Blur | Sharpen | Smudge | Dodge | Burn | Sponge)
    }
    pub fn has_brush(self) -> bool {
        self.paints() || self == Tool::QuickSelect
    }
    pub fn is_shape(self) -> bool {
        use Tool::*;
        matches!(self, ShapeRect | ShapeEllipse | ShapeTriangle | ShapePolygon | ShapeStar | ShapeLine | ShapeArrow | ShapeHeart | ShapeBubble)
    }
    pub fn selects(self) -> bool {
        use Tool::*;
        matches!(self, MarqueeRect | MarqueeEllipse | MarqueeRow | MarqueeCol | Lasso | LassoPoly | LassoMagnet | QuickSelect | Wand)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MarqueeStyle {
    Free,
    Ratio,
    Fixed,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShapeMode {
    Layer,
    Path,
    Pixels,
}

pub struct ToolOpts {
    brushes: HashMap<Tool, Brush>,
    pub combine: Combine,
    pub feather: f32,
    pub antialias: bool,
    pub marquee: MarqueeStyle,
    pub marquee_size: [f32; 2],
    pub tolerance: u32,
    pub contiguous: bool,
    pub all_layers: bool,
    pub auto_select: bool,
    pub crop_ratio: Option<[f32; 2]>,
    pub crop_delete: bool,
    pub sample: i32,
    pub tone: Tone,
    pub saturate: bool,
    pub aligned: bool,
    pub gradient: Vec<GradientStop>,
    /// Folgt der Verlauf den Farbwählern? 0 fest, 1 Vorder- zu Hintergrund, 2 Vordergrund zu transparent.
    pub gradient_live: u8,
    pub gradient_kind: GradientKind,
    pub gradient_reverse: bool,
    pub gradient_dither: bool,
    pub fill_opacity: f32,
    pub shape_mode: ShapeMode,
    pub shape_fill: Option<[u8; 4]>,
    /// Neue Formen übernehmen die Vordergrundfarbe.
    pub shape_fill_fg: bool,
    pub shape_stroke: Option<[u8; 4]>,
    pub shape_stroke_width: f32,
    pub shape_stroke_pos: StrokePos,
    pub shape_dash: f32,
    pub radius: f32,
    pub sides: u32,
    pub star_points: u32,
    pub star_inner: f32,
}

impl Default for ToolOpts {
    fn default() -> Self {
        let mut brushes = HashMap::new();
        let b = |size: f32, hardness: f32, opacity: f32, flow: f32| Brush { size, hardness, opacity, flow, ..Default::default() };
        brushes.insert(Tool::Brush, b(24.0, 0.8, 1.0, 1.0));
        brushes.insert(Tool::Pencil, b(4.0, 1.0, 1.0, 1.0));
        brushes.insert(Tool::ColorReplace, b(40.0, 0.6, 1.0, 1.0));
        brushes.insert(Tool::Eraser, b(40.0, 0.8, 1.0, 1.0));
        brushes.insert(Tool::Stamp, b(50.0, 0.4, 1.0, 1.0));
        brushes.insert(Tool::Heal, b(40.0, 0.6, 1.0, 1.0));
        brushes.insert(Tool::SpotHeal, b(30.0, 0.8, 1.0, 1.0));
        brushes.insert(Tool::HistoryBrush, b(50.0, 0.4, 1.0, 1.0));
        for t in [Tool::Blur, Tool::Sharpen, Tool::Smudge] {
            brushes.insert(t, b(50.0, 0.3, 0.5, 1.0));
        }
        for t in [Tool::Dodge, Tool::Burn, Tool::Sponge] {
            brushes.insert(t, b(80.0, 0.0, 0.3, 1.0));
        }
        brushes.insert(Tool::QuickSelect, b(30.0, 1.0, 1.0, 1.0));
        Self {
            brushes,
            combine: Combine::Replace,
            feather: 0.0,
            antialias: true,
            marquee: MarqueeStyle::Free,
            marquee_size: [4.0, 3.0],
            tolerance: 32,
            contiguous: true,
            all_layers: false,
            auto_select: true,
            crop_ratio: None,
            crop_delete: false,
            sample: 1,
            tone: Tone::Midtones,
            saturate: true,
            aligned: true,
            gradient: gradient_presets()[0].1.clone(),
            gradient_live: 1,
            gradient_kind: GradientKind::Linear,
            gradient_reverse: false,
            gradient_dither: true,
            fill_opacity: 1.0,
            shape_mode: ShapeMode::Layer,
            shape_fill: Some([79, 140, 255, 255]),
            shape_fill_fg: true,
            shape_stroke: None,
            shape_stroke_width: 4.0,
            shape_stroke_pos: StrokePos::Center,
            shape_dash: 0.0,
            radius: 0.0,
            sides: 6,
            star_points: 5,
            star_inner: 0.45,
        }
    }
}
impl ToolOpts {
    pub fn brush(&self, t: Tool) -> Brush {
        self.brushes.get(&t).cloned().unwrap_or_default()
    }
    pub fn brush_mut(&mut self, t: Tool) -> &mut Brush {
        self.brushes.entry(t).or_default()
    }
}

pub fn gradient_presets() -> Vec<(&'static str, Vec<GradientStop>)> {
    let g = |v: &[(f32, u32)]| v.iter().map(|(p, h)| GradientStop { pos: *p, color: [(h >> 24) as u8, (h >> 16) as u8, (h >> 8) as u8, *h as u8] }).collect();
    vec![
        (t("Marke", "Brand"), g(&[(0.0, 0x22d3eeff), (0.3, 0x4f8cffff), (0.55, 0xa855f7ff), (0.8, 0xf0509aff), (1.0, 0xff9f43ff)])),
        (t("Schwarz, Weiß", "Black, White"), g(&[(0.0, 0x000000ff), (1.0, 0xffffffff)])),
        (t("Abendrot", "Sunset"), g(&[(0.0, 0x1e1b4bff), (0.45, 0xbe185dff), (0.75, 0xf97316ff), (1.0, 0xfde68aff)])),
        (t("Ozean", "Ocean"), g(&[(0.0, 0x082f49ff), (0.5, 0x0891b2ff), (1.0, 0xa5f3fcff)])),
        (t("Wald", "Forest"), g(&[(0.0, 0x14532dff), (0.6, 0x65a30dff), (1.0, 0xfef9c3ff)])),
        (t("Gold", "Gold"), g(&[(0.0, 0x78350fff), (0.35, 0xfbbf24ff), (0.5, 0xfffbebff), (0.65, 0xf59e0bff), (1.0, 0x78350fff)])),
        (t("Chrom", "Chrome"), g(&[(0.0, 0x334155ff), (0.45, 0xe2e8f0ff), (0.5, 0x475569ff), (1.0, 0xf8fafcff)])),
        (t("Regenbogen", "Rainbow"), g(&[(0.0, 0xef4444ff), (0.2, 0xf59e0bff), (0.4, 0x22c55eff), (0.6, 0x06b6d4ff), (0.8, 0x3b82f6ff), (1.0, 0xa855f7ff)])),
        (t("Weiß zu transparent", "White to Transparent"), g(&[(0.0, 0xffffffff), (1.0, 0xffffff00)])),
        (t("Schwarz zu transparent", "Black to Transparent"), g(&[(0.0, 0x000000ff), (1.0, 0x00000000)])),
    ]
}
