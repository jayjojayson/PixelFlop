//! Weitere Befehle für Ebenen, Auswahl, Text und Ansicht samt ihren kleinen Dialogen.

use crate::actions::{Step, note};
use crate::app::App;
use crate::canvas::Act;
use crate::commands::Cmd;
use crate::dialogs::{Dialog, End, field, footer};
use crate::doc::{Doc, View, plate};
use crate::extras::clean_name;
use crate::files::{file_name, stem, with_ext};
use crate::lang::{de, msg, t};
use crate::panels::layers::blend_combo;
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::blend::BlendMode;
use pixelflop_core::buffer::{IRect, Mask};
use pixelflop_core::color::{Mode, default_for};
use pixelflop_core::document::{Document, Layer, LayerKind, LayerMask};
use pixelflop_core::io::{self, flat, project, write_atomic};
use pixelflop_core::tidy::{GuideGrid, LayerComp, Matte, text_paths};
use pixelflop_core::{segment, transform};
use std::sync::Arc;

macro_rules! extras {
    ($($name:ident, $records:literal, $de:literal, $en:literal;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Extra { $($name,)* CompApply(usize), CompUpdate(usize), CompDelete(usize), Stack(usize), Pane(usize), Workspace(usize), WorkspaceDelete(usize), Vision(usize), Ext(usize) }
        impl Extra {
            pub const ALL: &'static [Extra] = &[$(Extra::$name),*];
            pub fn name(self) -> &'static str {
                match self {
                    $(Extra::$name => t($de, $en),)*
                    Extra::CompApply(_) => t("Ebenenkomposition anwenden", "Apply Layer Comp"),
                    Extra::CompUpdate(_) => t("Ebenenkomposition aktualisieren", "Update Layer Comp"),
                    Extra::CompDelete(_) => t("Ebenenkomposition löschen", "Delete Layer Comp"),
                    Extra::Pane(i) => crate::dock::Pane::ALL.get(i).map_or("", |x| x.name()),
                    Extra::Workspace(i) => crate::dock::workspaces().get(i).copied().unwrap_or(t("Eigener Arbeitsbereich", "Custom Workspace")),
                    Extra::Vision(i) => crate::views::vision_name(i),
                    Extra::WorkspaceDelete(_) => t("Arbeitsbereich löschen", "Delete Workspace"),
                    Extra::Ext(_) => t("Erweiterung ausführen", "Run Extension"),
                    Extra::Stack(i) => match i.checked_sub(1).and_then(|i| pixelflop_core::smart::StackMode::ALL.get(i)) {
                        Some(m) => crate::lang::loc(m.name(de())),
                        None => t("Nicht verrechnen", "Do Not Combine"),
                    },
                }
            }
            /// Wirkt sofort auf das Bild und kann in Aktionen stehen.
            pub fn records(self) -> bool { match self { $(Extra::$name => $records,)* Extra::Stack(_) => true, _ => false } }
        }
    };
}
extras! {
    Revert, false, "Zurück zur letzten Version", "Revert";
    CloseOthers, false, "Andere schließen", "Close Others";
    SaveCopy, false, "Kopie speichern …", "Save a Copy…";
    ExportLayer, false, "Ebene als PNG exportieren …", "Export Layer as PNG…";
    PasteInPlace, false, "An Originalposition einfügen", "Paste in Place";
    PasteInto, false, "In die Auswahl einfügen", "Paste Into";
    PasteOutside, false, "Außerhalb der Auswahl einfügen", "Paste Outside";
    Fade, false, "Letzten Schritt verblassen …", "Fade…";
    Again, false, "Erneut transformieren", "Transform Again";
    RevealAll, true, "Alles einblenden", "Reveal All";
    SplitChannels, false, "Kanäle in Bilder aufteilen", "Split Channels";
    MatchColor, false, "Gleiche Farbe …", "Match Color…";
    Hide, true, "Ebenen ausblenden", "Hide Layers";
    ShowAll, true, "Alle Ebenen einblenden", "Show All Layers";
    Isolate, true, "Nur diese Ebene zeigen", "Show Only This Layer";
    Reverse, true, "Reihenfolge umkehren", "Reverse Order";
    DeleteHidden, true, "Ausgeblendete Ebenen löschen", "Delete Hidden Layers";
    DeleteEmpty, true, "Leere Ebenen löschen", "Delete Empty Layers";
    MaskAlpha, true, "Maske aus Transparenz", "Mask from Transparency";
    Defringe, false, "Rand entfernen …", "Defringe…";
    MatteBlack, true, "Schwarz am Rand entfernen", "Remove Black Matte";
    MatteWhite, true, "Weiß am Rand entfernen", "Remove White Matte";
    Lock, true, "Ebenen sperren/entsperren", "Lock/Unlock Layers";
    CompNew, false, "Neue Ebenenkomposition …", "New Layer Comp…";
    Snapshot, false, "Neuer Schnappschuss", "New Snapshot";
    AllLayers, true, "Alle Ebenen auswählen", "Select All Layers";
    Linked, true, "Verknüpfte Ebenen auswählen", "Select Linked Layers";
    SameKind, true, "Ähnliche Ebenen auswählen", "Select Similar Layers";
    LayerAbove, true, "Ebene darüber auswählen", "Select Layer Above";
    LayerBelow, true, "Ebene darunter auswählen", "Select Layer Below";
    PickScreen, false, "Farbe vom Bildschirm aufnehmen", "Pick Color from Screen";
    Subject, true, "Motiv auswählen", "Select Subject";
    Grow, true, "Auswahl vergrößern", "Grow";
    Similar, true, "Ähnliches auswählen", "Similar";
    TransformSel, false, "Auswahl transformieren", "Transform Selection";
    Luminosity, true, "Aus Helligkeit", "From Luminosity";
    Upper, true, "GROSSBUCHSTABEN", "UPPERCASE";
    Lower, true, "kleinbuchstaben", "lowercase";
    Title, true, "Wortanfänge groß", "Title Case";
    Lorem, true, "Blindtext einfügen", "Insert Lorem Ipsum";
    TextShape, true, "Text in Form umwandeln", "Convert to Shape";
    TextPath, false, "Arbeitspfad aus Text", "Create Work Path";
    GuideLayout, false, "Hilfslinienlayout …", "Guide Layout…";
    GuidesLayer, true, "Hilfslinien aus Ebene", "Guides from Layer";
    FitLayer, false, "Ebene einpassen", "Fit Layer";
    PrintSize, false, "Druckgröße", "Print Size";
    NextDoc, false, "Nächstes Bild", "Next Image";
    PrevDoc, false, "Voriges Bild", "Previous Image";
    Simple, false, "Einfache Anzeige", "Simple View";
    Expert, false, "Expertenanzeige", "Expert View";
    Assistant, false, "Assistent und Befehlszeile", "Assistant and Command Line";
    Help, false, "Hilfe und Beispiele", "Help and Examples";
    Intro, false, "Einführung", "Introduction";
    Connect, false, "KI-App verbinden (MCP) …", "Connect an AI App (MCP)…";
    Scripts, false, "Skripte", "Scripts";
    Extensions, false, "Erweiterungen verwalten …", "Manage Extensions…";
    Develop, false, "Foto entwickeln …", "Develop Photo…";
    Gallery, false, "Filtergalerie …", "Filter Gallery…";
    Carve, false, "Inhaltsbasiert skalieren …", "Content-Aware Scale…";
    Puppet, false, "Formgitter", "Puppet Warp";
    PerspWarp, false, "Perspektivisch verkrümmen", "Perspective Warp";
    Vanish, false, "Fluchtpunkt", "Vanishing Point";
    AutoAlign, false, "Ebenen automatisch ausrichten …", "Auto-Align Layers…";
    AutoBlend, false, "Ebenen automatisch überblenden …", "Auto-Blend Layers…";
    Panorama, false, "Panorama aus Bildern …", "Panorama from Images…";
    Hdr, false, "HDR aus Belichtungsreihe …", "HDR from Exposures…";
    ApplyImage, false, "Bildberechnungen …", "Apply Image…";
    Calculations, false, "Kanalberechnungen …", "Calculations…";
    SplitScans, false, "Fotos aus Scan freistellen und gerade ausrichten", "Crop and Straighten Photos from Scan";
    Sky, true, "Himmel auswählen", "Select Sky";
    Focus, true, "Fokusbereich auswählen", "Select Focus Area";
    Hair, true, "Haare und Fransen verfeinern", "Refine Hair and Fringes";
    Styles, false, "Zeichen- und Absatzformate", "Character and Paragraph Styles";
    Glyphs, false, "Glyphen", "Glyphs";
    FindText, false, "Text suchen und ersetzen …", "Find and Replace Text…";
    Spelling, false, "Rechtschreibung prüfen …", "Check Spelling…";
    OnPath, false, "Text auf Pfad", "Type on Path";
    InShape, false, "Text in Form", "Type in Shape";
    Unflow, true, "Von Pfad oder Form lösen", "Release from Path or Shape";
    ToPoint, true, "In Punkttext umwandeln", "Convert to Point Text";
    ToBox, true, "In Absatztext umwandeln", "Convert to Paragraph Text";
    FixFonts, false, "Fehlende Schriften ersetzen …", "Replace Missing Fonts…";
    SelShape, true, "Auswahl in Form umwandeln", "Convert Selection to Shape";
    KeepShape, false, "Als eigene Form speichern …", "Save as Custom Shape…";
    CopyCss, false, "Als CSS kopieren", "Copy as CSS";
    CopySvg, false, "Als SVG kopieren", "Copy as SVG";
    NewModel, false, "Neues 3D-Modell", "New 3D Model";
    ToRelief, false, "Als 3D-Relief", "As 3D Relief";
    ToCanvas, false, "Als Vorlage im 3D-Bereich", "As Reference in the 3D Area";
    PlaceLinked, false, "Verknüpft platzieren …", "Place Linked…";
    LoadStack, false, "Dateien als Ebenen laden …", "Load Files as Layers…";
    Package, false, "Als Paket sichern …", "Save as Package…";
    SmartEdit, false, "Inhalt bearbeiten", "Edit Contents";
    SmartReplace, false, "Inhalt ersetzen …", "Replace Contents…";
    SmartExport, false, "Inhalt exportieren …", "Export Contents…";
    SmartRelink, false, "Mit Datei verknüpfen …", "Link to File…";
    SmartEmbed, true, "Einbetten", "Embed";
    LinksUpdate, false, "Verknüpfungen aktualisieren", "Update Links";
    FrameFrom, true, "Rahmen aus Ebene", "Frame from Layer";
    FramePlace, false, "Bild in Rahmen einsetzen …", "Place Image in Frame…";
    FrameCover, true, "Rahmen ausfüllen", "Fill Frame";
    FrameContain, true, "Ganz im Rahmen zeigen", "Fit in Frame";
    WorkspaceSave, false, "Arbeitsbereich sichern …", "Save Workspace…";
    Customize, false, "Oberfläche anpassen …", "Customize Interface…";
    LoadPresets, false, "Vorgaben laden …", "Load Presets…";
    TurnCw, false, "Ansicht im Uhrzeigersinn drehen", "Rotate View Clockwise";
    TurnCcw, false, "Ansicht gegen den Uhrzeigersinn drehen", "Rotate View Counterclockwise";
    TurnReset, false, "Ansicht zurücksetzen", "Reset View Rotation";
    MirrorView, false, "Ansicht spiegeln", "Flip View";
    Repeat, false, "Mustervorschau", "Pattern Preview";
    TileOff, false, "Ein Fenster", "Single Window";
    TileColumns, false, "Fenster nebeneinander", "Windows Side by Side";
    TileRows, false, "Fenster untereinander", "Windows Stacked";
    TileGrid, false, "Fenster im Raster", "Windows in a Grid";
    NewWindow, false, "Neues Fenster für dieses Bild", "New Window for This Image";
    LinkViews, false, "Ansichten koppeln", "Link Views";
    Indexed, false, "Indizierte Farben …", "Indexed Color…";
    Bitmap, false, "Bitmap …", "Bitmap…";
    ColorTable, false, "Farbtabelle …", "Color Table…";
    Trap, false, "Überfüllung …", "Trapping…";
    FileInfo, false, "Datei-Informationen …", "File Info…";
    SetScale, false, "Maßstab festlegen …", "Set Measurement Scale…";
    Measure, false, "Messen", "Measure";
    MeasureLog, false, "Messprotokoll …", "Measurement Log…";
    Variables, false, "Variablen und Datensätze …", "Variables and Data Sets…";
    ExportSets, false, "Datensätze exportieren …", "Export Data Sets…";
    Timeline, false, "Zeitleiste", "Timeline";
    FramesFromLayers, true, "Einzelbilder aus Ebenen", "Frames from Layers";
    MotionNew, true, "Bewegung anlegen", "Create Motion";
    MotionEnd, true, "Bewegung auflösen", "Remove Motion";
    KeyHere, true, "Schlüsselbild setzen", "Set Keyframe";
    AddVideo, false, "Video einfügen …", "Add Video…";
    AddSound, false, "Ton einfügen …", "Add Sound…";
    CutClip, true, "Clip an der Marke teilen", "Split Clip at Playhead";
    Onion, false, "Zwiebelhaut", "Onion Skin";
    ExportFilm, false, "Als Video exportieren …", "Export Video…";
    PlayFrames, false, "Bildfolge abspielen", "Play Animation";
    ExportAnim, false, "Bewegtes Bild exportieren …", "Export Animation…";
    Processor, false, "Bildprozessor …", "Image Processor…";
    ContactSheet, false, "Kontaktabzug …", "Contact Sheet…";
    FitImage, false, "Bild einpassen …", "Fit Image…";
    Droplet, false, "Programm zum Daraufziehen …", "Create Droplet…";
    Condition, false, "Bedingten Schritt einfügen …", "Insert Conditional Step…";
    ClipNew, false, "Neues Bild aus Zwischenablage", "New Image from Clipboard";
    OpenSmart, false, "Als Smartobjekt öffnen …", "Open as Smart Object…";
    MakeImage, false, "Bild erzeugen …", "Generate Image…";
    MakeFill, false, "Auswahl mit Beschreibung füllen …", "Fill Selection from Description…";
    Photos, false, "Fotos verwalten", "Manage Photos";
    Issues, false, "Fehler melden und Ideen", "Report Issues and Ideas";
    PicsFolder, false, "Fotoordner öffnen …", "Open Photo Folder…";
    PicsTake, false, "Kamera/Karte übernehmen …", "Import Camera/Card…";
    PicsTwins, false, "Doppelte Fotos finden", "Find Duplicate Photos";
    PicsReload, false, "Ordner neu einlesen", "Reload Folder";
    PicsGrid, false, "Übersicht der Fotos", "Photo Overview";
    PicsSingle, false, "Einzelbild", "Single Photo";
    PicsCompare, false, "Fotos vergleichen", "Compare Photos";
    PicsShow, false, "Diaschau", "Slideshow";
    PicsBefore, false, "Original zeigen", "Show Original";
    PicsSplit, false, "Vorher und nachher teilen", "Split Before and After";
    PicsEdit, false, "Im Bildeditor bearbeiten", "Edit in Image Editor";
    PicsBack, false, "Speichern und zurück zu Fotos", "Save and Return to Photos";
    PicsRename, false, "In Serie umbenennen …", "Batch Rename…";
    PicsOutput, false, "Fotos mit Vorgabe ausgeben …", "Output Photos with Preset…";
    PicsCollect, false, "Zur Sammlung hinzufügen …", "Add to Collection…";
    PicsCopy, false, "Entwicklung kopieren", "Copy Develop Settings";
    PicsPut, false, "Entwicklung einfügen", "Paste Develop Settings";
    PicsPaste, false, "Entwicklung mit Auswahl einfügen …", "Paste Selected Develop Settings…";
    PicsReset, false, "Entwicklung zurücksetzen", "Reset Develop Settings";
    PicsBest, false, "Bestes jeder Serie markieren", "Select Best of Each Series";
    PicsHdr, false, "HDR aus Belichtungsreihe", "HDR from Bracket";
    PicsPano, false, "Panorama aus markierten Fotos", "Panorama from Selected Photos";
    Output, false, "Mit Vorgabe und Wasserzeichen ausgeben …", "Export with Preset and Watermark…";
    CodeNew, false, "QR- oder Strichcode …", "QR Code or Barcode…";
    TableNew, false, "Tabelle …", "Table…";
    Templates, false, "Vorlagen …", "Templates…";
    PageSetup, false, "Seiten einrichten …", "Page Setup…";
    PageAdd, true, "Neue Seite", "New Page";
    PageCopy, true, "Seite duplizieren", "Duplicate Page";
    PageDelete, true, "Seite löschen", "Delete Page";
    PageBack, true, "Seite nach vorn", "Move Page Backward";
    PageOn, true, "Seite nach hinten", "Move Page Forward";
    PageNumbers, true, "Seitenzahlen einfügen", "Insert Page Numbers";
    OnAllPages, true, "Ebene auf alle Seiten setzen", "Put Layer on All Pages";
    Chain, true, "Textrahmen verketten", "Link Text Frames";
    Unchain, true, "Verkettung lösen", "Unlink Text Frames";
    ChainNext, true, "Text im nächsten Rahmen fortsetzen", "Continue Text in Next Frame";
    ChainPages, true, "Text auf neuen Seiten fortsetzen", "Continue Text on New Pages";
    PdfOut, false, "Für den Druck als PDF ausgeben …", "Export PDF for Printing…";
    MakeChange, false, "Bild nach Beschreibung ändern …", "Change Image from Description…";
}
impl Extra {
    pub fn shortcut(self) -> Option<(Modifiers, Key)> {
        let c = Modifiers::COMMAND;
        Some(match self {
            Extra::Revert => (Modifiers::NONE, Key::F12),
            Extra::PasteInPlace => (c | Modifiers::SHIFT, Key::V),
            Extra::PasteInto => (c | Modifiers::ALT | Modifiers::SHIFT, Key::V),
            Extra::Fade => (c | Modifiers::SHIFT, Key::F),
            Extra::Again => (c | Modifiers::SHIFT, Key::T),
            Extra::Hide => (c, Key::Comma),
            Extra::AllLayers => (c | Modifiers::ALT, Key::A),
            Extra::Lock => (c, Key::Slash),
            Extra::LayerAbove => (Modifiers::ALT, Key::CloseBracket),
            Extra::LayerBelow => (Modifiers::ALT, Key::OpenBracket),
            Extra::Assistant => (Modifiers::NONE, Key::F2),
            Extra::Scripts => (Modifiers::NONE, Key::F3),
            Extra::ClipNew => (c | Modifiers::ALT, Key::N),
            Extra::FileInfo => (c | Modifiers::ALT | Modifiers::SHIFT, Key::I),
            Extra::Measure => (c | Modifiers::SHIFT, Key::M),
            _ => return None,
        })
    }
    /// Lässt laufende Modi in Ruhe.
    pub fn quiet(self) -> bool {
        matches!(self, Extra::Timeline | Extra::Onion | Extra::PlayFrames | Extra::FitLayer | Extra::TurnCw | Extra::TurnCcw | Extra::TurnReset | Extra::MirrorView | Extra::Repeat | Extra::Vision(_) | Extra::LinkViews | Extra::PrintSize | Extra::Simple | Extra::Expert | Extra::Assistant | Extra::Help | Extra::Intro | Extra::Connect | Extra::Scripts | Extra::Extensions | Extra::Styles | Extra::Glyphs | Extra::FindText | Extra::Spelling | Extra::Pane(_) | Extra::Workspace(_) | Extra::WorkspaceDelete(_) | Extra::WorkspaceSave | Extra::Customize | Extra::LoadPresets)
    }
    /// Geht auch ohne offenes Bild.
    pub fn free(self) -> bool {
        matches!(self, Extra::Issues | Extra::Templates | Extra::Photos | Extra::PicsFolder | Extra::PicsTake | Extra::PicsTwins | Extra::PicsReload | Extra::PicsGrid | Extra::PicsSingle | Extra::PicsCompare | Extra::PicsShow | Extra::PicsBefore | Extra::PicsSplit | Extra::PicsEdit | Extra::PicsRename | Extra::PicsOutput | Extra::PicsCollect | Extra::PicsCopy | Extra::PicsPut | Extra::PicsPaste | Extra::PicsReset | Extra::PicsBest | Extra::PicsHdr | Extra::PicsPano | Extra::Processor | Extra::ContactSheet | Extra::Droplet | Extra::Condition | Extra::ClipNew | Extra::OpenSmart | Extra::Simple | Extra::Expert | Extra::Assistant | Extra::Help | Extra::Intro | Extra::Connect | Extra::Scripts | Extra::Extensions | Extra::Ext(_) | Extra::NewModel | Extra::MakeImage | Extra::LoadStack | Extra::Panorama | Extra::Hdr | Extra::Pane(_) | Extra::Workspace(_) | Extra::WorkspaceDelete(_) | Extra::WorkspaceSave | Extra::Customize | Extra::LoadPresets)
    }
}

/// Wie das nächste Einfügen gemeint ist.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PasteHow {
    #[default]
    Plain,
    InPlace,
    Into,
    Outside,
    /// Als eigenes Bild
    New,
}

pub enum Ask {
    Fade { opacity: f32, blend: BlendMode },
    Match { doc: u64, light: f32, color: f32, amount: f32 },
    Defringe { px: f32 },
    Guides(GuideGrid),
    Comp { name: String },
    Make(crate::generate::Make),
    Photo(crate::photo::PhotoAsk),
    Plus(crate::plus::PlusAsk),
    Press(crate::press::PressAsk),
    Serial(crate::serial::SerialAsk),
    Anim(crate::timeline::AnimAsk),
    Film(crate::motion::FilmAsk),
    Cad(crate::cad::looks::CadAsk),
    Ext(crate::ext::ExtAsk),
    Pics(crate::photos::ask::PicsAsk),
    /// Fehlende Schriften mit ihrem Ersatz.
    Fonts(Vec<(String, String)>),
    KeepShape { name: String, path: Vec<pixelflop_core::shape::SubPath> },
    /// Name und Gruppe einer Vorgabe; ohne Platz geht es um die ganze Gruppe `was`.
    Preset { kind: crate::library::Kind, index: Option<usize>, name: String, group: String, was: String },
    Workspace { name: String },
}
impl Ask {
    pub fn width(&self) -> f32 {
        match self {
            Ask::Plus(p) => p.width(),
            Ask::Press(p) => p.width(),
            Ask::Serial(_) => 370.0,
            Ask::Anim(_) => 350.0,
            Ask::Film(_) => 420.0,
            Ask::Cad(a) => a.width(),
            Ask::Ext(a) => a.width(),
            Ask::Pics(a) => a.width(),
            _ => 320.0,
        }
    }
    /// Die Eingabetaste schreibt hier Zeilen oder gehört den Feldern.
    pub fn typing(&self) -> bool {
        matches!(self, Ask::Make(_)) || matches!(self, Ask::Plus(p) if p.typing()) || matches!(self, Ask::Press(p) if p.typing())
    }
    /// Der Dialog als Schritt einer Aktion.
    pub fn step(&self) -> Option<Step> {
        match self {
            Ask::Plus(p) => p.step(),
            Ask::Serial(p) => p.step(),
            _ => None,
        }
    }
    pub fn title(&self) -> &'static str {
        match self {
            Ask::Fade { .. } => t("Verblassen", "Fade"),
            Ask::Match { .. } => t("Gleiche Farbe", "Match Color"),
            Ask::Defringe { .. } => t("Rand entfernen", "Defringe"),
            Ask::Guides(_) => t("Hilfslinienlayout", "Guide Layout"),
            Ask::Comp { .. } => t("Neue Ebenenkomposition", "New Layer Comp"),
            Ask::Make(m) => m.title(),
            Ask::Photo(p) => p.title(),
            Ask::Plus(p) => p.title(),
            Ask::Press(p) => p.title(),
            Ask::Serial(p) => p.title(),
            Ask::Cad(a) => a.title(),
            Ask::Ext(a) => a.title(),
            Ask::Pics(a) => a.title(),
            Ask::Anim(_) => t("Bewegtes Bild exportieren", "Export Animation"),
            Ask::Film(_) => t("Als Video exportieren", "Export Video"),
            Ask::Fonts(_) => t("Fehlende Schriften", "Missing Fonts"),
            Ask::KeepShape { .. } => t("Eigene Form speichern", "Save Custom Shape"),
            Ask::Preset { index: Some(_), .. } => t("Vorgabe umbenennen", "Rename Preset"),
            Ask::Preset { .. } => t("Gruppe umbenennen", "Rename Group"),
            Ask::Workspace { .. } => t("Arbeitsbereich sichern", "Save Workspace"),
        }
    }
}

const LOREM: &str = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat.";

fn title_case(s: &str) -> String {
    let mut start = true;
    s.chars()
        .flat_map(|c| {
            let v: Vec<char> = if start { c.to_uppercase().collect() } else { c.to_lowercase().collect() };
            start = !(c.is_alphanumeric() || matches!(c, '\'' | '’'));
            v
        })
        .collect()
}

impl App {
    pub fn extra(&mut self, x: Extra) {
        let name = x.name().trim_end_matches(['…', ' ']);
        let ask = |a: Ask| Some(Dialog::Ask(a));
        match x {
            Extra::NewModel => self.cad_new(),
            Extra::Photos => self.photos_on(true),
            Extra::Issues => self.ctx.open_url(eframe::egui::OpenUrl::new_tab(format!("https://github.com/{}/issues", pixelflop_update::REPO))),
            Extra::PicsFolder | Extra::PicsTake | Extra::PicsTwins | Extra::PicsReload | Extra::PicsGrid | Extra::PicsSingle | Extra::PicsCompare | Extra::PicsShow | Extra::PicsBefore | Extra::PicsSplit | Extra::PicsEdit | Extra::PicsBack | Extra::PicsRename | Extra::PicsOutput | Extra::PicsCollect | Extra::PicsCopy | Extra::PicsPut | Extra::PicsPaste | Extra::PicsReset | Extra::PicsBest | Extra::PicsHdr | Extra::PicsPano | Extra::Output => self.pics_cmd(x),
            Extra::Pane(i) => {
                if let Some(x) = crate::dock::Pane::ALL.get(i) {
                    self.toggle_pane(*x);
                }
            }
            Extra::Workspace(i) => self.use_workspace(i),
            Extra::WorkspaceSave => self.dialog = Some(Dialog::Ask(Ask::Workspace { name: format!("{} {}", t("Arbeitsbereich", "Workspace"), self.set.workspaces.len() + 1) })),
            Extra::WorkspaceDelete(i) => {
                if i < self.set.workspaces.len() {
                    let w = self.set.workspaces.remove(i);
                    self.set.save();
                    self.toast(format!("„{}“ {}", w.0, t("ist gelöscht.", "has been deleted.")));
                }
            }
            Extra::Customize => self.open_prefs(crate::prefs::Page::Keys),
            Extra::CodeNew | Extra::TableNew | Extra::Templates | Extra::PageSetup | Extra::PageAdd | Extra::PageCopy | Extra::PageDelete | Extra::PageBack | Extra::PageOn | Extra::PageNumbers | Extra::OnAllPages | Extra::Chain | Extra::Unchain | Extra::ChainNext | Extra::ChainPages | Extra::PdfOut => self.press_cmd(x),
            Extra::LoadPresets => self.load_presets(),
            Extra::ToRelief | Extra::ToCanvas => {
                let Some(d) = self.d() else { return };
                let (b, title) = (d.comp.output(&d.doc).0, stem(&d.title));
                if self.cad.docs.is_empty() || x == Extra::ToRelief {
                    self.cad_add(Default::default(), title, None);
                }
                self.set_space(true);
                self.cad_image(&b, x == Extra::ToRelief);
            }
            Extra::Revert => {
                let Some(d) = self.d() else { return };
                let old = d.hist.entries.iter().position(|e| Some(e.id) == d.saved).and_then(|i| d.hist.doc(i));
                match old {
                    _ if !d.dirty() => {}
                    Some(o) => {
                        self.edit(name, |d, _| {
                            *d = o;
                            true
                        });
                        self.refit(true);
                        if let Some(d) = self.dm() {
                            d.saved = Some(d.hist.current().id);
                        }
                    }
                    None if d.saved.is_none() => self.toast(t("Dieses Bild wurde noch nie gespeichert.", "This image has never been saved.")),
                    None => self.toast(t("Der gespeicherte Stand ist nicht mehr im Protokoll. Öffne die Datei erneut.", "The saved state is no longer in the history. Open the file again.")),
                }
            }
            Extra::CloseOthers => {
                let Some(keep) = self.d().map(|d| d.uid) else { return };
                // Ungesicherte Bilder bleiben offen, statt nacheinander zu fragen.
                let mut left = 0;
                for i in (0..self.docs.len()).rev().filter(|i| self.docs[*i].uid != keep).collect::<Vec<_>>() {
                    if self.docs[i].dirty() { left += 1 } else { self.drop_doc(i) }
                }
                self.cur = self.docs.iter().position(|d| d.uid == keep).unwrap_or(0);
                if left > 0 {
                    self.toast(format!("{left} {}", t("Bilder mit ungesicherten Änderungen bleiben offen.", "images with unsaved changes stay open.")));
                }
            }
            Extra::SaveCopy => {
                let Some(d) = self.d() else { return };
                let n = format!("{} {}.{}", stem(&d.title), t("Kopie", "copy"), io::OWN);
                let Some(p) = self.picker().set_title(name).add_filter("PixelFlop", &[io::OWN, io::OWN_OLD]).set_file_name(n).save_file() else { return };
                let p = with_ext(p, io::OWN);
                match project::encode(&d.doc).and_then(|b| write_atomic(&p, &b)) {
                    Ok(()) => self.toast(format!("{} {}", t("Gespeichert:", "Saved:"), file_name(&p))),
                    Err(e) => self.error(format!("{} {}", t("Speichern fehlgeschlagen.", "Saving failed."), msg(e.message(de())))),
                }
            }
            Extra::ExportLayer => {
                let Some((d, l)) = self.d().and_then(|d| Some((d, d.doc.active_layer()?))) else { return };
                let mut l = l.clone();
                l.visible = true;
                l.clip = false;
                let p = d.comp.render_layers(&d.doc, std::slice::from_ref(&l), d.doc.rect());
                let r = p.content_bounds();
                if r.is_empty() {
                    self.toast(t("Diese Ebene ist leer.", "This layer is empty."));
                    return;
                }
                let o = flat::ExportOptions { format: flat::Format::Png, dpi: d.doc.dpi, ..Default::default() };
                let data = flat::encode(&p.crop(r), &d.doc.color, &o);
                let f = self.picker().set_title(name).add_filter("PNG", &["png"]).set_file_name(format!("{}.png", clean_name(&l.name)));
                let Some(path) = f.save_file().map(|p| with_ext(p, "png")) else { return };
                match data.and_then(|b| io::write_atomic(&path, &b)) {
                    Ok(()) => self.toast(format!("{} {}", t("Gespeichert:", "Saved:"), file_name(&path))),
                    Err(e) => self.error(msg(e.message(de()))),
                }
            }
            Extra::PasteInPlace | Extra::PasteInto | Extra::PasteOutside => {
                if x != Extra::PasteInPlace && !self.need_selection() {
                    return;
                }
                self.paste_how = match x {
                    Extra::PasteInto => PasteHow::Into,
                    Extra::PasteOutside => PasteHow::Outside,
                    _ => PasteHow::InPlace,
                };
                self.run(Cmd::Paste);
            }
            Extra::Fade => {
                let ok = self.d().is_some_and(|d| {
                    let old = d.hist.pos.checked_sub(1).and_then(|p| d.hist.doc(p));
                    let id = d.doc.active;
                    let px = |o: &Document| o.layer(id).filter(|l| l.is_raster()).map(|l| Arc::as_ptr(&l.pixels));
                    old.as_ref().and_then(px).is_some_and(|p| px(&d.doc).is_some_and(|q| p != q))
                });
                if ok {
                    self.dialog = ask(Ask::Fade { opacity: 50.0, blend: BlendMode::Normal });
                } else {
                    self.toast(t("Verblassen geht nur direkt nach einer Änderung an den Pixeln der Ebene.", "Fade works only right after a change to the layer's pixels."));
                }
            }
            Extra::Again => {
                let Some(h) = self.last_xf else {
                    self.toast(t("Es wurde noch nichts transformiert.", "Nothing has been transformed yet."));
                    return;
                };
                let ok = self.edit(name, |d, _| {
                    let ids = d.moving();
                    if ids.iter().any(|i| d.layer(*i).is_some_and(|l| l.lock_position || l.lock_pixels)) {
                        return false;
                    }
                    for i in ids {
                        if let Some(l) = d.layer_mut(i) {
                            transform::transform_layer(l, &h);
                        }
                    }
                    true
                });
                if ok {
                    note(Step::Transform(h));
                }
            }
            Extra::RevealAll => {
                if self.edit(name, |d, _| {
                    let r = d.all_layers().iter().filter(|l| !l.is_group()).fold(d.rect(), |r, l| r.union(&l.content_bounds()));
                    if r == d.rect() || !pixelflop_core::document::size_ok(r.w() as u32, r.h() as u32) {
                        return false;
                    }
                    d.set_canvas(r, false);
                    true
                }) {
                    self.refit(true);
                }
            }
            Extra::SplitChannels => {
                let Some(d) = self.d() else { return };
                let (p, dpi, title) = (d.comp.flatten(&d.doc), d.doc.dpi, stem(&d.title));
                let names: Vec<&str> = match d.doc.color.mode {
                    Mode::Cmyk => vec!["Cyan", "Magenta", t("Gelb", "Yellow"), t("Schwarz", "Black")],
                    Mode::Lab => vec![t("Helligkeit", "Lightness"), "a", "b"],
                    Mode::Rgb => vec![t("Rot", "Red"), t("Grün", "Green"), t("Blau", "Blue")],
                    _ => {
                        self.toast(t("Dieses Bild hat nur einen Kanal.", "This image has only one channel."));
                        return;
                    }
                };
                for (i, n) in names.iter().enumerate() {
                    let l = Layer::raster(*n, plate(&p, i), 0, 0);
                    let mut doc = Document::from_layers(p.w, p.h, dpi, vec![l]);
                    doc.depth = d_depth(p.depth());
                    doc.color.mode = Mode::Gray;
                    doc.color.profile = Some(default_for(Mode::Gray));
                    self.add_doc(doc, format!("{title} {n}"), None, name);
                }
            }
            Extra::MatchColor => {
                let own = self.d().map(|d| d.uid);
                let Some(o) = self.docs.iter().find(|d| Some(d.uid) != own).map(|d| d.uid) else {
                    self.toast(t("Öffne zuerst das Bild, dessen Farben übernommen werden sollen.", "First open the image whose colors you want to use."));
                    return;
                };
                self.dialog = ask(Ask::Match { doc: o, light: 100.0, color: 100.0, amount: 100.0 });
            }
            Extra::Hide => {
                self.edit(name, |d, _| {
                    for i in d.selected.clone() {
                        if let Some(l) = d.layer_mut(i) {
                            l.visible = !l.visible;
                        }
                    }
                    true
                });
            }
            Extra::ShowAll => {
                self.edit(name, |d, _| show_all(d));
            }
            Extra::Isolate => {
                self.edit(name, |d, _| {
                    let keep = d.selected.clone();
                    fn go(v: &mut [Layer], keep: &[u64]) -> bool {
                        let mut ch = false;
                        for l in v {
                            let own = keep.contains(&l.id);
                            let on = own || keep.iter().any(|k| l.find(*k));
                            ch |= l.visible != on;
                            l.visible = on;
                            if !own && on {
                                if let Some(c) = l.children_mut() {
                                    ch |= go(c, keep);
                                }
                            }
                        }
                        ch
                    }
                    // Beim zweiten Mal kommt alles zurück.
                    go(&mut d.layers, &keep) || show_all(d)
                });
            }
            Extra::Reverse => {
                if !self.edit(name, |d, _| d.reverse_selected()) {
                    self.toast(t("Dafür mindestens zwei Ebenen im selben Ordner markieren.", "Select at least two layers in the same folder."));
                }
            }
            Extra::DeleteHidden | Extra::DeleteEmpty => {
                if !self.edit(name, |d, _| (if x == Extra::DeleteHidden { d.delete_hidden() } else { d.delete_empty() }) > 0) {
                    self.toast(t("Es gibt keine solchen Ebenen.", "There are no such layers."));
                }
            }
            Extra::MaskAlpha => {
                self.edit_pixels(name, |d, _| d.mask_from_alpha());
            }
            Extra::Defringe => self.dialog = ask(Ask::Defringe { px: 1.0 }),
            Extra::MatteBlack | Extra::MatteWhite => {
                self.edit_pixels(name, |d, _| d.matting(if x == Extra::MatteBlack { Matte::Black } else { Matte::White }));
            }
            Extra::Lock => {
                self.edit(name, |d, _| {
                    let on = !d.active_layer().is_some_and(|l| l.lock_pixels && l.lock_position);
                    for i in d.selected.clone() {
                        if let Some(l) = d.layer_mut(i) {
                            (l.lock_pixels, l.lock_position) = (on, on);
                            l.lock_alpha &= on;
                        }
                    }
                    true
                });
            }
            Extra::CompNew => {
                let n = self.d().map_or(0, |d| d.doc.comps.len()) + 1;
                self.dialog = ask(Ask::Comp { name: format!("{} {n}", t("Komposition", "Comp")) });
            }
            Extra::CompApply(i) => {
                self.edit(name, |d, _| d.apply_comp(i));
            }
            Extra::CompUpdate(i) => {
                self.edit(name, |d, _| {
                    let s = d.comp_states();
                    d.comps.get_mut(i).map(|c| c.states = s).is_some()
                });
            }
            Extra::CompDelete(i) => {
                self.edit(name, |d, _| {
                    let ok = i < d.comps.len();
                    if ok {
                        d.comps.remove(i);
                    }
                    ok
                });
            }
            Extra::Snapshot => {
                if let Some(d) = self.dm() {
                    d.snap_seq += 1;
                    d.snaps.push((format!("{} {}", t("Schnappschuss", "Snapshot"), d.snap_seq), d.doc.clone()));
                }
                self.show_pane(crate::dock::Pane::History);
            }
            Extra::AllLayers => self.pick_layers(|d| d.layers.iter().map(|l| l.id).collect()),
            Extra::Linked => self.pick_layers(|d| {
                let links: Vec<u32> = d.selected.iter().filter_map(|i| d.layer(*i)).map(|l| l.link).filter(|l| *l > 0).collect();
                d.all_layers().iter().filter(|l| links.contains(&l.link)).map(|l| l.id).collect()
            }),
            Extra::SameKind => self.pick_layers(|d| {
                let kind = d.active_layer().map(|l| std::mem::discriminant(&l.kind));
                d.all_layers().iter().filter(|l| Some(std::mem::discriminant(&l.kind)) == kind).map(|l| l.id).collect()
            }),
            Extra::LayerAbove | Extra::LayerBelow => {
                let Some(d) = self.dm() else { return };
                let all: Vec<u64> = d.doc.all_layers().iter().map(|l| l.id).collect();
                let at = all.iter().position(|i| *i == d.doc.active).unwrap_or(0);
                let to = if x == Extra::LayerAbove { (at + 1) % all.len() } else { (at + all.len() - 1) % all.len() };
                d.select_layer(all[to]);
            }
            Extra::PickScreen => self.pick_screen(),
            Extra::Subject => {
                let Some(img) = self.sample_image(true) else { return };
                let (w, h) = (img.w, img.h);
                let e = (w.min(h) as i32 / 50).max(1);
                let m = segment::object(&img, &segment::frame(w, h, img.rect().expand(-e)));
                // Haare und feine Kanten nachziehen.
                let m = segment::matte(&m, &img, (w.min(h) as f32 / 90.0).clamp(2.0, 40.0));
                if m.is_blank() {
                    self.toast(t("Hier war kein Motiv zu erkennen.", "No subject was found."));
                    return;
                }
                self.edit(name, |d, _| {
                    d.selection = Some(Arc::new(m));
                    true
                });
            }
            Extra::Grow | Extra::Similar => {
                if self.need_selection() {
                    let tol = self.opt.tolerance;
                    self.edit(name, |d, c| d.grow_similar(c, tol, x == Extra::Grow));
                }
            }
            Extra::TransformSel => {
                if self.need_selection() {
                    self.start_transform_selection();
                }
            }
            Extra::Luminosity => {
                self.edit(name, |d, c| {
                    let m = d.luminosity(c);
                    let ok = !m.is_blank();
                    if ok {
                        d.selection = Some(Arc::new(m));
                    }
                    ok
                });
            }
            Extra::Upper | Extra::Lower | Extra::Title | Extra::Lorem => {
                let ok = self.edit(name, |d, _| {
                    let mut any = false;
                    for i in d.selected.clone() {
                        let Some(l) = d.layer_mut(i) else { continue };
                        let LayerKind::Text(s) = &mut l.kind else { continue };
                        let new = match x {
                            Extra::Upper => s.text.to_uppercase(),
                            Extra::Lower => s.text.to_lowercase(),
                            Extra::Title => title_case(&s.text),
                            _ => LOREM.into(),
                        };
                        any |= new != s.text;
                        s.retype(new);
                        l.rerender();
                    }
                    any
                });
                if !ok && !self.has_text() {
                    self.toast(t("Dafür zuerst eine Textebene auswählen.", "Select a type layer first."));
                }
            }
            Extra::TextShape => {
                if !self.edit(name, |d, _| d.text_to_shape()) {
                    self.toast(t("Dafür zuerst eine Textebene auswählen.", "Select a type layer first."));
                }
            }
            Extra::TextPath => {
                let subs = self.d().and_then(|d| d.doc.active_layer()).and_then(|l| if let LayerKind::Text(s) = &l.kind { Some(text_paths(s).into_iter().flat_map(|p| p.1).collect::<Vec<_>>()) } else { None });
                match (subs.filter(|s| !s.is_empty()), self.dm()) {
                    (Some(s), Some(d)) => {
                        d.leave_path();
                        d.path_work = s;
                        self.show_pane(crate::dock::Pane::Paths);
                        self.set_tool(crate::tools::Tool::PathSelect);
                    }
                    _ => self.toast(t("Dafür zuerst eine Textebene auswählen.", "Select a type layer first.")),
                }
            }
            Extra::GuideLayout => self.dialog = ask(Ask::Guides(GuideGrid { cols: 3, rows: 3, gutter: 0.0, margin: 0.0 })),
            Extra::GuidesLayer => {
                self.set.guides = true;
                self.edit(name, |d, _| d.guides_from_layers());
            }
            Extra::FitLayer => {
                let (Some(r), ppp) = (self.ui.canvas, self.ctx.pixels_per_point()) else { return };
                let Some(d) = self.dm() else { return };
                let b = d.doc.selected_roots().iter().filter_map(|i| d.doc.layer(*i)).fold(IRect::EMPTY, |r, l| r.union(&l.content_bounds()));
                if !b.is_empty() {
                    let z = ((r.width() - 48.0).max(40.0) * ppp / b.w() as f32).min((r.height() - 48.0).max(40.0) * ppp / b.h() as f32);
                    let old = d.view.unwrap_or(View::new(1.0, [0.0; 2]));
                    d.view = Some(View { zoom: z.clamp(0.01, 64.0), center: [(b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0], fit: false, ..old });
                }
            }
            Extra::PrintSize => {
                // Ein Punkt der Oberfläche entspricht auf dem Mac 1/72 Zoll, sonst 1/96.
                let per_inch = if cfg!(target_os = "macos") { 72.0 } else { 96.0 } * self.ctx.pixels_per_point() / self.set.ui_scale;
                if let Some(dpi) = self.d().map(|d| d.doc.dpi) {
                    self.zoom_to(per_inch / dpi.max(1.0), None);
                }
            }
            Extra::Simple => self.set_simple(true),
            Extra::Expert => self.set_simple(false),
            Extra::Assistant => self.open_assist(0),
            Extra::Help => self.open_guide(None),
            Extra::Intro => self.open_intro(),
            Extra::Connect => self.open_connect(),
            Extra::Scripts => self.open_assist(1),
            Extra::Extensions => self.ext_manage(),
            Extra::Ext(i) => self.ext_start(i),
            Extra::Develop | Extra::Gallery | Extra::Carve | Extra::Puppet | Extra::PerspWarp | Extra::Vanish | Extra::AutoAlign | Extra::AutoBlend | Extra::Panorama | Extra::Hdr | Extra::ApplyImage | Extra::Calculations | Extra::SplitScans | Extra::Sky
            | Extra::Focus | Extra::Hair => self.photo_cmd(x),
            Extra::Styles | Extra::Glyphs | Extra::FindText | Extra::Spelling | Extra::OnPath | Extra::InShape | Extra::Unflow | Extra::ToPoint | Extra::ToBox | Extra::FixFonts | Extra::SelShape | Extra::KeepShape | Extra::CopyCss | Extra::CopySvg => self.type_cmd(x),
            Extra::PlaceLinked | Extra::LoadStack | Extra::Package | Extra::SmartEdit | Extra::SmartReplace | Extra::SmartExport | Extra::SmartRelink | Extra::SmartEmbed | Extra::LinksUpdate | Extra::FrameFrom | Extra::FramePlace | Extra::FrameCover | Extra::FrameContain
            | Extra::Stack(_) => self.smart_cmd(x),
            Extra::TurnCw | Extra::TurnCcw | Extra::TurnReset | Extra::MirrorView | Extra::Repeat | Extra::Vision(_) | Extra::TileOff | Extra::TileColumns | Extra::TileRows | Extra::TileGrid | Extra::NewWindow | Extra::LinkViews => self.view_cmd(x),
            Extra::Indexed | Extra::Bitmap | Extra::ColorTable | Extra::Trap | Extra::FileInfo | Extra::SetScale | Extra::Measure | Extra::MeasureLog | Extra::Variables | Extra::ExportSets => self.plus_cmd(x),
            Extra::Timeline | Extra::FramesFromLayers | Extra::PlayFrames | Extra::ExportAnim => self.anim_cmd(x),
            Extra::MotionNew | Extra::MotionEnd | Extra::KeyHere | Extra::AddVideo | Extra::AddSound | Extra::CutClip | Extra::Onion | Extra::ExportFilm => self.motion_cmd(x),
            Extra::Processor | Extra::ContactSheet | Extra::FitImage | Extra::Droplet | Extra::Condition | Extra::ClipNew | Extra::OpenSmart => self.serial_cmd(x),
            Extra::MakeImage => self.ask_make(crate::generate::Mode::New),
            Extra::MakeFill => self.ask_make(crate::generate::Mode::Fill),
            Extra::MakeChange => self.ask_make(crate::generate::Mode::Change),
            Extra::NextDoc | Extra::PrevDoc => {
                let n = self.docs.len();
                self.cur = if x == Extra::NextDoc { (self.cur + 1) % n } else { (self.cur + n - 1) % n };
                self.ui.hist = None;
            }
        }
    }
    fn has_text(&self) -> bool {
        self.d().and_then(|d| d.doc.active_layer()).is_some_and(|l| matches!(l.kind, LayerKind::Text(_)))
    }
    fn pick_layers(&mut self, f: impl FnOnce(&Document) -> Vec<u64>) {
        let Some(d) = self.dm() else { return };
        let ids = f(&d.doc);
        if ids.is_empty() {
            return;
        }
        if !ids.contains(&d.doc.active) {
            let id = ids[ids.len() - 1];
            d.select_layer(id);
        }
        d.doc.selected = ids;
    }

    pub fn ask_ui(&mut self, ui: &mut Ui, a: &mut Ask) -> End {
        match a {
            Ask::Make(m) => return self.make_ui(ui, m),
            Ask::Photo(p) => return self.photo_ask_ui(ui, p),
            Ask::Plus(p) => return self.plus_ui(ui, p),
            Ask::Press(p) => return self.press_ui(ui, p),
            Ask::Serial(p) => return self.serial_ui(ui, p),
            Ask::Anim(p) => return self.anim_ui(ui, p),
            Ask::Film(p) => return self.video_ui(ui, p),
            Ask::Cad(p) => return self.cad_ask_ui(ui, p),
            Ask::Ext(p) => return self.ext_ui(ui, p),
            Ask::Pics(p) => return self.pics_ask_ui(ui, p),
            Ask::Fade { opacity, blend } => {
                slider(ui, t("Deckkraft", "Opacity"), opacity, 0.0..=100.0, "%");
                field(ui, t("Modus", "Mode"), |ui| _ = blend_combo(ui, "fade-blend", blend, false, 160.0));
            }
            Ask::Match { doc, light, color, amount } => {
                let own = self.d().map(|d| d.uid);
                let list: Vec<(u64, &str)> = self.docs.iter().filter(|d| Some(d.uid) != own).map(|d| (d.uid, d.title.as_str())).collect();
                field(ui, t("Farben aus", "Colors from"), |ui| _ = choice(ui, "match-doc", doc, &list, 170.0));
                slider(ui, t("Luminanz", "Luminance"), light, 0.0..=200.0, "%");
                slider(ui, t("Farbintensität", "Color Intensity"), color, 0.0..=200.0, "%");
                slider(ui, t("Stärke", "Strength"), amount, 0.0..=100.0, "%");
            }
            Ask::Defringe { px } => {
                slider(ui, t("Breite", "Width"), px, 1.0..=30.0, "px");
            }
            Ask::Guides(g) => {
                for (n, v) in [(t("Spalten", "Columns"), &mut g.cols), (t("Zeilen", "Rows"), &mut g.rows)] {
                    field(ui, n, |ui| _ = ui.add_sized(vec2(110.0, 24.0), DragValue::new(v).range(1..=100)));
                }
                for (n, v) in [(t("Abstand", "Gutter"), &mut g.gutter), (t("Rand", "Margin"), &mut g.margin)] {
                    field(ui, n, |ui| _ = ui.add_sized(vec2(110.0, 24.0), DragValue::new(v).range(0.0..=10000.0).max_decimals(1).suffix(" px")));
                }
            }
            Ask::Fonts(list) => {
                hint(ui, t("Diese Schriften sind hier nicht installiert. Bis zum Ersetzen springt eine ähnliche ein.", "These fonts are not installed here. Until you replace them, a similar one steps in."));
                ui.add_space(4.0);
                for (i, (from, to)) in list.iter_mut().enumerate() {
                    field(ui, from, |ui| {
                        if let Some(f) = font_button(ui, &format!("swap-font-{i}"), to, 190.0, None, pixelflop_core::text::families()) {
                            *to = f;
                        }
                    });
                }
            }
            Ask::KeepShape { name, .. } => field(ui, t("Name", "Name"), |ui| _ = ui.add(TextEdit::singleline(name).desired_width(170.0))),
            Ask::Preset { kind, index, name, group, .. } => {
                let known = self.preset_groups(*kind);
                crate::library::preset_fields(ui, name, group, index.is_none(), &known);
            }
            Ask::Workspace { name } => {
                field(ui, t("Name", "Name"), |ui| _ = ui.add(TextEdit::singleline(name).desired_width(170.0)));
                return footer(ui, "OK", !name.trim().is_empty());
            }
            Ask::Comp { name } => {
                field(ui, t("Name", "Name"), |ui| _ = ui.add(TextEdit::singleline(name).desired_width(170.0)));
                hint(ui, t("Merkt sich Sichtbarkeit, Deckkraft, Mischmodus und Stil aller Ebenen.", "Remembers visibility, opacity, blend mode and style of all layers."));
            }
        }
        let ok = !matches!(a, Ask::Comp { name } | Ask::KeepShape { name, .. } if name.trim().is_empty());
        footer(ui, if matches!(a, Ask::Fonts(_)) { t("Ersetzen", "Replace") } else { "OK" }, ok)
    }
    pub fn ask_done(&mut self, a: Ask) {
        let title = a.title();
        match a {
            Ask::Make(m) => self.make_start(m),
            Ask::Photo(p) => self.photo_ask_done(p),
            Ask::Plus(p) => self.plus_done(p),
            Ask::Press(p) => self.press_done(p),
            Ask::Serial(p) => self.serial_done(p),
            Ask::Anim(p) => self.anim_done(p),
            Ask::Film(p) => self.video_done(p),
            Ask::Cad(p) => self.cad_ask_done(p),
            Ask::Ext(p) => self.ext_done(p),
            Ask::Pics(p) => self.pics_ask_done(p),
            Ask::Fonts(list) => self.swap_fonts(&list),
            Ask::KeepShape { name, path } => self.keep_shape(name, path),
            Ask::Preset { kind, index, name, group, was } => self.preset_rename(kind, index, &name, &group, &was),
            Ask::Workspace { name } => self.save_workspace(&name),
            Ask::Fade { opacity, blend } => {
                let Some(old) = self.d().and_then(|d| d.hist.pos.checked_sub(1).and_then(|p| d.hist.doc(p))) else { return };
                self.edit_pixels(title, |d, _| d.fade(&old, opacity / 100.0, blend));
            }
            Ask::Match { doc, light, color, amount } => {
                let Some(src) = self.docs.iter().find(|d| d.uid == doc) else { return };
                let (p, from) = (src.comp.flatten(&src.doc), src.doc.color.profile());
                self.edit_pixels(title, |d, _| {
                    let p = d.take(&p, &from);
                    d.match_color(&p, light / 100.0, color / 100.0, amount / 100.0)
                });
            }
            Ask::Defringe { px } => {
                self.edit_pixels(title, |d, _| d.matting(Matte::Defringe(px.round() as u32)));
            }
            Ask::Guides(g) => {
                self.set.guides = true;
                self.edit(title, |d, _| {
                    d.guide_grid(g);
                    true
                });
            }
            Ask::Comp { name } => {
                self.edit(title, |d, _| {
                    let states = d.comp_states();
                    d.comps.push(LayerComp { name: name.trim().into(), states });
                    true
                });
            }
        }
    }

    // ---- Auswahl transformieren ----

    fn start_transform_selection(&mut self) {
        let Some(doc) = self.d().map(|d| d.doc.clone()) else { return };
        let Some(s) = doc.selection.clone() else { return };
        let b = s.bounds();
        self.act = Act::None;
        self.xf = Some(crate::canvas::Transform::of_selection(doc, s, b));
    }
}

/// Die Auswahl, auf vier neue Ecken gezogen.
pub fn warp_mask(m: &Mask, b: IRect, quad: &[[f32; 2]; 4]) -> Mask {
    let (p, x, y) = transform::warp_quad(&m.crop(b, 0).to_pixels(), quad);
    let mut o = Mask::new(m.w, m.h, 0);
    for v in 0..p.h as i32 {
        for u in 0..p.w as i32 {
            let c = p.get(u, v);
            if o.rect().contains(x + u, y + v) {
                o.set(x + u, y + v, (c[0] as u32 * c[3] as u32 / 255) as u8);
            }
        }
    }
    o
}

/// Hängt eine Maske aus der Auswahl an die frisch eingefügte Ebene.
pub fn mask_pasted(d: &mut Document, sel: &Mask, outside: bool) {
    let mut m = sel.clone();
    if outside {
        m.invert();
    }
    let mut m = LayerMask::new(m);
    m.outside = if outside { 255 } else { 0 };
    // Maske und Bild lassen sich danach getrennt verschieben.
    m.linked = false;
    if let Some(l) = d.active_mut() {
        l.mask = Some(m);
    }
}

fn show_all(d: &mut Document) -> bool {
    let mut any = false;
    d.layers.iter_mut().for_each(|l| {
        l.walk_mut(&mut |l| {
            any |= !l.visible;
            l.visible = true;
        });
    });
    any
}
fn d_depth(d: u8) -> u8 {
    pixelflop_core::document::clean_depth(d)
}

impl Doc {
    /// Geht zu einem Schnappschuss; das ist ein eigener Schritt im Protokoll.
    pub fn use_snapshot(&mut self, i: usize) {
        let Some((n, s)) = self.snaps.get(i).cloned() else { return };
        self.doc = s;
        self.preview = None;
        self.commit(&n);
        self.touch_all();
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_start_words_with_capitals() {
        assert_eq!(title_case("das ist EIN test, don't"), "Das Ist Ein Test, Don't");
    }
    #[test]
    fn moved_masks_keep_their_values() {
        let mut m = Mask::new(20, 10, 0);
        m.set(3, 4, 200);
        let b = IRect::new(2, 3, 6, 7);
        let q = transform::rect_quad(b.translate(5, 1));
        assert_eq!(warp_mask(&m, b, &q).get(8, 5), 200);
    }
}
