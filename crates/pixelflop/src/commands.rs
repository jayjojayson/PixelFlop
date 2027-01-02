//! Alle Befehle: Namen, Tastenkürzel, Menüs und Ausführung an einer Stelle.

use crate::actions::{Step, note};
use crate::app::App;
use crate::canvas::Act;
use crate::dialogs::{Dialog, LiveOp, Op, ProfileUse};
use crate::doc::{Doc, Grey, Show, Target, full_mask};
use crate::files::Layered;
use crate::lang::{Lang, de, lang, loc, set_lang, t};
use crate::more::Extra;
use crate::system::{Pick, recent, sub};
use crate::theme::{Theme, tk};
use crate::dock::Pane;
use crate::tools::Tool;
use eframe::egui::*;
use pixelflop_core::adjust::{Adjustment, Auto, auto_levels, equalize};
use pixelflop_core::blend::BlendMode;
use pixelflop_core::buffer::{IRect, Mask};

use pixelflop_core::document::{Channel, FillSpec, Layer, LayerKind, LayerMask};
use pixelflop_core::ops::AlignTo;
use pixelflop_core::shape::BoolOp;
use pixelflop_core::{filters, paint, selection, transform};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Modify {
    Feather,
    Grow,
    Shrink,
    Border,
    Smooth,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FillKind {
    Solid,
    Gradient,
    Pattern,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cmd {
    New, Open, Place, Save, SaveAs, SaveLayered(Layered), Export, Print, Batch, Record, PlayAction, Close, CloseAll, Quit, Recent(usize),
    Undo, Redo, Cut, Copy, CopyMerged, Paste, Clear, Fill, FillFg, FillBg, StrokeSel, ContentFill, Transform, Warp, DefinePattern, DefineTip,
    VecReveal, VecFromPath, VecRaster, VecToggle, VecDelete, LinkLayers, Combine(BoolOp),
    LayerFlipH, LayerFlipV, LayerCw, LayerCcw, Layer180, Prefs,
    Adjust(usize), AutoTone, AutoContrast, AutoColor, Equalize, ShadowsHighlights,
    ModeGray, ModeDuotone, ModeRgb, ModeCmyk, ModeLab, ModeMulti, Depth8, Depth16, Depth32, NewSpot, AssignProfile, ConvertProfile, ProofColors, GamutWarning, ProofSetup,
    ImageSize, CanvasSize, RotCw, RotCcw, Rot180, RotAny, FlipH, FlipV, CropSel, Trim, DuplicateDoc,
    NewLayer, ViaCopy, ViaCut, DupLayer, DelLayer, NewGroup, GroupSel, Ungroup, AdjLayer(usize), FillLayer(FillKind),
    Styles, CopyStyle, PasteStyle, ClearStyle, MaskReveal, MaskHide, MaskDelete, MaskApply, MaskInvert, MaskToggle,
    Clip, Rasterize, ToSmart, Merge, MergeVisible, Flatten, Stamp, LayerUp, LayerDown, LayerFront, LayerBack,
    AlignL, AlignCH, AlignR, AlignT, AlignCV, AlignB, DistH, DistV, RenameLayer,
    SelAll, Deselect, Reselect, Inverse, SelMod(Modify), ColorRange, Refine, SelFromLayer, SelFromMask, SaveSel, LoadSel(usize), QuickMask,
    LastFilter, Filter(&'static str),
    ZoomIn, ZoomOut, Fit, Zoom100, Zoom200, Rulers, Grid, Guides, Snap, PixelGrid, NewGuide, ClearGuides, HidePanels, Fullscreen,
    SetTheme(Theme), FollowSystem, Language(Lang),
    Palette, Shortcuts, CheckUpdate, Website, About,
    X(Extra),
}

const C: Modifiers = Modifiers::COMMAND;
const N: Modifiers = Modifiers::NONE;
const S: Modifiers = Modifiers::SHIFT;
fn cs() -> Modifiers {
    Modifiers::COMMAND | Modifiers::SHIFT
}
fn ca() -> Modifiers {
    Modifiers::COMMAND | Modifiers::ALT
}
fn csa() -> Modifiers {
    cs() | Modifiers::ALT
}

impl Cmd {
    pub fn name(self) -> String {
        use Cmd::*;
        let s = match self {
            New => t("Neu …", "New…"),
            Open => t("Öffnen …", "Open…"),
            Place => t("Platzieren …", "Place…"),
            Save => t("Speichern", "Save"),
            SaveAs => t("Speichern unter …", "Save As…"),
            SaveLayered(l) => return l.title(),
            Export => t("Exportieren als …", "Export As…"),
            Print => t("Drucken …", "Print…"),
            Batch => t("Stapelverarbeitung …", "Batch…"),
            Record => t("Aktion aufzeichnen/beenden", "Record/Stop Action"),
            PlayAction => t("Gewählte Aktion abspielen", "Play Selected Action"),
            Close => t("Schließen", "Close"),
            CloseAll => t("Alle schließen", "Close All"),
            Quit => t("PixelFlop beenden", "Quit PixelFlop"),
            Recent(_) => t("Zuletzt verwendet", "Open Recent"),
            Undo => t("Rückgängig", "Undo"),
            Redo => t("Wiederholen", "Redo"),
            Cut => t("Ausschneiden", "Cut"),
            Copy => t("Kopieren", "Copy"),
            CopyMerged => t("Auf eine Ebene reduziert kopieren", "Copy Merged"),
            Paste => t("Einfügen", "Paste"),
            Clear => t("Löschen", "Clear"),
            Fill => t("Fläche füllen …", "Fill…"),
            FillFg => t("Mit Vordergrundfarbe füllen", "Fill with Foreground"),
            FillBg => t("Mit Hintergrundfarbe füllen", "Fill with Background"),
            StrokeSel => t("Kontur füllen …", "Stroke…"),
            ContentFill => t("Inhaltsbasiert füllen", "Content-Aware Fill"),
            Transform => t("Frei transformieren", "Free Transform"),
            Warp => t("Verkrümmen", "Warp"),
            DefinePattern => t("Muster festlegen", "Define Pattern"),
            DefineTip => t("Pinselspitze festlegen", "Define Brush Tip"),
            VecReveal => t("Vektormaske hinzufügen", "Add Vector Mask"),
            VecFromPath => t("Vektormaske aus Pfad", "Vector Mask from Path"),
            VecRaster => t("Vektormaske rastern", "Rasterize Vector Mask"),
            VecToggle => t("Vektormaske aktivieren/deaktivieren", "Enable/Disable Vector Mask"),
            VecDelete => t("Vektormaske löschen", "Delete Vector Mask"),
            LinkLayers => t("Ebenen verknüpfen/lösen", "Link/Unlink Layers"),
            Combine(BoolOp::Add) => t("Formen vereinen", "Unite Shapes"),
            Combine(BoolOp::Subtract) => t("Vordere Form abziehen", "Subtract Front Shape"),
            Combine(BoolOp::Intersect) => t("Schnittmenge der Formen", "Intersect Shapes"),
            Combine(BoolOp::Exclude) => t("Überlappung der Formen ausschließen", "Exclude Overlapping Shapes"),
            LayerFlipH => t("Ebene horizontal spiegeln", "Flip Layer Horizontal"),
            LayerFlipV => t("Ebene vertikal spiegeln", "Flip Layer Vertical"),
            LayerCw => t("Ebene um 90° im Uhrzeigersinn drehen", "Rotate Layer 90° CW"),
            LayerCcw => t("Ebene um 90° gegen den Uhrzeigersinn drehen", "Rotate Layer 90° CCW"),
            Layer180 => t("Ebene um 180° drehen", "Rotate Layer 180°"),
            Prefs => t("Einstellungen …", "Preferences…"),
            Adjust(i) => {
                let n = loc(Adjustment::catalog()[i].name(de()));
                return if i == INVERT { n.into() } else { format!("{n} …") };
            }
            AutoTone => t("Auto-Farbton", "Auto Tone"),
            AutoContrast => t("Auto-Kontrast", "Auto Contrast"),
            AutoColor => t("Auto-Farbe", "Auto Color"),
            Equalize => t("Tonwertangleichung", "Equalize"),
            ShadowsHighlights => t("Tiefen/Lichter …", "Shadows/Highlights…"),
            ModeRgb => t("RGB-Farbe", "RGB Color"),
            ModeCmyk => t("CMYK-Farbe", "CMYK Color"),
            Depth8 => t("8 Bit/Kanal", "8 Bits/Channel"),
            Depth16 => t("16 Bit/Kanal", "16 Bits/Channel"),
            Depth32 => t("32 Bit/Kanal", "32 Bits/Channel"),
            ModeGray => t("Graustufen", "Grayscale"),
            ModeDuotone => t("Duplex …", "Duotone…"),
            ModeLab => t("Lab-Farbe", "Lab Color"),
            ModeMulti => t("Mehrkanal", "Multichannel"),
            NewSpot => t("Neuer Volltonfarbkanal …", "New Spot Channel…"),
            AssignProfile => t("Profil zuweisen …", "Assign Profile…"),
            ConvertProfile => t("In Profil umwandeln …", "Convert to Profile…"),
            ProofColors => t("Farbproof", "Proof Colors"),
            GamutWarning => t("Farbumfang-Warnung", "Gamut Warning"),
            ProofSetup => t("Farbproof einrichten …", "Proof Setup…"),
            ImageSize => t("Bildgröße …", "Image Size…"),
            CanvasSize => t("Arbeitsfläche …", "Canvas Size…"),
            RotCw => t("90° im Uhrzeigersinn", "90° Clockwise"),
            RotCcw => t("90° gegen den Uhrzeigersinn", "90° Counter Clockwise"),
            Rot180 => t("180°", "180°"),
            RotAny => t("Eigener Winkel …", "Arbitrary…"),
            FlipH => t("Horizontal spiegeln", "Flip Horizontal"),
            FlipV => t("Vertikal spiegeln", "Flip Vertical"),
            CropSel => t("Auf Auswahl freistellen", "Crop to Selection"),
            Trim => t("Transparente Ränder entfernen", "Trim Transparent Edges"),
            DuplicateDoc => t("Bild duplizieren", "Duplicate Image"),
            NewLayer => t("Neue Ebene", "New Layer"),
            ViaCopy => t("Ebene durch Kopie", "Layer via Copy"),
            ViaCut => t("Ebene durch Ausschneiden", "Layer via Cut"),
            DupLayer => t("Ebene duplizieren", "Duplicate Layer"),
            DelLayer => t("Ebene löschen", "Delete Layer"),
            NewGroup => t("Neue Gruppe", "New Group"),
            GroupSel => t("Ebenen gruppieren", "Group Layers"),
            Ungroup => t("Gruppierung aufheben", "Ungroup Layers"),
            AdjLayer(i) => return loc(Adjustment::catalog()[i].name(de())).into(),
            FillLayer(FillKind::Solid) => t("Farbfläche", "Solid Color"),
            FillLayer(FillKind::Gradient) => t("Verlauf", "Gradient"),
            FillLayer(FillKind::Pattern) => t("Muster", "Pattern"),
            Styles => t("Ebenenstil …", "Layer Style…"),
            CopyStyle => t("Ebenenstil kopieren", "Copy Layer Style"),
            PasteStyle => t("Ebenenstil einfügen", "Paste Layer Style"),
            ClearStyle => t("Ebenenstil löschen", "Clear Layer Style"),
            MaskReveal => t("Maske hinzufügen: einblenden", "Add Mask: Reveal"),
            MaskHide => t("Maske hinzufügen: ausblenden", "Add Mask: Hide"),
            MaskDelete => t("Maske löschen", "Delete Mask"),
            MaskApply => t("Maske anwenden", "Apply Mask"),
            MaskInvert => t("Maske umkehren", "Invert Mask"),
            MaskToggle => t("Maske aktivieren/deaktivieren", "Enable/Disable Mask"),
            Clip => t("Schnittmaske erstellen/aufheben", "Create/Release Clipping Mask"),
            Rasterize => t("Rastern", "Rasterize"),
            ToSmart => t("In Smartobjekt konvertieren", "Convert to Smart Object"),
            Merge => t("Nach unten zusammenführen", "Merge Down"),
            MergeVisible => t("Sichtbare zusammenführen", "Merge Visible"),
            Flatten => t("Auf Hintergrundebene reduzieren", "Flatten Image"),
            Stamp => t("Sichtbare auf neue Ebene stempeln", "Stamp Visible"),
            LayerUp => t("Schrittweise nach vorne", "Bring Forward"),
            LayerDown => t("Schrittweise nach hinten", "Send Backward"),
            LayerFront => t("In den Vordergrund", "Bring to Front"),
            LayerBack => t("In den Hintergrund", "Send to Back"),
            AlignL => t("Linke Kanten", "Left Edges"),
            AlignCH => t("Horizontale Mitten", "Horizontal Centers"),
            AlignR => t("Rechte Kanten", "Right Edges"),
            AlignT => t("Obere Kanten", "Top Edges"),
            AlignCV => t("Vertikale Mitten", "Vertical Centers"),
            AlignB => t("Untere Kanten", "Bottom Edges"),
            DistH => t("Horizontal verteilen", "Distribute Horizontally"),
            DistV => t("Vertikal verteilen", "Distribute Vertically"),
            RenameLayer => t("Ebene umbenennen", "Rename Layer"),
            SelAll => t("Alles auswählen", "Select All"),
            Deselect => t("Auswahl aufheben", "Deselect"),
            Reselect => t("Erneut auswählen", "Reselect"),
            Inverse => t("Auswahl umkehren", "Inverse"),
            SelMod(Modify::Feather) => t("Weiche Kante …", "Feather…"),
            SelMod(Modify::Grow) => t("Erweitern …", "Expand…"),
            SelMod(Modify::Shrink) => t("Verkleinern …", "Contract…"),
            SelMod(Modify::Border) => t("Rand …", "Border…"),
            SelMod(Modify::Smooth) => t("Abrunden …", "Smooth…"),
            ColorRange => t("Farbbereich …", "Color Range…"),
            Refine => t("Kante verfeinern …", "Refine Edge…"),
            SelFromLayer => t("Aus Ebeneninhalt", "From Layer Contents"),
            SelFromMask => t("Aus Ebenenmaske", "From Layer Mask"),
            SaveSel => t("Auswahl als Kanal speichern", "Save Selection as Channel"),
            LoadSel(_) => t("Auswahl laden", "Load Selection"),
            QuickMask => t("Im Maskierungsmodus bearbeiten", "Edit in Quick Mask Mode"),
            LastFilter => t("Letzter Filter", "Last Filter"),
            Filter(id) => return filters::find(id).map_or(String::new(), |f| format!("{}{}", t(f.de, f.en), if f.params.is_empty() { "" } else { " …" })),
            ZoomIn => t("Einzoomen", "Zoom In"),
            ZoomOut => t("Auszoomen", "Zoom Out"),
            Fit => t("Ganzes Bild", "Fit on Screen"),
            Zoom100 => "100 %",
            Zoom200 => "200 %",
            Rulers => t("Lineale", "Rulers"),
            Grid => t("Raster", "Grid"),
            Guides => t("Hilfslinien", "Guides"),
            Snap => t("Ausrichten", "Snap"),
            PixelGrid => t("Pixelraster", "Pixel Grid"),
            NewGuide => t("Neue Hilfslinie …", "New Guide…"),
            ClearGuides => t("Hilfslinien löschen", "Clear Guides"),
            HidePanels => t("Paneele ein-/ausblenden", "Show/Hide Panels"),
            Fullscreen => t("Vollbild", "Full Screen"),
            SetTheme(th) => return th.name().into(),
            FollowSystem => t("Wie das System", "Follow System"),
            Language(l) => l.name(),
            Palette => t("Befehl suchen …", "Find Command…"),
            Shortcuts => t("Tastenkürzel", "Keyboard Shortcuts"),
            CheckUpdate => t("Nach Updates suchen …", "Check for Updates…"),
            Website => t("PixelFlop auf GitHub", "PixelFlop on GitHub"),
            About => t("Über PixelFlop", "About PixelFlop"),
            X(x) => x.name(),
        };
        s.into()
    }

    pub fn shortcut(self) -> Option<(Modifiers, Key)> {
        crate::custom::own_key(self).unwrap_or_else(|| self.standard())
    }
    fn standard(self) -> Option<(Modifiers, Key)> {
        use Cmd::*;
        Some(match self {
            New => (C, Key::N),
            Open => (C, Key::O),
            Save => (C, Key::S),
            SaveAs => (cs(), Key::S),
            Export => (csa(), Key::S),
            Print => (C, Key::P),
            Close => (C, Key::W),
            CloseAll => (ca(), Key::W),
            Quit => (C, Key::Q),
            Undo => (C, Key::Z),
            Redo => (cs(), Key::Z),
            Cut => (C, Key::X),
            Copy => (C, Key::C),
            CopyMerged => (cs(), Key::C),
            Paste => (C, Key::V),
            Clear => (N, Key::Delete),
            PlayAction => (N, Key::F9),
            Fill => (S, Key::F5),
            FillFg => (Modifiers::ALT, Key::Backspace),
            FillBg => (C, Key::Backspace),
            Transform => (C, Key::T),
            Prefs => (C, Key::K),
            Adjust(LEVELS) => (C, Key::L),
            Adjust(CURVES) => (C, Key::M),
            Adjust(HUE) => (C, Key::U),
            Adjust(BALANCE) => (C, Key::B),
            Adjust(BW) => (csa(), Key::B),
            Adjust(INVERT) => (C, Key::I),
            AutoTone => (cs(), Key::L),
            AutoContrast => (csa(), Key::L),
            AutoColor => (cs(), Key::B),
            ProofColors => (C, Key::Y),
            GamutWarning => (cs(), Key::Y),
            ImageSize => (ca(), Key::I),
            CanvasSize => (ca(), Key::C),
            NewLayer => (cs(), Key::N),
            ViaCopy => (C, Key::J),
            ViaCut => (cs(), Key::J),
            GroupSel => (C, Key::G),
            Ungroup => (cs(), Key::G),
            Clip => (ca(), Key::G),
            Merge => (C, Key::E),
            MergeVisible => (cs(), Key::E),
            Stamp => (csa(), Key::E),
            LayerUp => (C, Key::CloseBracket),
            LayerDown => (C, Key::OpenBracket),
            LayerFront => (cs(), Key::CloseBracket),
            LayerBack => (cs(), Key::OpenBracket),
            SelAll => (C, Key::A),
            Deselect => (C, Key::D),
            Reselect => (cs(), Key::D),
            Inverse => (cs(), Key::I),
            Refine => (ca(), Key::R),
            SelMod(Modify::Feather) => (S, Key::F6),
            QuickMask => (N, Key::Q),
            LastFilter => (ca(), Key::F),
            ZoomIn => (C, Key::Plus),
            ZoomOut => (C, Key::Minus),
            Fit => (C, Key::Num0),
            Zoom100 => (C, Key::Num1),
            Rulers => (C, Key::R),
            Grid => (C, Key::Quote),
            Guides => (C, Key::Semicolon),
            Snap => (cs(), Key::Semicolon),
            HidePanels => (N, Key::Tab),
            Fullscreen => (N, Key::F),
            Palette => (C, Key::F),
            Shortcuts => (N, Key::F1),
            X(x) => return x.shortcut(),
            _ => return None,
        })
    }
    pub fn shortcut_text(self) -> String {
        self.shortcut().map_or(String::new(), |(m, k)| keys_text(m, k))
    }

    /// Alle Befehle ohne Platzhalter, für Suche und Kürzelübersicht.
    pub fn all() -> Vec<Cmd> {
        use Cmd::*;
        let mut v = vec![
            New, Open, Place, Save, SaveAs, SaveLayered(Layered::Psd), SaveLayered(Layered::Psb), SaveLayered(Layered::Tiff), SaveLayered(Layered::Ora), SaveLayered(Layered::Kra), SaveLayered(Layered::Xcf), SaveLayered(Layered::Pdn), SaveLayered(Layered::Exr), Export, Print, Batch, Record, PlayAction, Close, CloseAll, Quit, Undo, Redo, Cut, Copy, CopyMerged, Paste, Clear, Fill, FillFg, FillBg, StrokeSel, ContentFill, Transform, Warp, DefinePattern, DefineTip,
            VecReveal, VecFromPath, VecRaster, VecToggle, VecDelete, LinkLayers, Combine(BoolOp::Add), Combine(BoolOp::Subtract), Combine(BoolOp::Intersect), Combine(BoolOp::Exclude),
            LayerFlipH, LayerFlipV, LayerCw, LayerCcw, Layer180, Prefs, AutoTone, AutoContrast, AutoColor, Equalize, ShadowsHighlights, ModeGray, ModeDuotone, ModeRgb, ModeCmyk, ModeLab, ModeMulti, Depth8, Depth16, Depth32, NewSpot, AssignProfile, ConvertProfile, ProofColors, GamutWarning, ProofSetup, ImageSize, CanvasSize, RotCw, RotCcw, Rot180, RotAny,
            FlipH, FlipV, CropSel, Trim, DuplicateDoc, NewLayer, ViaCopy, ViaCut, DupLayer, DelLayer, NewGroup, GroupSel, Ungroup, FillLayer(FillKind::Solid), FillLayer(FillKind::Gradient),
            FillLayer(FillKind::Pattern), Styles, CopyStyle, PasteStyle, ClearStyle, MaskReveal, MaskHide, MaskDelete, MaskApply, MaskInvert, MaskToggle, Clip, Rasterize, ToSmart, Merge,
            MergeVisible, Flatten, Stamp, LayerUp, LayerDown, LayerFront, LayerBack, AlignL, AlignCH, AlignR, AlignT, AlignCV, AlignB, DistH, DistV, RenameLayer, SelAll, Deselect, Reselect,
            Inverse, SelMod(Modify::Feather), SelMod(Modify::Grow), SelMod(Modify::Shrink), SelMod(Modify::Border), SelMod(Modify::Smooth), ColorRange, Refine, SelFromLayer, SelFromMask,
            SaveSel, QuickMask, LastFilter, ZoomIn, ZoomOut, Fit, Zoom100, Zoom200, Rulers, Grid, Guides, Snap, PixelGrid, NewGuide, ClearGuides, HidePanels, Fullscreen, FollowSystem,
            Palette, Shortcuts, CheckUpdate, Website, About,
        ];
        v.extend((0..LOCAL).map(Adjust));
        v.extend(Extra::ALL.iter().map(|x| X(*x)));
        v.extend((0..=pixelflop_core::smart::StackMode::ALL.len()).map(|i| X(Extra::Stack(i))));
        v.extend((0..Pane::ALL.len()).map(|i| X(Extra::Pane(i))));
        v.extend((0..pixelflop_core::color::Vision::ALL.len()).map(|i| X(Extra::Vision(i))));
        v.extend((0..crate::dock::workspaces().len()).map(|i| X(Extra::Workspace(i))));
        v.extend(Theme::ALL.map(SetTheme));
        v.extend(Lang::ALL.map(Language));
        v.extend(filters::FILTERS.iter().map(|f| Filter(f.id)));
        v
    }
    /// Wirkt sofort und ohne Rückfrage auf das Bild und gehört deshalb als Schritt in eine Aktion.
    pub fn records(self) -> bool {
        use Cmd::*;
        match self {
            Adjust(i) => i == INVERT,
            X(x) => x.records(),
            Filter(id) => filters::find(id).is_some_and(|f| f.params.is_empty()),
            Cut | Copy | CopyMerged | Clear | FillFg | FillBg | ContentFill | LayerFlipH | LayerFlipV | LayerCw | LayerCcw | Layer180 | AutoTone | AutoContrast | AutoColor | Equalize | ModeGray | ModeRgb | ModeCmyk | ModeLab | ModeMulti
            | Depth8 | Depth16 | Depth32 | RotCw | RotCcw | Rot180 | FlipH | FlipV | CropSel | Trim | NewLayer | ViaCopy | ViaCut | DupLayer | DelLayer | NewGroup | GroupSel | Ungroup | AdjLayer(_) | FillLayer(_)
            | PasteStyle | ClearStyle | MaskReveal | MaskHide | MaskDelete | MaskApply | MaskInvert | MaskToggle | Clip | Rasterize | ToSmart | Merge | MergeVisible | Flatten | Stamp | LayerUp | LayerDown
            | LayerFront | LayerBack | AlignL | AlignCH | AlignR | AlignT | AlignCV | AlignB | DistH | DistV | SelAll | Deselect | Reselect | Inverse | SelFromLayer | SelFromMask | SaveSel | LoadSel(_)
            | ClearGuides | VecReveal | VecFromPath | VecRaster | VecToggle | VecDelete | LinkLayers | Combine(_) => true,
            _ => false,
        }
    }
    /// Schreibweise in Aktionsdateien.
    pub fn key(self) -> String {
        format!("{self:?}")
    }
    pub fn from_key(k: &str) -> Option<Cmd> {
        let n = Adjustment::catalog().len();
        Cmd::all().into_iter().chain((0..n).map(Cmd::AdjLayer)).chain((0..32).map(Cmd::LoadSel)).find(|c| c.records() && c.key() == k)
    }
    /// Geht ohne offenes Bild, ergibt aber nur für Bilder Sinn.
    pub fn pictures(self) -> bool {
        use Cmd::*;
        matches!(self, Paste | Rulers | Grid | Guides | Snap | PixelGrid | Batch | Record | Shortcuts)
    }
    pub fn needs_doc(self) -> bool {
        use Cmd::*;
        !matches!(self, X(x) if x.free()) && !matches!(self, New | Open | Batch | Record | Quit | Recent(_) | Prefs | Paste | Rulers | Grid | Guides | Snap | PixelGrid | HidePanels | Fullscreen | SetTheme(_) | FollowSystem | Language(_) | Palette | Shortcuts | CheckUpdate | Website | About)
    }
}

// Plätze in Adjustment::catalog().
const LEVELS: usize = 1;
const CURVES: usize = 2;
const HUE: usize = 5;
const BALANCE: usize = 6;
const BW: usize = 7;
const LOOKUP: usize = 10;
const INVERT: usize = 11;
/// Ab hier gibt es dieselbe Wirkung direkt auf Pixel schon als eigenen Befehl oder Filter.
const LOCAL: usize = 16;

pub fn keys_text(m: Modifiers, k: Key) -> String {
    let mac = cfg!(target_os = "macos");
    let mut s = String::new();
    if mac {
        for (on, c) in [(m.ctrl && !m.command, "⌃"), (m.alt, "⌥"), (m.shift, "⇧"), (m.command, "⌘")] {
            if on {
                s += c;
            }
        }
    } else {
        for (on, c) in [(m.command || m.ctrl, t("Strg+", "Ctrl+")), (m.alt, "Alt+"), (m.shift, t("Umschalt+", "Shift+"))] {
            if on {
                s += c;
            }
        }
    }
    s + match k {
        Key::Plus => "+",
        Key::Minus => "−",
        Key::OpenBracket => "[",
        Key::CloseBracket => "]",
        Key::Quote => "'",
        Key::Semicolon => ";",
        Key::Slash => "/",
        Key::Comma => ",",
        Key::Backspace => if mac { "⌫" } else { t("Rücktaste", "Backspace") },
        Key::Delete => t("Entf", "Del"),
        Key::Tab => "Tab",
        k => k.name(),
    }
}

impl App {
    /// Name eines Befehls, passend zu dem, was er gerade bewirkt.
    pub fn label(&self, c: Cmd) -> String {
        if let (Cmd::Merge, Some(d)) = (c, self.d()) {
            let ids = d.doc.selected_roots();
            if ids.len() > 1 {
                return t("Ebenen zusammenführen", "Merge Layers").into();
            }
            if ids.first().and_then(|i| d.doc.layer(*i)).is_some_and(Layer::is_group) {
                return t("Gruppe zusammenführen", "Merge Group").into();
            }
        }
        c.name()
    }
    /// Tastenkürzel, sofern kein Dialog offen ist.
    pub fn shortcuts(&mut self, ctx: &Context) {
        if self.dialog.is_some() || ctx.any_popup_open() || self.ui.quick.is_some() {
            return;
        }
        if self.pics.on {
            return self.photo_keys(ctx);
        }
        if self.m().is_some() {
            return self.cad_keys(ctx);
        }
        let typing = ctx.text_edit_focused();
        let events = ctx.input(|i| i.events.clone());
        for e in events {
            match e {
                Event::Copy if !typing => self.run(Cmd::Copy),
                Event::Cut if !typing => self.run(Cmd::Cut),
                Event::Paste(_) if !typing => self.paste(None),
                Event::PasteImage(i) if !typing => self.paste(Some(i)),
                Event::Key { key, pressed: true, modifiers, repeat, .. } => self.key(ctx, key, modifiers, repeat, typing),
                _ => {}
            }
        }
    }

    fn key(&mut self, ctx: &Context, key: Key, m: Modifiers, repeat: bool, typing: bool) {
        // Beim Tippen gehören nur Dateibefehle uns.
        if typing && !(m.command && matches!(key, Key::S | Key::N | Key::O | Key::W | Key::Q)) {
            return;
        }
        if self.canvas_key(key, m) {
            return;
        }
        let key = if key == Key::Equals { Key::Plus } else { key };
        let hit = Cmd::all().into_iter().filter(|c| self.shows(*c)).find(|c| c.shortcut().is_some_and(|(cm, k)| k == key && cm.command == m.command && cm.alt == m.alt && (cm.shift == m.shift || k == Key::Plus)));
        if let Some(c) = hit {
            let again = matches!(c, Cmd::Undo | Cmd::Redo | Cmd::ZoomIn | Cmd::ZoomOut | Cmd::LayerUp | Cmd::LayerDown);
            if !repeat || again {
                self.run(c);
            }
            return;
        }
        if m.command {
            return;
        }
        match key {
            Key::X => std::mem::swap(&mut self.fg, &mut self.bg),
            Key::D => (self.fg, self.bg) = ([0, 0, 0, 255], [255; 4]),
            Key::OpenBracket | Key::CloseBracket | Key::OpenCurlyBracket | Key::CloseCurlyBracket if self.tool.has_brush() => {
                let up = matches!(key, Key::CloseBracket | Key::CloseCurlyBracket);
                let b = self.opt.brush_mut(self.tool);
                if m.shift {
                    b.hardness = (b.hardness + if up { 0.25 } else { -0.25 }).clamp(0.0, 1.0);
                } else {
                    let step = if b.size < 10.0 { 1.0 } else if b.size < 50.0 { 5.0 } else if b.size < 200.0 { 10.0 } else { 50.0 };
                    b.size = (b.size + if up { step } else { -step }).clamp(1.0, 3000.0);
                }
            }
            Key::Backspace => self.run(Cmd::Clear),
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown => {
                let s = if m.shift { 10 } else { 1 };
                let d = match key {
                    Key::ArrowLeft => (-s, 0),
                    Key::ArrowRight => (s, 0),
                    Key::ArrowUp => (0, -s),
                    _ => (0, s),
                };
                self.nudge(d.0, d.1);
            }
            _ => {
                if let Some(n) = digit(key) {
                    if !repeat {
                        self.type_opacity(n, ctx.time());
                    }
                } else if !m.alt {
                    self.tool_key(key.name(), m.shift);
                }
            }
        }
    }

    fn tool_key(&mut self, key: &str, cycle: bool) {
        let mut g: Vec<Tool> = self.toolbar().concat();
        // Was nicht in der Leiste steht, bleibt über seine Taste erreichbar.
        g.extend(Tool::ALL.iter().copied().filter(|x| !g.contains(x)).collect::<Vec<_>>());
        g.retain(|x| x.key() == key && self.shows_tool(*x));
        if g.is_empty() {
            return;
        }
        let last = self.group.values().copied().find(|x| g.contains(x)).unwrap_or(g[0]);
        let next = if cycle && g.contains(&self.tool) { g[(g.iter().position(|x| *x == self.tool).unwrap_or(0) + 1) % g.len()] } else { last };
        self.set_tool(next);
    }

    /// Zifferntasten stellen die Deckkraft ein, zwei schnell hintereinander auf ein Prozent genau.
    fn type_opacity(&mut self, n: u32, now: f64) {
        let id = Id::unique("opacity-digits");
        let last: Option<(u32, f64)> = self.ctx.data(|d| d.get_temp(id));
        let v = match last {
            Some((a, at)) if now - at < 0.6 => (a * 10 + n) as f32 / 100.0,
            _ if n == 0 => 1.0,
            _ => n as f32 / 10.0,
        };
        self.ctx.data_mut(|d| d.insert_temp(id, (n, now)));
        if self.tool.paints() {
            self.opt.brush_mut(self.tool).opacity = v.max(0.01);
        } else if matches!(self.tool, Tool::Gradient | Tool::Bucket) {
            self.opt.fill_opacity = v.max(0.01);
        } else {
            self.tweak(t("Deckkraft", "Opacity"), |d| {
                if let Some(l) = d.active_mut() {
                    l.opacity = v;
                }
            });
        }
    }

    pub fn run(&mut self, c: Cmd) {
        self.nested += 1;
        self.execute(c);
        self.nested -= 1;
        if self.nested == 0 && !self.cad.on && !self.pics.on && c.records() && self.d().is_some() && !matches!(self.dialog, Some(Dialog::Tone(_))) {
            if matches!(c, Cmd::FillFg | Cmd::FillBg | Cmd::FillLayer(_)) {
                self.note_colors();
            }
            note(Step::Cmd(c.key()));
        }
    }
    fn execute(&mut self, c: Cmd) {
        use Cmd::*;
        if self.pics_takes(c) || self.cad_takes(c) || c.needs_doc() && self.d().is_none() {
            return;
        }
        // Befehle, die nur die Ansicht betreffen, lassen laufende Modi in Ruhe.
        let quiet = matches!(c, ZoomIn | ZoomOut | Fit | Zoom100 | Zoom200 | Rulers | Grid | Guides | Snap | PixelGrid | HidePanels | Fullscreen | ProofColors | GamutWarning | SetTheme(_) | FollowSystem | Language(_)) || matches!(c, X(x) if x.quiet());
        if !quiet {
            if let (Undo, Some(_)) = (c, &self.xf) {
                self.cancel_transform();
                return;
            }
            self.finish_modes();
            self.act = Act::None;
        }
        let name = self.label(c);
        let name = name.trim_end_matches(['…', ' ']).to_string();
        let (fg, bg) = (self.fg, self.bg);
        match c {
            X(x) => self.extra(x),
            New => self.dialog = Some(Dialog::new_doc(self)),
            Open => self.open_dialog(),
            Place => self.place_dialog(false),
            Save => {
                self.save(self.cur, false);
            }
            SaveAs => {
                self.save(self.cur, true);
            }
            SaveLayered(l) => self.save_layered(l),
            Export => self.dialog = Some(Dialog::export(self)),
            Print => self.print_dialog(),
            Batch => {
                if self.actions.recording.is_none() && !self.actions.playing() && !self.actions.batching() {
                    self.dialog = Some(crate::actions::batch_dialog(self));
                }
            }
            Record => {
                self.record();
                self.show_pane(crate::dock::Pane::Actions);
            }
            PlayAction => self.play(self.actions.sel),
            Close => self.close(self.cur),
            CloseAll => self.close_all(false),
            Quit => self.close_all(true),
            Recent(i) => {
                if let Some(p) = self.set.recent.get(i).cloned() {
                    self.open_path(p);
                }
            }
            Undo | Redo => {
                if let Some(d) = self.dm() {
                    let p = d.hist.pos;
                    if c == Undo && d.hist.can_undo() {
                        d.goto(p - 1);
                    } else if c == Redo && d.hist.can_redo() {
                        d.goto(p + 1);
                    }
                }
            }
            Cut => {
                self.copy(false);
                self.clear_target(&name);
            }
            Copy => self.copy(false),
            CopyMerged => self.copy(true),
            Paste => {
                // Holt die Zwischenablage über das Betriebssystem; die Antwort kommt als Ereignis.
                if self.clip.is_some() && !cfg!(any(target_os = "macos", windows, target_os = "linux")) {
                    self.paste(None);
                } else {
                    self.ctx.send_viewport_cmd(ViewportCommand::RequestPaste);
                }
            }
            Clear => self.clear_target(&name),
            Fill => self.dialog = Some(Dialog::Fill { what: 0, color: fg, opacity: 1.0 }),
            FillFg => self.fill_target(&name, fg, 1.0),
            FillBg => self.fill_target(&name, bg, 1.0),
            StrokeSel => self.dialog = Some(Dialog::Stroke { width: 4.0, color: fg, pos: 2 }),
            ContentFill => self.content_fill(),
            Transform => self.start_transform(),
            LayerFlipH => self.turn_layer([-1.0, 0.0, 0.0, 1.0], &name),
            LayerFlipV => self.turn_layer([1.0, 0.0, 0.0, -1.0], &name),
            LayerCw => self.turn_layer([0.0, 1.0, -1.0, 0.0], &name),
            LayerCcw => self.turn_layer([0.0, -1.0, 1.0, 0.0], &name),
            Layer180 => self.turn_layer([-1.0, 0.0, 0.0, -1.0], &name),
            Prefs => self.open_prefs(self.prefs.page),
            Adjust(i) => {
                let a = Adjustment::catalog().swap_remove(i);
                if i == INVERT {
                    self.adjust_target(&name, &a);
                } else {
                    self.open_live(Op::Adjust(a));
                }
            }
            AutoTone | AutoContrast | AutoColor | Equalize => {
                let mode = match c {
                    AutoTone => Some(Auto::Tone),
                    AutoContrast => Some(Auto::Contrast),
                    AutoColor => Some(Auto::Color),
                    _ => None,
                };
                self.edit_pixels(&name, |d, _| {
                    let Some(l) = d.active_layer().filter(|l| l.is_raster()) else { return false };
                    let sel = d.selection.as_ref().map(|s| s.crop(l.rect(), 0));
                    let a = match mode {
                        Some(m) => auto_levels(&l.pixels, sel.as_ref(), m),
                        None => equalize(&l.pixels, sel.as_ref()),
                    };
                    d.adjust_active(&a)
                });
            }
            ShadowsHighlights => self.open_live(Op::ShadowsHighlights([35.0, 0.0, 30.0])),
            ModeGray | ModeDuotone | ModeRgb | ModeCmyk | ModeLab | ModeMulti => self.change_mode(c),
            Depth8 => self.change_depth(8),
            Depth16 => self.change_depth(16),
            Depth32 => self.change_depth(32),
            NewSpot => self.open_spot(None),
            AssignProfile => self.open_profile(ProfileUse::Assign),
            ConvertProfile => self.open_profile(ProfileUse::Convert),
            ProofSetup => self.open_profile(ProfileUse::Proof),
            ProofColors | GamutWarning => {
                if let Some(d) = self.dm() {
                    if c == ProofColors {
                        d.proofing = !d.proofing;
                        d.gamut &= d.proofing;
                    } else {
                        d.gamut = !d.gamut;
                        d.proofing |= d.gamut;
                    }
                    d.touch_all();
                }
            }
            ImageSize => self.dialog = Dialog::image_size(self),
            CanvasSize => self.dialog = Dialog::canvas_size(self),
            RotCw | RotCcw | Rot180 => {
                let n = match c {
                    RotCw => 1,
                    Rot180 => 2,
                    _ => 3,
                };
                self.edit(&name, |d, _| {
                    d.rotate_quarter(n);
                    true
                });
                self.refit(n % 2 == 1);
            }
            RotAny => self.dialog = Some(Dialog::Rotate { deg: 0.0 }),
            FlipH | FlipV => {
                self.edit(&name, |d, _| {
                    d.flip(c == FlipH);
                    true
                });
            }
            CropSel | Trim => {
                let Some(d) = self.d() else { return };
                let r = if c == CropSel {
                    if d.doc.selection.is_none() { IRect::EMPTY } else { d.doc.selection_bounds() }
                } else {
                    d.comp.flatten(&d.doc).content_bounds()
                };
                if r.is_empty() {
                    self.toast(if c == CropSel { t("Es ist nichts ausgewählt.", "Nothing is selected.") } else { t("Das Bild ist leer.", "The image is empty.") });
                    return;
                }
                self.edit(&name, |d, _| {
                    d.set_canvas(r, false);
                    d.selection = None;
                    true
                });
                self.refit(true);
            }
            DuplicateDoc => {
                if let Some(d) = self.d() {
                    let title = format!("{} {}", d.title.trim_end_matches(".pixelflop").trim_end_matches(".pfp"), t("Kopie", "copy"));
                    let mut n = Doc::new(d.doc.clone(), title, None, &name, self.set.history_steps);
                    n.comp = self.compositor();
                    self.docs.push(n);
                    self.cur = self.docs.len() - 1;
                }
            }
            NewLayer => {
                self.edit(&name, |d, _| {
                    let n = d.next_name(t("Ebene", "Layer"));
                    let mut l = Layer::raster(n, pixelflop_core::buffer::PixelBuf::new(0, 0), 0, 0);
                    l.clip = false;
                    d.insert_above_active(l);
                    true
                });
            }
            ViaCopy | ViaCut => {
                self.edit(&name, |d, _| {
                    let n = match d.active_layer() {
                        Some(l) if d.selection.is_none() => format!("{} {}", l.name, t("Kopie", "copy")),
                        _ => d.next_name(t("Ebene", "Layer")),
                    };
                    d.layer_via(c == ViaCut, &n)
                });
            }
            DupLayer => {
                self.edit(&name, |d, _| {
                    let ids = d.selected_roots();
                    let mut new = vec![];
                    for id in ids {
                        let Some(mut l) = d.layer(id).map(Layer::duplicate) else { continue };
                        l.name = format!("{} {}", l.name, t("Kopie", "copy"));
                        d.active = id;
                        new.push(d.insert_above_active(l));
                    }
                    if let Some(l) = new.last() {
                        d.active = *l;
                    }
                    d.selected = new;
                    !d.selected.is_empty()
                });
            }
            DelLayer => {
                let ok = self.edit(&name, |d, _| {
                    let ids = d.selected_roots();
                    if ids.len() >= d.layers.len() && ids.iter().all(|i| d.layers.iter().any(|l| l.id == *i)) {
                        return false;
                    }
                    for i in &ids {
                        d.remove_layer(*i);
                    }
                    !ids.is_empty()
                });
                if !ok {
                    self.toast(t("Die letzte Ebene bleibt erhalten.", "The last layer has to stay."));
                }
            }
            NewGroup => {
                self.edit(&name, |d, _| {
                    let n = d.next_name(t("Gruppe", "Group"));
                    d.insert_above_active(Layer::group(n, vec![]));
                    true
                });
            }
            GroupSel => {
                self.edit(&name, |d, _| {
                    let n = d.next_name(t("Gruppe", "Group"));
                    d.group_selected(&n).is_some()
                });
            }
            Ungroup => {
                self.edit(&name, |d, _| d.ungroup(d.active));
            }
            AdjLayer(i) => {
                let a = Adjustment::catalog().swap_remove(i);
                self.add_masked(&name, LayerKind::Adjustment(a));
            }
            FillLayer(k) => {
                let def = pixelflop_core::document::LayerStyle::default();
                let f = match k {
                    FillKind::Solid => FillSpec::Solid(fg),
                    FillKind::Gradient => def.gradient.fill,
                    FillKind::Pattern => FillSpec::Pattern { kind: 0, a: fg, b: bg, size: 24.0 },
                };
                self.add_masked(&name, LayerKind::Fill(f));
            }
            Styles => self.dialog = Dialog::style(self),
            CopyStyle => {
                self.style_clip = self.d().and_then(|d| d.doc.active_layer()).and_then(|l| l.style.clone());
                if self.style_clip.is_none() {
                    self.toast(t("Diese Ebene hat keinen Stil.", "This layer has no style."));
                }
            }
            PasteStyle | ClearStyle => {
                let s = if c == PasteStyle { self.style_clip.clone() } else { None };
                if c == PasteStyle && s.is_none() {
                    self.toast(t("Es ist kein Ebenenstil kopiert.", "No layer style has been copied."));
                    return;
                }
                self.edit(&name, |d, _| {
                    for id in d.selected.clone() {
                        if let Some(l) = d.layer_mut(id) {
                            l.style = s.clone();
                        }
                    }
                    true
                });
            }
            MaskReveal | MaskHide => {
                if self.edit(&name, |d, _| d.mask_from_selection(c == MaskReveal)) {
                    if let Some(d) = self.dm() {
                        d.target = Target::Mask;
                    }
                }
            }
            MaskDelete | MaskInvert | MaskToggle => {
                self.edit(&name, |d, _| {
                    let Some(l) = d.active_mut() else { return false };
                    match (c, &mut l.mask) {
                        (MaskDelete, m @ Some(_)) => *m = None,
                        (MaskInvert, Some(m)) => {
                            Arc::make_mut(&mut m.data).invert();
                            m.outside = 255 - m.outside;
                        }
                        (MaskToggle, Some(m)) => m.enabled = !m.enabled,
                        _ => return false,
                    }
                    true
                });
            }
            VecReveal | VecFromPath | VecRaster | VecToggle | VecDelete | LinkLayers | Combine(_) => self.form_cmd(c),
            Warp => self.start_warp(),
            DefinePattern => self.define_pattern(),
            DefineTip => self.define_tip(),
            MaskApply => {
                self.edit(&name, |d, _| d.apply_mask());
            }
            Clip => {
                self.edit(&name, |d, _| {
                    let bottom = d.path_of(d.active).and_then(|p| p.last().copied()) == Some(0);
                    let Some(l) = d.active_mut() else { return false };
                    if bottom && !l.clip {
                        return false;
                    }
                    l.clip = !l.clip;
                    true
                });
            }
            Rasterize => {
                self.edit(&name, |d, cp| {
                    let Some(l) = d.active_layer() else { return false };
                    if l.is_raster() || matches!(l.kind, LayerKind::Adjustment(_)) {
                        return false;
                    }
                    if l.is_group() {
                        return d.merge(cp);
                    }
                    if matches!(l.kind, LayerKind::Fill(_)) {
                        // Füllebenen haben keine eigenen Pixel, sie werden einmal ausgerechnet.
                        let mut one = l.clone();
                        (one.opacity, one.fill, one.visible, one.clip, one.mask, one.style, one.blend) = (1.0, 1.0, true, false, None, None, BlendMode::Normal);
                        one.vector = None;
                        let p = cp.render_layers(d, &[one], d.rect());
                        let Some(l) = d.active_mut() else { return false };
                        l.kind = LayerKind::Raster;
                        l.pixels = Arc::new(p);
                        (l.x, l.y) = (0, 0);
                        return true;
                    }
                    if let Some(l) = d.active_mut() {
                        l.rasterize();
                    }
                    true
                });
            }
            ToSmart => {
                self.edit(&name, |d, cp| d.to_smart(cp));
            }
            Merge => {
                self.edit(&name, |d, cp| d.merge(cp));
            }
            MergeVisible => {
                self.edit(&name, |d, cp| {
                    d.merge_visible(cp, t("Zusammengeführt", "Merged"));
                    true
                });
            }
            Flatten => {
                self.edit(&name, |d, cp| {
                    d.flatten(cp, t("Hintergrund", "Background"));
                    true
                });
            }
            Stamp => {
                self.edit(&name, |d, cp| {
                    d.stamp_visible(cp, t("Sichtbar", "Visible"));
                    true
                });
            }
            LayerUp | LayerDown => {
                self.edit(&name, |d, _| d.reorder(d.active, c == LayerUp));
            }
            LayerFront | LayerBack => {
                self.edit(&name, |d, _| {
                    let mut any = false;
                    while d.reorder(d.active, c == LayerFront) {
                        any = true;
                    }
                    any
                });
            }
            AlignL | AlignCH | AlignR | AlignT | AlignCV | AlignB => {
                let to = match c {
                    AlignL => AlignTo::Left,
                    AlignCH => AlignTo::CenterH,
                    AlignR => AlignTo::Right,
                    AlignT => AlignTo::Top,
                    AlignCV => AlignTo::CenterV,
                    _ => AlignTo::Bottom,
                };
                self.edit(&name, |d, _| d.align(to));
            }
            DistH | DistV => {
                if !self.edit(&name, |d, _| d.distribute(c == DistH)) {
                    self.toast(t("Zum Verteilen mindestens drei Ebenen markieren.", "Select at least three layers to distribute."));
                }
            }
            RenameLayer => {
                if let Some(l) = self.d().and_then(|d| d.doc.active_layer()) {
                    self.ui.rename = Some((l.id, l.name.clone(), true));
                }
            }
            SelAll => {
                self.edit(&name, |d, _| {
                    d.selection = Some(Arc::new(Mask::new(d.width, d.height, 255)));
                    true
                });
            }
            Deselect => {
                self.edit(&name, |d, _| d.selection.take().is_some());
            }
            Reselect => {
                let old = self.d().and_then(|d| d.hist.last_selection(d.doc.width, d.doc.height));
                self.edit(&name, |d, _| {
                    let ok = old.is_some() && d.selection.is_none();
                    if ok {
                        d.selection = old;
                    }
                    ok
                });
            }
            Inverse => {
                self.edit(&name, |d, _| {
                    let mut m = full_mask(d);
                    m.invert();
                    d.selection = (!m.is_blank()).then(|| Arc::new(m));
                    true
                });
            }
            SelMod(m) => {
                if self.need_selection() {
                    self.dialog = Some(Dialog::Modify { kind: m, px: if m == Modify::Border { 10.0 } else { 5.0 } });
                }
            }
            ColorRange => self.dialog = Dialog::color_range(self),
            Refine => {
                if self.need_selection() {
                    self.dialog = Dialog::refine(self);
                }
            }
            SelFromLayer | SelFromMask => {
                let ok = self.edit(&name, |d, _| {
                    let Some(m) = layer_selection(d, d.active, c == SelFromMask) else { return false };
                    d.selection = Some(Arc::new(m));
                    true
                });
                if !ok {
                    self.toast(t("Daraus ergibt sich keine Auswahl.", "That gives no selection."));
                }
            }
            SaveSel => {
                if self.need_selection() {
                    self.edit(&name, |d, _| {
                        let Some(s) = d.selection.clone() else { return false };
                        let n = format!("Alpha {}", d.channels.len() + 1);
                        d.channels.push(Channel { name: n, spot: None, data: s });
                        true
                    });
                }
            }
            LoadSel(i) => {
                self.edit(&name, |d, _| {
                    let Some(m) = d.channels.get(i).map(|c| c.data.clone()) else { return false };
                    d.selection = (!m.is_blank()).then_some(m);
                    true
                });
            }
            QuickMask => {
                if let Some(d) = self.dm() {
                    d.quick = !d.quick;
                    if d.quick {
                        if d.doc.selection.is_none() {
                            d.doc.selection = Some(Arc::new(Mask::new(d.doc.width, d.doc.height, 255)));
                        }
                    } else if d.doc.selection.as_ref().is_some_and(|s| s.data.iter().all(|v| *v == 255)) {
                        d.doc.selection = None;
                    }
                    d.forget_ants();
                    d.retexture();
                    let on = d.quick;
                    if on {
                        self.toast(t("Maskierungsmodus: Schwarz maskiert, Weiß wählt aus. Q beendet.", "Quick mask: black masks, white selects. Q exits."));
                    }
                }
            }
            LastFilter => match self.last_filter.clone() {
                Some((id, v)) => {
                    let n = filters::find(&id).map_or("", |f| t(f.de, f.en));
                    let op = Op::Filter { id, v };
                    self.note_colors();
                    note(Step::Op(op.clone()));
                    self.apply_live(op, n.into());
                }
                None => self.toast(t("Es wurde noch kein Filter benutzt.", "No filter has been used yet.")),
            },
            Filter("develop") => self.extra(Extra::Develop),
            Filter(id) => {
                let Some(f) = filters::find(id) else { return };
                let op = Op::Filter { id: id.into(), v: filters::defaults(f) };
                if f.params.is_empty() {
                    self.last_filter = Some((id.into(), vec![]));
                    self.apply_live(op, name);
                } else {
                    self.open_live(op);
                }
            }
            ZoomIn => self.zoom_step(true),
            ZoomOut => self.zoom_step(false),
            Fit => self.refit(true),
            Zoom100 => self.zoom_to(1.0, None),
            Zoom200 => self.zoom_to(2.0, None),
            Rulers => self.set.rulers = !self.set.rulers,
            Grid => self.set.grid = !self.set.grid,
            Guides => self.set.guides = !self.set.guides,
            Snap => self.set.snap = !self.set.snap,
            PixelGrid => self.set.pixel_grid = !self.set.pixel_grid,
            NewGuide => self.dialog = Some(Dialog::Guide { horizontal: false, pos: 0.0 }),
            ClearGuides => {
                self.edit(&name, |d, _| {
                    let any = !d.guides_h.is_empty() || !d.guides_v.is_empty();
                    d.guides_h.clear();
                    d.guides_v.clear();
                    any
                });
            }
            HidePanels => self.ui.panels_hidden = !self.ui.panels_hidden,
            Fullscreen => {
                let on = self.ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!on));
            }
            SetTheme(th) => self.set_theme(th),
            FollowSystem => {
                self.set.follow_system = !self.set.follow_system;
                self.sync_theme();
                self.set.save();
            }
            Language(l) => {
                set_lang(l);
                self.set.lang = Some(l);
                self.set.save();
            }
            Palette => self.dialog = Some(Dialog::Palette { q: String::new(), sel: 0 }),
            Shortcuts => self.dialog = Some(Dialog::Shortcuts),
            CheckUpdate => self.check_updates(true),
            Website => self.ctx.open_url(OpenUrl::new_tab(format!("https://github.com/{}", pixelflop_update::REPO))),
            About => self.dialog = Some(Dialog::About),
        }
    }

    pub fn need_selection(&mut self) -> bool {
        let ok = self.d().is_some_and(|d| d.doc.selection.is_some());
        if !ok {
            self.toast(t("Dafür braucht es zuerst eine Auswahl.", "This needs a selection first."));
        }
        ok
    }
    /// Neue Einstellungs- oder Füllebene; eine bestehende Auswahl wird zur Maske.
    fn add_masked(&mut self, name: &str, kind: LayerKind) {
        self.edit(name, |d, _| {
            let mut l = Layer::new(name, kind);
            let mut m = LayerMask::new(match d.selection.take() {
                Some(s) => (*s).clone(),
                None => Mask::new(d.width, d.height, 255),
            });
            m.outside = if m.data.data.iter().all(|v| *v == 255) { 255 } else { 0 };
            l.mask = Some(m);
            d.insert_above_active(l);
            true
        });
        if let Some(d) = self.dm() {
            d.target = Target::Mask;
        }
        self.show_pane(crate::dock::Pane::Properties);
    }

    pub fn open_live(&mut self, op: Op) {
        let ok = self.masking() || self.d().and_then(|d| d.doc.active_layer()).is_some_and(|l| !l.lock_pixels && (l.is_raster() && l.pixels.w > 0 || matches!((&op, &l.kind), (Op::Filter { .. } | Op::Gallery(_) | Op::Develop { .. }, LayerKind::Smart(_)))));
        // Renderfilter wie Wolken funktionieren auch auf leeren Ebenen.
        let render = matches!(&op, Op::Filter { id, .. } if filters::find(id).is_some_and(|f| f.group == filters::Group::Render)) && self.d().and_then(|d| d.doc.active_layer()).is_some_and(|l| l.is_raster());
        if !ok && !render {
            self.explain_pixels();
            return;
        }
        self.dialog = Some(Dialog::Live(Box::new(LiveOp::new(op, self))));
    }

    /// Korrektur auf die aktive Ebene oder, wenn gewählt, auf ihre Maske.
    fn adjust_target(&mut self, name: &str, a: &Adjustment) {
        if self.masking() {
            self.edit_mask(name, |m| *m = Mask::from_luma(&pixelflop_core::adjust::apply_to_pixels(&m.to_pixels(), a)));
        } else {
            self.edit_pixels(name, |d, _| d.adjust_active(a));
        }
    }
    /// Wird gerade eine Maske bemalt (Ebenenmaske oder Maskierungsmodus)?
    pub fn masking(&self) -> bool {
        self.d().is_some_and(|d| d.grey().is_some())
    }
    fn edit_mask(&mut self, name: &str, f: impl FnOnce(&mut Mask)) {
        let Some(g) = self.d().and_then(|d| d.grey()) else { return };
        self.edit(name, |d, _| {
            let Some((mut m, ..)) = g.get(d) else { return false };
            f(Arc::make_mut(&mut m));
            g.set(d, Arc::unwrap_or_clone(m))
        });
    }
    pub fn fill_target(&mut self, name: &str, color: [u8; 4], opacity: f32) {
        if let Some((g, (_, x, y))) = self.d().and_then(|d| d.grey().and_then(|g| Some((g, g.get(&d.doc)?)))) {
            let v = pixelflop_core::buffer::luma(color[0], color[1], color[2]);
            let sel = self.d().and_then(|d| if g == Grey::Quick { None } else { d.doc.selection.clone() });
            self.edit_mask(name, |m| {
                let w = m.w.max(1) as usize;
                for (i, p) in m.data.iter_mut().enumerate() {
                    let a = sel.as_ref().map_or(1.0, |s| s.get((i % w) as i32 + x, (i / w) as i32 + y) as f32 / 255.0) * opacity;
                    *p = (*p as f32 + (v as f32 - *p as f32) * a + 0.5) as u8;
                }
            });
            return;
        }
        // Formen und Text werden umgefärbt statt gefüllt.
        let recolor = self.d().and_then(|d| d.doc.active_layer()).is_some_and(|l| matches!(l.kind, LayerKind::Text(_) | LayerKind::Shape(_) | LayerKind::Fill(FillSpec::Solid(_))));
        if recolor {
            self.edit(name, |d, _| {
                let Some(l) = d.active_mut() else { return false };
                match &mut l.kind {
                    LayerKind::Text(s) => {
                        s.color = color;
                        s.spans.iter_mut().for_each(|s| s.look.color = color);
                    }
                    LayerKind::Shape(s) => s.fill = Some(FillSpec::Solid(color)),
                    LayerKind::Fill(f) => *f = FillSpec::Solid(color),
                    _ => return false,
                }
                l.rerender();
                true
            });
            return;
        }
        self.edit_pixels(name, |d, _| d.fill_active(color, opacity));
    }
    fn clear_target(&mut self, name: &str) {
        if self.masking() {
            self.fill_target(name, [0, 0, 0, 255], 1.0);
            return;
        }
        let has_sel = self.d().is_some_and(|d| d.doc.selection.is_some());
        if !has_sel {
            // Ohne Auswahl ist die Ebene selbst gemeint.
            self.run(Cmd::DelLayer);
            return;
        }
        self.edit_pixels(name, |d, _| d.clear_pixels());
    }
    fn content_fill(&mut self) {
        if !self.need_selection() {
            return;
        }
        let Some(d) = self.d() else { return };
        let (uid, id, doc) = (d.uid, d.hist.current().id, d.doc.clone());
        let ok = doc.active_layer().is_some_and(|l| l.is_raster() && !l.lock_pixels && l.pixels.w > 0);
        if !ok {
            self.explain_pixels();
            return;
        }
        let label = t("Inhaltsbasiert füllen", "Content-Aware Fill");
        self.spawn(label, move || {
            let mut n = doc;
            let Some(sel) = n.selection.clone() else { return Box::new(|_| {}) };
            if let Some(l) = n.active_mut() {
                // Etwas über den Rand hinaus, sonst bleibt ein Saum stehen.
                let m = selection::grow(&sel.crop(l.rect(), 0), 2.0);
                l.pixels = Arc::new(paint::content_aware(&l.pixels, &m));
            }
            Box::new(move |a: &mut App| a.replace_doc(uid, id, n, label))
        });
    }
    /// Übernimmt ein im Hintergrund berechnetes Dokument, falls sich inzwischen nichts geändert hat.
    pub fn replace_doc(&mut self, uid: u64, id: u64, n: pixelflop_core::document::Document, name: &str) {
        let Some(d) = self.by_uid(uid) else { return };
        if d.hist.current().id != id {
            self.toast(t("Das Bild wurde inzwischen geändert, das Ergebnis wurde verworfen.", "The image changed meanwhile, the result was discarded."));
            return;
        }
        d.preview = None;
        d.doc = n;
        d.commit(name);
        d.touch_all();
    }

    fn turn_layer(&mut self, m: [f32; 4], name: &str) {
        self.edit(name, |d, _| {
            let ids = d.selected_roots();
            let b = ids.iter().filter_map(|i| d.layer(*i)).fold(IRect::EMPTY, |r, l| r.union(&l.content_bounds()));
            if b.is_empty() {
                return false;
            }
            let (cx, cy) = ((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
            // Bei Vierteldrehungen auf ganze Pixel legen, damit nichts unscharf wird.
            let snap = if m[0] == 0.0 && (b.w() + b.h()) % 2 == 1 { 0.5 } else { 0.0 };
            let h = transform::affine([m[0], m[1], m[2], m[3], cx - m[0] * cx - m[2] * cy + snap, cy - m[1] * cx - m[3] * cy + snap]);
            for i in ids {
                if let Some(l) = d.layer_mut(i) {
                    transform::transform_layer(l, &h);
                }
            }
            true
        });
    }

    pub fn menu_bar(&mut self, ui: &mut Ui) {
        use Cmd::*;
        let all = crate::system::complete();
        if self.pics.on && !all {
            return self.photo_bar_menu(ui);
        }
        if self.m().is_some() && !all {
            return self.cad_menu(ui);
        }
        let _guard = (!all && !self.set.simple).then(|| self.without_gone(ui));
        let (mut go, mut from_ext) = (None, None);
        let mut own_go = None;
        let has = self.d().is_some();
        let toggled = |c: Cmd, s: &App| match c {
            Rulers => Some(s.set.rulers),
            Grid => Some(s.set.grid),
            Guides => Some(s.set.guides),
            Snap => Some(s.set.snap),
            PixelGrid => Some(s.set.pixel_grid),
            QuickMask => Some(s.d().is_some_and(|d| d.quick)),
            Record => Some(s.actions.recording.is_some()),
            ModeGray | ModeDuotone | ModeRgb | ModeCmyk | ModeLab | ModeMulti => Some(s.d().is_some_and(|d| crate::modes::mode_of(c) == d.doc.color.mode && d.doc.color.table.is_none())),
            Depth8 => Some(s.d().is_some_and(|d| d.doc.depth == 8)),
            Depth16 => Some(s.d().is_some_and(|d| d.doc.depth == 16)),
            Depth32 => Some(s.d().is_some_and(|d| d.doc.depth == 32)),
            ProofColors => Some(s.d().is_some_and(|d| d.proofing)),
            GamutWarning => Some(s.d().is_some_and(|d| d.gamut)),
            SetTheme(x) => Some(s.set.theme == x),
            FollowSystem => Some(s.set.follow_system),
            Language(l) => Some(lang() == l),
            X(Extra::Timeline) => Some(s.tl.open),
            X(Extra::Onion) => Some(s.mo.onion.on),
            X(Extra::Simple) => Some(s.set.simple),
            X(Extra::Expert) => Some(!s.set.simple),
            X(x) if s.view_mark(x).is_some() => s.view_mark(x),
            X(Extra::Pane(i)) => Some(!s.ui.panels_hidden && s.pane_shown(Pane::ALL[i])),
            _ => None,
        };
        let wide = |ui: &mut Ui| ui.set_min_width(220.0);
        MenuBar::new().ui(ui, |ui| {
            if self.set.simple && !all {
                self.simple_menus(ui, &toggled, &mut go);
                return;
            }
            sub(ui, t("Datei", "File"), |ui| {
                wide(ui);
                menu_item(ui, New, New.name(), has, None, &mut go);
                menu_item(ui, X(Extra::NewModel), X(Extra::NewModel).name(), has, None, &mut go);
                menu_item(ui, X(Extra::Photos), X(Extra::Photos).name(), has, None, &mut go);
                menu_item(ui, Open, Open.name(), has, None, &mut go);
                ui.add_enabled_ui(!self.set.recent.is_empty(), |ui| sub(ui, t("Zuletzt verwendet", "Open Recent"), |ui| recent(ui, self, &mut go)));
                let mut item = |ui: &mut Ui, c: Cmd| menu_item(ui, c, c.name(), has, None, &mut go);
                sub(ui, t("Bilder einfügen", "Insert Images"), |ui| {
                    for c in [Place, X(Extra::PlaceLinked), X(Extra::OpenSmart), X(Extra::LoadStack)] {
                        item(ui, c);
                    }
                });
                crate::custom::line(ui);
                for c in [Save, SaveAs, X(Extra::SaveCopy), X(Extra::Revert)] {
                    item(ui, c);
                }
                crate::custom::line(ui);
                item(ui, Export);
                ui.add_enabled_ui(has, |ui| {
                    sub(ui, t("Weitere Exporte", "More Exports"), |ui| {
                        for c in [X(Extra::ExportLayer), X(Extra::PdfOut), X(Extra::ExportAnim), X(Extra::ExportFilm), X(Extra::ExportSets)] {
                            item(ui, c);
                        }
                        crate::custom::line(ui);
                        for l in Layered::ALL {
                            item(ui, SaveLayered(l));
                        }
                        item(ui, X(Extra::Package));
                    });
                });
                item(ui, Print);
                crate::custom::line(ui);
                for c in [X(Extra::ToCanvas), X(Extra::ToRelief)] {
                    item(ui, c);
                }
                crate::custom::line(ui);
                sub(ui, t("Viele Bilder", "Many Images"), |ui| {
                    for c in [X(Extra::Output), Batch, X(Extra::Processor), X(Extra::ContactSheet), X(Extra::Panorama), X(Extra::Hdr)] {
                        item(ui, c);
                    }
                });
                sub(ui, t("Automatisieren", "Automate"), |ui| {
                    for c in [Record, PlayAction, X(Extra::Condition), X(Extra::Droplet), X(Extra::Scripts)] {
                        item(ui, c);
                    }
                });
                sub(ui, t("Erweiterungen", "Extensions"), |ui| self.ext_menu(ui, &mut from_ext));
                item(ui, X(Extra::Assistant));
                crate::custom::line(ui);
                item(ui, X(Extra::FileInfo));
                crate::custom::line(ui);
                for c in [Close, X(Extra::CloseOthers), CloseAll] {
                    item(ui, c);
                }
                crate::custom::line(ui);
                item(ui, Quit);
            });
            let me = &*self;
            let mut item = |ui: &mut Ui, c: Cmd| menu_item(ui, c, me.label(c), has, toggled(c, me), &mut go);
            macro_rules! items {
                ($ui:expr, $($c:expr),* $(,)?) => {{ $(item($ui, $c);)* }};
            }
            sub(ui, t("Bearbeiten", "Edit"), |ui| {
                wide(ui);
                items!(ui, Undo, Redo, X(Extra::Fade));
                crate::custom::line(ui);
                items!(ui, Cut, Copy, CopyMerged, Paste);
                sub(ui, t("Einfügen spezial", "Paste Special"), |ui| items!(ui, X(Extra::PasteInPlace), X(Extra::PasteInto), X(Extra::PasteOutside), X(Extra::ClipNew)));
                items!(ui, Clear);
                crate::custom::line(ui);
                items!(ui, Fill, FillFg, FillBg, ContentFill, X(Extra::Carve), StrokeSel, X(Extra::PickScreen));
                sub(ui, t("Mit KI erzeugen", "Generate with AI"), |ui| items!(ui, X(Extra::MakeImage), X(Extra::MakeFill), X(Extra::MakeChange)));
                crate::custom::line(ui);
                items!(ui, Transform, Warp, X(Extra::Puppet), X(Extra::PerspWarp));
                sub(ui, t("Transformieren", "Transform"), |ui| items!(ui, X(Extra::Again), LayerFlipH, LayerFlipV, LayerCw, LayerCcw, Layer180));
                crate::custom::line(ui);
                items!(ui, X(Extra::AutoAlign), X(Extra::AutoBlend));
                crate::custom::line(ui);
                items!(ui, DefineTip, DefinePattern);
                crate::custom::line(ui);
                items!(ui, Palette, X(Extra::LoadPresets), X(Extra::Customize), Prefs);
            });
            sub(ui, t("Bild", "Image"), |ui| {
                wide(ui);
                sub(ui, t("Modus", "Mode"), |ui| {
                    items!(ui, X(Extra::Bitmap), ModeGray, ModeDuotone, X(Extra::Indexed), ModeRgb, ModeCmyk, ModeLab, ModeMulti);
                    crate::custom::line(ui);
                    items!(ui, Depth8, Depth16, Depth32);
                    crate::custom::line(ui);
                    items!(ui, AssignProfile, ConvertProfile);
                    crate::custom::line(ui);
                    items!(ui, X(Extra::ColorTable), X(Extra::Trap));
                });
                sub(ui, t("Korrekturen", "Adjustments"), |ui| {
                    wide(ui);
                    for i in 0..LOCAL {
                        item(ui, Adjust(i));
                        if matches!(i, 4 | LOOKUP) {
                            crate::custom::line(ui);
                        }
                    }
                    crate::custom::line(ui);
                    items!(ui, ShadowsHighlights, X(Extra::MatchColor), Equalize);
                });
                items!(ui, AutoTone, AutoContrast, AutoColor);
                crate::custom::line(ui);
                items!(ui, ImageSize, X(Extra::FitImage), CanvasSize);
                sub(ui, t("Bilddrehung", "Image Rotation"), |ui| items!(ui, RotCw, RotCcw, Rot180, RotAny, FlipH, FlipV));
                items!(ui, CropSel, Trim, X(Extra::RevealAll));
                crate::custom::line(ui);
                items!(ui, DuplicateDoc, X(Extra::ApplyImage), X(Extra::Calculations), X(Extra::SplitChannels), X(Extra::SplitScans));
                crate::custom::line(ui);
                items!(ui, X(Extra::Variables));
                sub(ui, t("Messen", "Measurement"), |ui| items!(ui, X(Extra::Measure), X(Extra::MeasureLog), X(Extra::SetScale)));
                sub(ui, t("Bewegung und Video", "Motion and Video"), |ui| {
                    items!(ui, X(Extra::Timeline), X(Extra::PlayFrames), X(Extra::Onion));
                    crate::custom::line(ui);
                    items!(ui, X(Extra::FramesFromLayers), X(Extra::MotionNew), X(Extra::MotionEnd));
                    crate::custom::line(ui);
                    items!(ui, X(Extra::KeyHere), X(Extra::AddVideo), X(Extra::AddSound), X(Extra::CutClip));
                    crate::custom::line(ui);
                    items!(ui, X(Extra::ExportAnim), X(Extra::ExportFilm));
                });
            });
            sub(ui, t("Ebene", "Layer"), |ui| {
                wide(ui);
                items!(ui, NewLayer);
                sub(ui, t("Neu aus Auswahl", "New from Selection"), |ui| items!(ui, ViaCopy, ViaCut));
                items!(ui, DupLayer, DelLayer, RenameLayer);
                crate::custom::line(ui);
                sub(ui, t("Neue Einstellungsebene", "New Adjustment Layer"), |ui| {
                    for i in 0..Adjustment::catalog().len() {
                        item(ui, AdjLayer(i));
                    }
                });
                sub(ui, t("Neue Füllebene", "New Fill Layer"), |ui| items!(ui, FillLayer(FillKind::Solid), FillLayer(FillKind::Gradient), FillLayer(FillKind::Pattern)));
                sub(ui, t("Ebenenstil", "Layer Style"), |ui| items!(ui, Styles, CopyStyle, PasteStyle, ClearStyle));
                sub(ui, t("Ebenenmaske", "Layer Mask"), |ui| items!(ui, MaskReveal, MaskHide, MaskApply, MaskInvert, MaskToggle, MaskDelete, X(Extra::MaskAlpha)));
                sub(ui, t("Vektormaske", "Vector Mask"), |ui| items!(ui, VecReveal, VecFromPath, VecRaster, VecToggle, VecDelete));
                items!(ui, Clip, LinkLayers);
                crate::custom::line(ui);
                sub(ui, t("Smartobjekt", "Smart Object"), |ui| {
                    items!(ui, ToSmart);
                    crate::custom::line(ui);
                    items!(ui, X(Extra::SmartEdit), X(Extra::SmartReplace), X(Extra::SmartExport));
                    crate::custom::line(ui);
                    items!(ui, X(Extra::SmartRelink), X(Extra::SmartEmbed), X(Extra::LinksUpdate));
                    crate::custom::line(ui);
                    sub(ui, t("Ebenen verrechnen", "Combine Layers"), |ui| {
                        for i in 0..=pixelflop_core::smart::StackMode::ALL.len() {
                            item(ui, X(Extra::Stack(i)));
                        }
                    });
                });
                sub(ui, t("Rahmen", "Frame"), |ui| items!(ui, X(Extra::FrameFrom), X(Extra::FramePlace), X(Extra::FrameCover), X(Extra::FrameContain)));
                items!(ui, Rasterize);
                sub(ui, t("Formen verrechnen", "Combine Shapes"), |ui| items!(ui, Combine(BoolOp::Add), Combine(BoolOp::Subtract), Combine(BoolOp::Intersect), Combine(BoolOp::Exclude)));
                crate::custom::line(ui);
                sub(ui, t("Gruppe", "Group"), |ui| items!(ui, NewGroup, GroupSel, Ungroup));
                sub(ui, t("Sichtbarkeit und Sperre", "Visibility and Lock"), |ui| items!(ui, X(Extra::Hide), X(Extra::Isolate), X(Extra::ShowAll), X(Extra::Lock)));
                sub(ui, t("Ebenenkompositionen", "Layer Comps"), |ui| {
                    item(ui, X(Extra::CompNew));
                    let names: Vec<String> = me.d().map_or(vec![], |d| d.doc.comps.iter().map(|c| c.name.clone()).collect());
                    if !names.is_empty() {
                        crate::custom::line(ui);
                    }
                    for (i, n) in names.iter().enumerate() {
                        sub(ui, n.as_str(), |ui| items!(ui, X(Extra::CompApply(i)), X(Extra::CompUpdate(i)), X(Extra::CompDelete(i))));
                    }
                });
                sub(ui, t("Anordnen", "Arrange"), |ui| items!(ui, LayerFront, LayerUp, LayerDown, LayerBack, X(Extra::Reverse)));
                sub(ui, t("Ausrichten", "Align"), |ui| items!(ui, AlignL, AlignCH, AlignR, AlignT, AlignCV, AlignB, DistH, DistV));
                sub(ui, t("Aufräumen", "Clean Up"), |ui| {
                    items!(ui, X(Extra::DeleteEmpty), X(Extra::DeleteHidden));
                    crate::custom::line(ui);
                    items!(ui, X(Extra::Defringe), X(Extra::MatteBlack), X(Extra::MatteWhite));
                });
                crate::custom::line(ui);
                items!(ui, Merge, MergeVisible, Stamp, Flatten);
                crate::custom::line(ui);
                items!(ui, X(Extra::CopyCss), X(Extra::CopySvg), X(Extra::KeepShape));
            });
            sub(ui, t("Text", "Type"), |ui| {
                wide(ui);
                items!(ui, X(Extra::Styles), X(Extra::Glyphs));
                crate::custom::line(ui);
                items!(ui, X(Extra::OnPath), X(Extra::InShape), X(Extra::Unflow));
                crate::custom::line(ui);
                items!(ui, X(Extra::ToPoint), X(Extra::ToBox), X(Extra::TextShape), X(Extra::TextPath), Rasterize);
                crate::custom::line(ui);
                items!(ui, X(Extra::FindText), X(Extra::Spelling), X(Extra::FixFonts));
                crate::custom::line(ui);
                sub(ui, t("Groß- und Kleinschreibung", "Change Case"), |ui| items!(ui, X(Extra::Upper), X(Extra::Lower), X(Extra::Title)));
                items!(ui, X(Extra::Lorem));
            });
            sub(ui, t("Layout", "Layout"), |ui| {
                wide(ui);
                items!(ui, X(Extra::PageSetup), X(Extra::PageAdd), X(Extra::PageCopy), X(Extra::PageDelete));
                sub(ui, t("Anordnen", "Arrange"), |ui| items!(ui, X(Extra::PageBack), X(Extra::PageOn)));
                crate::custom::line(ui);
                items!(ui, X(Extra::PageNumbers), X(Extra::OnAllPages));
                crate::custom::line(ui);
                items!(ui, X(Extra::Chain), X(Extra::ChainNext), X(Extra::ChainPages), X(Extra::Unchain));
                crate::custom::line(ui);
                items!(ui, X(Extra::TableNew), X(Extra::CodeNew));
                crate::custom::line(ui);
                items!(ui, X(Extra::Templates), X(Extra::PdfOut));
            });
            sub(ui, t("Auswahl", "Select"), |ui| {
                wide(ui);
                items!(ui, SelAll, Deselect, Reselect, Inverse);
                crate::custom::line(ui);
                items!(ui, X(Extra::Subject), X(Extra::Sky), X(Extra::Focus), ColorRange, SelFromLayer, SelFromMask, X(Extra::Luminosity));
                crate::custom::line(ui);
                items!(ui, Refine, X(Extra::Hair));
                sub(ui, t("Auswahl verändern", "Modify"), |ui| items!(ui, SelMod(Modify::Feather), SelMod(Modify::Grow), SelMod(Modify::Shrink), SelMod(Modify::Smooth), SelMod(Modify::Border)));
                items!(ui, X(Extra::Grow), X(Extra::Similar), X(Extra::TransformSel));
                crate::custom::line(ui);
                sub(ui, t("Ebenen", "Layers"), |ui| items!(ui, X(Extra::AllLayers), X(Extra::SameKind), X(Extra::Linked), X(Extra::LayerAbove), X(Extra::LayerBelow)));
                crate::custom::line(ui);
                items!(ui, X(Extra::SelShape), QuickMask, SaveSel);
            });
            sub(ui, t("Filter", "Filter"), |ui| {
                wide(ui);
                items!(ui, LastFilter);
                crate::custom::line(ui);
                items!(ui, X(Extra::Develop), X(Extra::Gallery), Filter("lenscorrect"), Filter("wideangle"), X(Extra::Vanish));
                crate::custom::line(ui);
                for g in filters::Group::ALL {
                    sub(ui, loc(g.name(de())), |ui| {
                        for f in filters::FILTERS.iter().filter(|f| f.group == g && f.id != "develop") {
                            item(ui, Filter(f.id));
                        }
                    });
                }
            });
            sub(ui, t("Ansicht", "View"), |ui| {
                wide(ui);
                items!(ui, ZoomIn, ZoomOut, Fit, X(Extra::FitLayer), Zoom100, Zoom200, X(Extra::PrintSize));
                crate::custom::line(ui);
                sub(ui, t("Ansicht drehen", "Rotate View"), |ui| items!(ui, X(Extra::TurnCw), X(Extra::TurnCcw), X(Extra::MirrorView), X(Extra::TurnReset)));
                items!(ui, X(Extra::Repeat));
                crate::custom::line(ui);
                items!(ui, ProofSetup, ProofColors, GamutWarning);
                sub(ui, t("Farbfehlsichtigkeit", "Color Blindness"), |ui| (0..pixelflop_core::color::Vision::ALL.len()).for_each(|i| item(ui, X(Extra::Vision(i)))));
                crate::custom::line(ui);
                items!(ui, Rulers, Grid, PixelGrid, Guides, Snap, NewGuide, X(Extra::GuideLayout), X(Extra::GuidesLayer), ClearGuides);
                crate::custom::line(ui);
                items!(ui, X(Extra::NextDoc), X(Extra::PrevDoc), HidePanels, Fullscreen);
                crate::custom::line(ui);
                items!(ui, X(Extra::Simple), X(Extra::Expert));
                crate::custom::line(ui);
                sub(ui, t("Theme", "Theme"), |ui| {
                    for th in Theme::ALL {
                        item(ui, SetTheme(th));
                    }
                });
                sub(ui, t("Sprache", "Language"), |ui| {
                    for l in Lang::ALL {
                        item(ui, Language(l));
                    }
                });
            });
            sub(ui, t("Fenster", "Window"), |ui| {
                wide(ui);
                sub(ui, t("Arbeitsbereich", "Workspace"), |ui| {
                    let n = crate::dock::workspaces().len();
                    for i in 0..n {
                        item(ui, X(Extra::Workspace(i)));
                    }
                    let own: Vec<String> = me.set.workspaces.iter().map(|w| w.0.clone()).collect();
                    if !own.is_empty() {
                        crate::custom::line(ui);
                    }
                    for (i, w) in own.iter().enumerate() {
                        menu_item(ui, X(Extra::Workspace(n + i)), w.clone(), has, None, &mut own_go);
                    }
                    crate::custom::line(ui);
                    item(ui, X(Extra::WorkspaceSave));
                    ui.add_enabled_ui(!own.is_empty(), |ui| {
                        sub(ui, t("Arbeitsbereich löschen", "Delete Workspace"), |ui| {
                            for (i, w) in own.iter().enumerate() {
                                menu_item(ui, X(Extra::WorkspaceDelete(i)), w.clone(), has, None, &mut own_go);
                            }
                        });
                    });
                });
                items!(ui, X(Extra::Customize), X(Extra::Timeline));
                sub(ui, t("Bilder anordnen", "Arrange Images"), |ui| {
                    items!(ui, X(Extra::TileOff), X(Extra::TileColumns), X(Extra::TileRows), X(Extra::TileGrid));
                    crate::custom::line(ui);
                    items!(ui, X(Extra::NewWindow), X(Extra::LinkViews));
                });
                crate::custom::line(ui);
                for i in 0..Pane::ALL.len() {
                    item(ui, X(Extra::Pane(i)));
                }
                crate::custom::line(ui);
                items!(ui, HidePanels, X(Extra::NextDoc), X(Extra::PrevDoc));
            });
            sub(ui, t("Hilfe", "Help"), |ui| {
                wide(ui);
                items!(ui, X(Extra::Help), X(Extra::Intro));
                crate::custom::line(ui);
                items!(ui, Palette, Shortcuts, X(Extra::Connect));
                crate::custom::line(ui);
                items!(ui, CheckUpdate, Website, X(Extra::Issues), About);
            });
        });
        if let Some(c) = go.or(own_go).or(from_ext) {
            self.run(c);
        }
    }

    /// Zeigt einen Kanal, eine Maske oder wieder das Bild.
    pub fn show(&mut self, s: Show) {
        if let Some(d) = self.dm() {
            d.show = if d.show == s { Show::Image } else { s };
            match d.show {
                Show::Alpha(i) => d.target = Target::Channel(i),
                _ if matches!(d.target, Target::Channel(_)) => d.target = Target::Pixels,
                _ => {}
            }
            d.touch_all();
        }
    }
}

pub fn menu_item(ui: &mut Ui, c: Cmd, name: String, has: bool, mark: Option<bool>, go: &mut Option<Cmd>) {
    if crate::custom::hidden(c) && !crate::system::complete() {
        return;
    }
    let on = has || !c.needs_doc();
    if crate::system::recording() {
        return crate::system::note(ui, Pick::Main(c), &name, on, mark == Some(true), c.shortcut().and_then(|(m, k)| crate::system::keys(m, k)));
    }
    let mut b = Button::new(name).wrap_mode(TextWrapMode::Extend);
    let k = c.shortcut_text();
    if mark == Some(true) {
        b = b.selected(true);
    }
    if !k.is_empty() {
        b = b.shortcut_text(RichText::new(k).color(tk().muted));
    }
    if ui.add_enabled(on, b).clicked() {
        *go = Some(c);
        ui.close();
    }
}

fn digit(k: Key) -> Option<u32> {
    use Key::*;
    [Num0, Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9].iter().position(|x| *x == k).map(|i| i as u32)
}

/// Auswahl aus Deckkraft oder Maske einer Ebene.
pub fn layer_selection(d: &pixelflop_core::document::Document, id: u64, mask: bool) -> Option<Mask> {
    let l = d.layer(id)?;
    let mut m = Mask::new(d.width, d.height, 0);
    for y in 0..d.height as i32 {
        for x in 0..d.width as i32 {
            let v = if mask { l.mask.as_ref()?.at(x, y) } else { l.pixels.get(x - l.x, y - l.y)[3] };
            m.data[(y as u32 * d.width + x as u32) as usize] = v;
        }
    }
    (!m.is_blank()).then_some(m)
}
