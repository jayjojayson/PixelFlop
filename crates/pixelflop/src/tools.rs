//! Werkzeuge, ihre Gruppen in der Werkzeugleiste und ihre Optionen.

use crate::icons::Icon;
use crate::lang::t;
use pixelflop_core::adjust::GradientStop;
use pixelflop_core::document::{GradientKind, StrokePos};
use pixelflop_core::io::flat::Format;
use pixelflop_core::paint::{Art, Brush, Liquify, Sampling, Symmetry, Tone};
use pixelflop_core::selection::Combine;
use pixelflop_core::shape::BoolOp;
use std::collections::HashMap;

macro_rules! tools {
    ($($name:ident, $icon:ident, $key:literal, $de:literal, $en:literal, $tip_de:literal, $tip_en:literal;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
        pub enum Tool { $($name),* }
        impl Tool {
            pub const ALL: &'static [Tool] = &[$(Tool::$name),*];
            pub fn icon(self) -> Icon { match self { $(Tool::$name => Icon::$icon),* } }
            pub fn key(self) -> &'static str { crate::custom::own_tool_key(self).unwrap_or(match self { $(Tool::$name => $key),* }) }
            pub fn name(self) -> &'static str { match self { $(Tool::$name => t($de, $en)),* } }
            /// Kurze Bedienhilfe für die Statusleiste.
            pub fn tip(self) -> &'static str { match self { $(Tool::$name => t($tip_de, $tip_en)),* } }
        }
    };
}

tools! {
    Move, Move, "V", "Verschieben", "Move", "Ziehen verschiebt, Alt kopiert, Umschalt hält die Achse, Pfeiltasten rücken pixelweise", "Drag to move, Alt copies, Shift constrains, arrow keys nudge";
    Artboard, Artboard, "V", "Zeichenfläche", "Artboard", "Ziehen legt eine Zeichenfläche an, Griffe ändern sie, Ziehen in der Mitte verschiebt sie", "Drag to create an artboard, use the handles to resize, drag inside to move";
    Frame, Frame, "K", "Rahmen", "Frame", "Ziehen legt einen Rahmen an, in den ein Bild kommt; Umschalt: gleiche Seiten, Alt: aus der Mitte", "Drag to create a frame that holds an image; Shift: equal sides, Alt: from center";
    MarqueeRect, MarqueeRect, "M", "Auswahlrechteck", "Rectangular Marquee", "Umschalt addiert, Alt zieht ab, während des Ziehens: Quadrat und Mittelpunkt", "Shift adds, Alt subtracts; while dragging: square and center";
    MarqueeEllipse, MarqueeEllipse, "M", "Auswahlellipse", "Elliptical Marquee", "Umschalt addiert, Alt zieht ab, während des Ziehens: Kreis und Mittelpunkt", "Shift adds, Alt subtracts; while dragging: circle and center";
    MarqueeRow, MarqueeRow, "", "Einzelne Zeile", "Single Row Marquee", "Klick wählt eine Pixelzeile", "Click selects one pixel row";
    MarqueeCol, MarqueeCol, "", "Einzelne Spalte", "Single Column Marquee", "Klick wählt eine Pixelspalte", "Click selects one pixel column";
    Lasso, Lasso, "L", "Lasso", "Lasso", "Freihand um den Bereich ziehen", "Draw freehand around the area";
    LassoPoly, LassoPoly, "L", "Polygon-Lasso", "Polygonal Lasso", "Klicks setzen Ecken, Eingabe oder Doppelklick schließt, Rücktaste löscht die letzte Ecke", "Click corners, Enter or double-click closes, Backspace removes the last one";
    LassoMagnet, LassoMagnet, "L", "Magnetisches Lasso", "Magnetic Lasso", "An einer Kante entlang ziehen, die Linie rastet ein", "Drag along an edge, the line snaps to it";
    ObjectSelect, ObjectSelect, "W", "Objektauswahl", "Object Selection", "Rahmen oder Lasso grob um einen Gegenstand ziehen, er wird darin gefunden", "Drag a frame or lasso around an object, it is found inside";
    QuickSelect, QuickSelect, "W", "Schnellauswahl", "Quick Selection", "Über das Motiv malen, Alt zieht ab", "Paint over the subject, Alt subtracts";
    SelectBrush, SelectBrush, "W", "Auswahlpinsel", "Selection Brush", "Malt die Auswahl direkt auf, Alt nimmt weg; Härte und Deckkraft bestimmen die Kante", "Paints the selection directly, Alt removes; hardness and opacity shape the edge";
    Wand, Wand, "W", "Zauberstab", "Magic Wand", "Klick wählt ähnliche Farben", "Click selects similar colors";
    Crop, Crop, "C", "Freistellen", "Crop", "Rahmen ziehen, Eingabe übernimmt, Esc verwirft", "Drag the frame, Enter applies, Esc cancels";
    PerspCrop, PerspCrop, "C", "Perspektivisch freistellen", "Perspective Crop", "Rahmen ziehen, Ecken auf das schräge Motiv setzen, Eingabe entzerrt", "Drag a frame, put the corners on the slanted subject, Enter straightens it";
    Slice, Slice, "C", "Slice", "Slice", "Ziehen legt einen Bereich für den Export an, Rücktaste löscht ihn", "Drag to create an export area, Backspace deletes it";
    Eyedropper, Eyedropper, "I", "Pipette", "Eyedropper", "Klick setzt die Vordergrundfarbe, Alt die Hintergrundfarbe", "Click sets foreground, Alt sets background";
    Sampler, Sampler, "I", "Farbaufnehmer", "Color Sampler", "Klick setzt eine Messstelle, Ziehen verschiebt sie, Alt-Klick entfernt sie; die Werte stehen im Paneel Info", "Click sets a sample point, drag moves it, Alt-click removes it; values appear in the Info panel";
    Ruler, Ruler, "I", "Lineal", "Ruler", "Strecke ziehen; Werte stehen in der Optionsleiste", "Drag a line; values appear in the options bar";
    Note, Note, "I", "Notiz", "Note", "Klick setzt eine Notiz, Ziehen verschiebt sie", "Click to add a note, drag to move it";
    Count, Count, "I", "Zählung", "Count", "Klick zählt eine Stelle, Alt-Klick entfernt sie", "Click counts a spot, Alt-click removes it";
    SpotHeal, SpotHeal, "J", "Bereichsreparatur", "Spot Healing Brush", "Über den Makel malen, der Inhalt wird aus der Umgebung ergänzt", "Paint over a blemish, content is filled from the surroundings";
    Heal, Heal, "J", "Reparaturpinsel", "Healing Brush", "Alt-Klick setzt die Quelle, dann malen", "Alt-click sets the source, then paint";
    Patch, Patch, "J", "Ausbessern", "Patch", "Fehler umkreisen, dann die Auswahl auf eine gute Stelle ziehen", "Circle the flaw, then drag the selection onto a good area";
    ContentMove, ContentMove, "J", "Inhaltsbasiert verschieben", "Content-Aware Move", "Gegenstand umkreisen und an die neue Stelle ziehen, die Lücke wird gefüllt", "Circle an object and drag it to its new place, the gap is filled";
    RedEye, RedEye, "J", "Rote Augen", "Red Eye", "Kreis über das Auge ziehen", "Drag a circle over the eye";
    Brush, Brush, "B", "Pinsel", "Brush", "Umschalt-Klick zieht eine Gerade, Alt nimmt Farbe auf, [ und ] ändern die Größe", "Shift-click draws a line, Alt picks color, [ and ] change size";
    Pencil, Pencil, "B", "Buntstift", "Pencil", "Malt harte Pixelkanten", "Paints with hard pixel edges";
    ColorReplace, ColorReplace, "B", "Farbe ersetzen", "Color Replacement", "Ersetzt Farbton und Sättigung, die Helligkeit bleibt", "Replaces hue and saturation, keeps brightness";
    Mixer, Mixer, "B", "Mischpinsel", "Mixer Brush", "Vermischt die Farbe des Pinsels mit der im Bild", "Mixes the brush color with the colors in the image";
    Correct, Correct, "B", "Korrekturpinsel", "Adjustment Brush", "Malt eine Korrektur ins Bild, Alt nimmt sie wieder weg; die Werte ändert das Paneel Eigenschaften", "Paints an adjustment into the image, Alt removes it; change its values in the Properties panel";
    Stamp, Stamp, "S", "Kopierstempel", "Clone Stamp", "Alt-Klick setzt die Quelle, dann malen", "Alt-click sets the source, then paint";
    PatternStamp, PatternStamp, "S", "Musterstempel", "Pattern Stamp", "Malt mit dem Muster aus der Optionsleiste", "Paints with the pattern from the options bar";
    HistoryBrush, HistoryBrush, "Y", "Protokollpinsel", "History Brush", "Malt den im Protokoll markierten Stand zurück", "Paints back the state marked in the history";
    ArtHistory, ArtHistory, "Y", "Kunstprotokollpinsel", "Art History Brush", "Malt den im Protokoll markierten Stand mit gemalten Strichen zurück", "Paints the state marked in the history with painterly strokes";
    Eraser, Eraser, "E", "Radiergummi", "Eraser", "Löscht Pixel bis zur Transparenz", "Erases to transparency";
    EraserBg, EraserBg, "E", "Hintergrund-Radiergummi", "Background Eraser", "Löscht die Farbe unter der Pinselmitte", "Erases the color under the brush center";
    EraserMagic, EraserMagic, "E", "Magischer Radiergummi", "Magic Eraser", "Klick löscht ähnliche Farben", "Click erases similar colors";
    Gradient, Gradient, "G", "Verlauf", "Gradient", "Vom Anfang zum Ende ziehen, Umschalt rastet auf 45°", "Drag from start to end, Shift snaps to 45°";
    Bucket, Bucket, "G", "Füllwerkzeug", "Paint Bucket", "Klick füllt ähnliche Farben", "Click fills similar colors";
    Blur, Blur, "", "Weichzeichner", "Blur", "Weichzeichnen beim Malen", "Blurs while painting";
    Sharpen, Sharpen, "", "Scharfzeichner", "Sharpen", "Schärfen beim Malen", "Sharpens while painting";
    Smudge, Smudge, "", "Wischfinger", "Smudge", "Verwischt nasse Farbe", "Smears like wet paint";
    Liquify, Liquify, "", "Verflüssigen", "Liquify", "Schiebt, dreht, staucht oder bläht das Bild unter dem Pinsel; eine Auswahl schützt den Rest", "Pushes, twirls, puckers or bloats the image under the brush; a selection protects the rest";
    Dodge, Dodge, "O", "Abwedler", "Dodge", "Hellt beim Malen auf", "Lightens while painting";
    Burn, Burn, "O", "Nachbelichter", "Burn", "Dunkelt beim Malen ab", "Darkens while painting";
    Sponge, Sponge, "O", "Schwamm", "Sponge", "Ändert die Sättigung beim Malen", "Changes saturation while painting";
    Pen, Pen, "P", "Zeichenstift", "Pen", "Klick setzt Ecken, Ziehen Kurven, der erste Punkt schließt den Pfad", "Click for corners, drag for curves, first point closes the path";
    PenCurve, PenCurve, "P", "Kurvenstift", "Curvature Pen", "Klicks setzen Punkte, die Linie rundet sich von selbst; Alt oder Doppelklick macht eine Ecke, Ziehen verschiebt", "Click to add points, the line curves by itself; Alt or double-click makes a corner, drag to move";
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
    ShapeOwn, ShapeOwn, "U", "Eigene Form", "Custom Shape", "Form im Paneel „Formen“ wählen, Umschalt hält die Proportion", "Pick a shape in the Shapes panel, Shift keeps proportions";
    Hand, Hand, "H", "Hand", "Hand", "Ziehen verschiebt die Ansicht, auch mit gedrückter Leertaste", "Drag to pan, also with Space held";
    RotateView, RotateView, "R", "Ansicht drehen", "Rotate View", "Ziehen dreht die Ansicht, Umschalt rastet auf 15°, Doppelklick stellt sie gerade; das Bild bleibt unverändert", "Drag to rotate the view, Shift snaps to 15°, double-click resets it; the image stays unchanged";
    Zoom, Zoom, "Z", "Zoom", "Zoom", "Klick vergrößert, Alt verkleinert, Ziehen zoomt stufenlos", "Click zooms in, Alt zooms out, drag for continuous zoom";
}

pub const GROUPS: &[&[Tool]] = {
    use Tool::*;
    &[
        &[Move, Artboard, Frame],
        &[MarqueeRect, MarqueeEllipse, MarqueeRow, MarqueeCol],
        &[Lasso, LassoPoly, LassoMagnet],
        &[QuickSelect, SelectBrush, ObjectSelect, Wand],
        &[Crop, PerspCrop, Slice],
        &[Eyedropper, Sampler, Ruler, Note, Count],
        &[SpotHeal, Heal, Patch, ContentMove, RedEye],
        &[Brush, Pencil, ColorReplace, Mixer, Correct],
        &[Stamp, PatternStamp],
        &[HistoryBrush, ArtHistory],
        &[Eraser, EraserBg, EraserMagic],
        &[Gradient, Bucket],
        &[Blur, Sharpen, Smudge, Liquify],
        &[Dodge, Burn, Sponge],
        &[Pen, PenCurve, PenFree],
        &[Text],
        &[PathSelect],
        &[ShapeRect, ShapeEllipse, ShapeTriangle, ShapePolygon, ShapeStar, ShapeLine, ShapeArrow, ShapeHeart, ShapeBubble, ShapeOwn],
        &[Hand, RotateView],
        &[Zoom],
    ]
};
/// Name einer Gruppe nach ihrem ersten Werkzeug, für die Einstellungen.
pub fn group_name(x: Tool) -> &'static str {
    match GROUPS.iter().position(|g| g.contains(&x)).unwrap_or(0) {
        0 => t("Verschieben", "Move"),
        1 => t("Auswahlformen", "Selection Shapes"),
        2 => t("Lasso", "Lasso"),
        3 => t("Objekt und Farbe", "Object and Color"),
        4 => t("Zuschneiden", "Cropping"),
        5 => t("Aufnehmen und Messen", "Sample and Measure"),
        6 => t("Reparieren", "Repair"),
        7 => t("Malen", "Paint"),
        8 => t("Stempel", "Stamps"),
        9 => t("Protokoll", "History"),
        10 => t("Radieren", "Erase"),
        11 => t("Füllen", "Fill"),
        12 => t("Schärfe und Form", "Sharpness and Form"),
        13 => t("Licht und Sättigung", "Light and Saturation"),
        14 => t("Pfade zeichnen", "Draw Paths"),
        15 => t("Text", "Type"),
        16 => t("Pfade bearbeiten", "Edit Paths"),
        17 => t("Formen", "Shapes"),
        18 => t("Hand und Drehen", "Hand and Rotate"),
        _ => t("Zoom", "Zoom"),
    }
}
/// Überschriften, unter denen die Gruppen in den Einstellungen stehen, passend zu den Trennlinien der Leiste.
pub fn chapter(x: Tool) -> usize {
    let i = GROUPS.iter().position(|g| g.contains(&x)).unwrap_or(0);
    BREAKS.iter().filter(|b| **b < i).count()
}
pub fn chapter_name(i: usize) -> &'static str {
    match i {
        0 => t("Bewegen", "Arrange"),
        1 => t("Auswahl", "Select"),
        2 => t("Zuschneiden und Messen", "Crop and Measure"),
        3 => t("Malen und Retusche", "Paint and Retouch"),
        4 => t("Pfade, Text und Formen", "Paths, Type and Shapes"),
        _ => t("Ansicht", "View"),
    }
}
/// Nach diesen Gruppen folgt in der Leiste eine Trennlinie.
pub const BREAKS: &[usize] = &[0, 3, 5, 13, 17];

impl Tool {
    pub fn paints(self) -> bool {
        use Tool::*;
        matches!(self, SelectBrush | SpotHeal | Heal | Brush | Pencil | ColorReplace | Mixer | Correct | Stamp | PatternStamp | HistoryBrush | ArtHistory | Eraser | EraserBg | Blur | Sharpen | Smudge | Liquify | Dodge | Burn | Sponge)
    }
    /// Werkzeuge, die Deckung sammeln, können symmetrisch malen.
    pub fn mirrors(self) -> bool {
        use Tool::*;
        matches!(self, SelectBrush | Brush | Pencil | ColorReplace | Correct | PatternStamp | HistoryBrush | Eraser | Dodge | Burn | Sponge)
    }
    pub fn has_brush(self) -> bool {
        self.paints() || self == Tool::QuickSelect
    }
    pub fn is_shape(self) -> bool {
        use Tool::*;
        matches!(self, ShapeRect | ShapeEllipse | ShapeTriangle | ShapePolygon | ShapeStar | ShapeLine | ShapeArrow | ShapeHeart | ShapeBubble | ShapeOwn)
    }
    pub fn selects(self) -> bool {
        use Tool::*;
        matches!(self, MarqueeRect | MarqueeEllipse | MarqueeRow | MarqueeCol | Lasso | LassoPoly | LassoMagnet | QuickSelect | SelectBrush | ObjectSelect | Wand)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum MarqueeStyle {
    Free,
    Ratio,
    Fixed,
}
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ShapeMode {
    Layer,
    Path,
    Pixels,
}

/// Was ein Klick mit dem Füllwerkzeug malt.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum BucketKind {
    #[default]
    Area,
    Rim,
    Both,
}
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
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
    /// Füllwerkzeug: Lücken in Linien bis zu dieser Breite schließen und die Farbe so weit unter die Linien ziehen.
    pub fill_gap: f32,
    pub fill_under: f32,
    pub fill_kind: BucketKind,
    pub fill_rim: f32,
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
    /// Objektauswahl mit Lasso statt Rahmen.
    pub object_lasso: bool,
    /// Ausbessern: Die Auswahl ist die gute Stelle und wird auf den Fehler gezogen.
    pub patch_target: bool,
    /// Inhaltsbasiert verschieben: Der Gegenstand bleibt auch am alten Ort.
    pub move_extend: bool,
    /// Platz in der Mustersammlung.
    pub pattern: usize,
    /// Gewählte Form im Paneel „Formen“, erst die mitgelieferten, dann die eigenen.
    pub figure: usize,
    /// Mischpinsel: Nässe, Farbauftrag und Mischung.
    pub mixer: [f32; 3],
    pub bg_tolerance: f32,
    pub bg_sample: Sampling,
    pub bg_contiguous: bool,
    /// Vordergrundfarbe vor dem Hintergrund-Radiergummi schützen.
    pub bg_protect: bool,
    pub liquify: Liquify,
    pub symmetry: Symmetry,
    /// Zielgröße beim perspektivischen Freistellen, 0 ist automatisch.
    pub persp_size: [f32; 2],
    pub board_color: Option<[u8; 4]>,
    /// Neue Rahmen sind Ellipsen.
    pub frame_round: bool,
    #[serde(skip, default = "png")]
    pub area_format: Format,
    /// Verrechnung neuer Formen und Pfade mit dem Bestehenden.
    pub path_op: Option<BoolOp>,
    /// Welche Korrektur der Korrekturpinsel aufträgt.
    pub correct: usize,
    /// Stempel und Reparaturpinsel folgen der Fläche aus „Fluchtpunkt“.
    pub in_plane: bool,
    /// Drehung in Grad und Größe der Kopie gegenüber ihrer Quelle.
    pub clone_turn: f32,
    pub clone_scale: f32,
    /// Kunstprotokollpinsel: Strichart, Bereich und Toleranz.
    pub art: Art,
    /// Farbfläche, die beim Auswahlpinsel über dem Ausgewählten liegt.
    pub veil: bool,
    pub veil_color: [u8; 4],
    /// Lupe an der Pipette.
    pub loupe: bool,
    /// Der nächste Strich nimmt weg, auch ohne Alt-Taste.
    #[serde(skip)]
    pub erase: bool,
}

fn png() -> Format {
    Format::Png
}

impl Default for ToolOpts {
    fn default() -> Self {
        let mut brushes = HashMap::new();
        let b = |size: f32, hardness: f32, opacity: f32, flow: f32| Brush { size, hardness, opacity, flow, ..Default::default() };
        brushes.insert(Tool::Brush, b(24.0, 0.8, 1.0, 1.0));
        brushes.insert(Tool::Pencil, b(4.0, 1.0, 1.0, 1.0));
        brushes.insert(Tool::ColorReplace, b(40.0, 0.6, 1.0, 1.0));
        brushes.insert(Tool::Correct, b(150.0, 0.2, 1.0, 1.0));
        brushes.insert(Tool::Eraser, b(40.0, 0.8, 1.0, 1.0));
        brushes.insert(Tool::Stamp, b(50.0, 0.4, 1.0, 1.0));
        brushes.insert(Tool::Heal, b(40.0, 0.6, 1.0, 1.0));
        brushes.insert(Tool::PatternStamp, b(80.0, 0.6, 1.0, 1.0));
        brushes.insert(Tool::Mixer, b(40.0, 0.6, 1.0, 1.0));
        brushes.insert(Tool::EraserBg, b(60.0, 1.0, 1.0, 1.0));
        brushes.insert(Tool::SpotHeal, b(30.0, 0.8, 1.0, 1.0));
        brushes.insert(Tool::HistoryBrush, b(50.0, 0.4, 1.0, 1.0));
        brushes.insert(Tool::ArtHistory, b(12.0, 0.6, 0.9, 1.0));
        for t in [Tool::Blur, Tool::Sharpen, Tool::Smudge] {
            brushes.insert(t, b(50.0, 0.3, 0.5, 1.0));
        }
        brushes.insert(Tool::Liquify, b(150.0, 1.0, 0.7, 1.0));
        for t in [Tool::Dodge, Tool::Burn, Tool::Sponge] {
            brushes.insert(t, b(80.0, 0.0, 0.3, 1.0));
        }
        brushes.insert(Tool::SelectBrush, b(60.0, 0.7, 1.0, 1.0));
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
            fill_gap: 0.0,
            fill_under: 0.0,
            fill_kind: BucketKind::Area,
            fill_rim: 4.0,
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
            object_lasso: false,
            patch_target: false,
            move_extend: false,
            pattern: 0,
            figure: 0,
            mixer: [0.5, 0.75, 0.5],
            bg_tolerance: 0.2,
            bg_sample: Sampling::Continuous,
            bg_contiguous: true,
            bg_protect: false,
            liquify: Liquify::Push,
            symmetry: Symmetry::Off,
            persp_size: [0.0; 2],
            board_color: Some([255; 4]),
            frame_round: false,
            area_format: Format::Png,
            path_op: None,
            correct: 0,
            in_plane: false,
            clone_turn: 0.0,
            clone_scale: 1.0,
            art: Art::default(),
            veil: true,
            veil_color: [40, 130, 255, 255],
            loupe: true,
            erase: false,
        }
    }
}
/// Einstellungen der Malwerkzeuge neben der Pinselspitze, wie sie Aktionen festhalten.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PaintSet {
    pub tone: Tone,
    pub saturate: bool,
    pub aligned: bool,
    pub all_layers: bool,
    pub pattern: usize,
    pub mixer: [f32; 3],
    pub bg_tolerance: f32,
    pub bg_sample: Sampling,
    pub bg_contiguous: bool,
    pub bg_protect: bool,
    pub liquify: Liquify,
    pub symmetry: Symmetry,
    pub correct: usize,
    pub clone_turn: f32,
    pub clone_scale: f32,
    pub art: Art,
    /// Auswahl- und Korrekturpinsel nehmen weg, statt aufzutragen.
    pub erase: bool,
}
impl Default for PaintSet {
    fn default() -> Self {
        ToolOpts::default().paint_set()
    }
}
impl ToolOpts {
    pub fn paint_set(&self) -> PaintSet {
        PaintSet {
            tone: self.tone,
            saturate: self.saturate,
            aligned: self.aligned,
            all_layers: self.all_layers,
            pattern: self.pattern,
            mixer: self.mixer,
            bg_tolerance: self.bg_tolerance,
            bg_sample: self.bg_sample,
            bg_contiguous: self.bg_contiguous,
            bg_protect: self.bg_protect,
            liquify: self.liquify,
            symmetry: self.symmetry,
            correct: self.correct,
            clone_turn: self.clone_turn,
            art: self.art,
            clone_scale: self.clone_scale,
            erase: self.erase,
        }
    }
    pub fn use_paint_set(&mut self, s: &PaintSet) {
        (self.tone, self.saturate, self.aligned, self.all_layers, self.pattern) = (s.tone, s.saturate, s.aligned, s.all_layers, s.pattern);
        (self.mixer, self.bg_tolerance, self.bg_sample, self.bg_contiguous, self.bg_protect) = (s.mixer, s.bg_tolerance, s.bg_sample, s.bg_contiguous, s.bg_protect);
        (self.liquify, self.symmetry, self.correct) = (s.liquify, s.symmetry, s.correct);
        (self.clone_turn, self.clone_scale, self.erase) = (s.clone_turn, s.clone_scale, s.erase);
    }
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
