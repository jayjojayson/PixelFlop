//! Eingebaute Hilfe: kurze Anleitungen mit Beispielen zum Öffnen. Dazu die Einführung beim ersten Start.

use crate::app::App;
use crate::cad::cmd::CadCmd;
use crate::commands::{Cmd, FillKind};
use crate::dialogs::{Dialog, End};
use crate::icons::{self, Icon};
use crate::lang::{Lang, lang, t};
use crate::more::Extra;
use crate::mouse::{self, Place};
use crate::prefs::theme_tiles;
use crate::samples::Sample;
use crate::theme::{semibold, tk};
use crate::widgets::{choice, hint, icon_button, primary};
use eframe::egui::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Chapter {
    First,
    Image,
    Photos,
    Model,
}
impl Chapter {
    const ALL: [Chapter; 4] = [Chapter::First, Chapter::Image, Chapter::Photos, Chapter::Model];
    fn name(self) -> &'static str {
        match self {
            Chapter::First => t("Erste Schritte", "First Steps"),
            Chapter::Image => t("Bild", "Image"),
            Chapter::Photos => t("Fotos", "Photos"),
            Chapter::Model => t("3D-Modell", "3D Model"),
        }
    }
}
/// Befehl, den ein Thema zum Ausprobieren anbietet.
#[derive(Clone, Copy)]
pub enum Do {
    C(Cmd),
    K(CadCmd),
}
use Do::{C, K};

/// Ein Thema der Hilfe.
pub struct Topic {
    pub area: Chapter,
    pub icon: Icon,
    pub name: &'static str,
    pub intro: &'static str,
    pub steps: Vec<&'static str>,
    pub sample: Option<Sample>,
    pub dos: Vec<Do>,
    /// Zeigt die eingestellte Mausbelegung dieses Bereichs.
    mouse: Option<Place>,
}

pub fn topics() -> Vec<Topic> {
    use Chapter::*;
    let it = |area, icon, name, intro, steps: &[&'static str], sample, dos: &[Do]| Topic { area, icon, name, intro, steps: steps.to_vec(), sample, dos: dos.to_vec(), mouse: None };
    vec![
        it(First, Icon::Pages, t("Die drei Bereiche", "The Three Areas"), t("PixelFlop hat einen Bereich für Bilder, einen für Fotos und einen für 3D-Modelle. Oben rechts wechselst du zwischen ihnen, alles bleibt dabei geöffnet.", "PixelFlop has one area for images, one for photos and one for 3D models. Switch between them at the top right; everything stays open."), &[
            t("Im Bereich „Bild“ liegen links die Werkzeuge, oben ihre Einstellungen und rechts die Ebenen.", "In the “Image” area the tools are on the left, their settings at the top and the layers on the right."),
            t("Im Bereich „Fotos“ siehst du Ordner durch, bewertest und entwickelst.", "In the “Photos” area you browse folders, rate and develop."),
            t("Im Bereich „3D“ stehen die Befehle oben in Reitern, unten läuft die Zeitleiste mit allen Schritten.", "In the “3D” area the commands sit in tabs at the top; the timeline with all steps runs along the bottom."),
            t("Die einfache Anzeige zeigt nur das Nötigste, die Expertenanzeige alles.", "The simple view shows just the essentials, the expert view shows everything."),
        ], None, &[C(Cmd::X(Extra::Simple)), C(Cmd::X(Extra::Expert)), C(Cmd::Prefs)]),
        it(First, Icon::Search, t("Befehle finden und zurücknehmen", "Finding and Undoing Commands"), t("Du musst nicht wissen, in welchem Menü etwas steht.", "You do not need to know which menu something is in."), &[
            t("Die Befehlssuche öffnen und tippen, was du tun möchtest.", "Open the command search and type what you want to do."),
            t("Mit „Rückgängig“ nimmst du Schritte einzeln zurück. Im Bildbereich zeigt das Protokoll alle Schritte, ein Klick springt dorthin.", "“Undo” takes back one step at a time. In the image area the history shows all steps; a click jumps to one."),
            t("Jedes Kürzel lässt sich in den Einstellungen ändern.", "Every shortcut can be changed in the preferences."),
        ], None, &[C(Cmd::Palette), C(Cmd::Undo), C(Cmd::Redo), C(Cmd::Shortcuts)]),
        it(First, Icon::Save, t("Sichern und ausgeben", "Saving and Exporting"), t("Sichern bewahrt alles zum Weiterarbeiten. Ausgeben erzeugt eine fertige Datei für andere Programme.", "Saving keeps everything for further work. Exporting creates a finished file for other programs."), &[
            t("Sichern schreibt eine Datei von PixelFlop mit allen Ebenen oder Schritten.", "Save writes a PixelFlop file with all layers or steps."),
            t("Exportieren schreibt Bilder etwa als JPEG, PNG oder WebP, mit Vorschau und Dateigröße.", "Export writes images such as JPEG, PNG or WebP, with a preview and the file size."),
            t("Nicht gesicherte Arbeit wird regelmäßig zwischengespeichert und nach einem Absturz wieder angeboten.", "Unsaved work is backed up regularly and offered again after a crash."),
        ], None, &[C(Cmd::Save), C(Cmd::SaveAs), C(Cmd::Export)]),
        it(First, Icon::Magic, t("Mit KI arbeiten", "Working with AI"), t("Auf Wunsch arbeitet eine KI im Programm mit. Ohne dein Zutun wird nichts gesendet.", "If you like, an AI can work along in the program. Nothing is sent unless you start it."), &[
            t("Deine KI-App verbinden: Sie bedient PixelFlop dann direkt, ohne API-Schlüssel.", "Connect your AI app: it then operates PixelFlop directly, without an API key."),
            t("Oder in den Einstellungen einen Dienst eintragen und den Assistenten im Programm fragen.", "Or enter a service in the preferences and ask the assistant inside the program."),
        ], None, &[C(Cmd::X(Extra::Connect)), C(Cmd::X(Extra::Assistant))]),
        Topic { mouse: Some(Place::Image), ..it(Image, Icon::Mouse, t("Rechtsklick und Maus", "Right Click and Mouse"), t("Ein Rechtsklick ins Bild öffnet ein Menü, das zum Werkzeug passt.", "A right click in the image opens a menu that suits the tool."), &[
            t("Beim Pinsel stellst du dort Größe, Härte und Deckkraft mit Schiebereglern ein.", "With the brush you set size, hardness and opacity there with sliders."),
            t("Bei einer Auswahl stehen dort Kopieren, Ausschneiden und neue Ebenen aus der Auswahl.", "With a selection it offers copy, cut and new layers from the selection."),
            t("Die Maustasten lassen sich in den Einstellungen unter „Steuerung“ neu belegen, auch die rechte.", "The mouse buttons can be reassigned in the preferences under “Controls”, including the right one."),
        ], Some(Sample::Select), &[]) },
        it(Image, Icon::Pages, t("Mit Ebenen arbeiten", "Working with Layers"), t("Ebenen liegen wie Folien übereinander. So bleibt jedes Teil für sich änderbar.", "Layers lie on top of each other like sheets, so every part stays editable on its own."), &[
            t("Das Beispiel öffnen und rechts auf das Auge einer Ebene klicken, um sie auszublenden.", "Open the example and click the eye of a layer on the right to hide it."),
            t("Eine Ebene wählen und mit dem Verschieben-Werkzeug im Bild ziehen.", "Select a layer and drag it in the image with the Move tool."),
            t("Eine Ebene in der Liste nach oben oder unten ziehen ändert, was vorne liegt.", "Drag a layer up or down in the list to change what is in front."),
            t("Deckkraft und Mischmodus stehen über der Liste.", "Opacity and blend mode are above the list."),
        ], Some(Sample::Poster), &[C(Cmd::NewLayer), C(Cmd::DupLayer), C(Cmd::GroupSel), C(Cmd::Merge)]),
        it(Image, Icon::Lasso, t("Auswählen und freistellen", "Selecting and Cutting Out"), t("Ist etwas ausgewählt, wirken Pinsel, Filter und Löschen nur darin.", "While something is selected, brushes, filters and delete only work inside it."), &[
            t("Das Beispiel öffnen und mit dem Pinsel über den Rand des Kreises malen: Die Farbe bleibt innen.", "Open the example and paint across the edge of the circle with the brush: the color stays inside."),
            t("Mit gedrückter Umschalttaste kommt zur Auswahl etwas hinzu, mit Alt geht etwas weg.", "Hold Shift to add to the selection, Alt to take away from it."),
            t("„Ebene durch Kopie“ legt das Ausgewählte auf eine eigene Ebene.", "“Layer via Copy” puts the selected part on its own layer."),
            t("Aufheben nicht vergessen, sonst scheint der Pinsel außerhalb nicht zu malen.", "Remember to deselect, otherwise the brush seems not to paint outside."),
        ], Some(Sample::Select), &[C(Cmd::SelAll), C(Cmd::Deselect), C(Cmd::Inverse), C(Cmd::ViaCopy), C(Cmd::Refine)]),
        it(Image, Icon::Levels, t("Farben und Licht korrigieren", "Correcting Color and Light"), t("Einstellungsebenen ändern die Farben, ohne das Bild selbst anzutasten.", "Adjustment layers change the colors without touching the image itself."), &[
            t("Das Beispiel öffnen und die oberste Ebene wählen, das ist eine Einstellungsebene.", "Open the example and select the topmost layer, which is an adjustment layer."),
            t("Rechts in den Eigenschaften die Regler ziehen, das Bild ändert sich sofort.", "Drag the sliders in the properties on the right; the image changes at once."),
            t("Die Ebene ausblenden zeigt den Zustand vorher.", "Hide the layer to see the state before."),
        ], Some(Sample::Poster), &[C(Cmd::AutoTone), C(Cmd::AutoColor), C(Cmd::ShadowsHighlights), C(Cmd::FillLayer(FillKind::Gradient))]),
        it(Image, Icon::Crop, t("Zuschneiden und Größe ändern", "Cropping and Resizing"), t("Bildgröße skaliert das ganze Bild, Arbeitsfläche ändert nur den Rand.", "Image size scales the whole image, canvas size only changes the border."), &[
            t("Mit dem Zuschneiden-Werkzeug den Rahmen ziehen und mit der Eingabetaste bestätigen.", "Drag the frame with the Crop tool and confirm with Enter."),
            t("Für das Web die Bildgröße verkleinern und danach exportieren.", "For the web, reduce the image size and then export."),
        ], None, &[C(Cmd::ImageSize), C(Cmd::CanvasSize), C(Cmd::Trim), C(Cmd::Export)]),
        it(Photos, Icon::PhotoCompare, t("Fotos durchsehen und bewerten", "Browsing and Rating Photos"), t("Die Fotos bleiben in ihren Ordnern, es gibt keinen Import.", "The photos stay in their folders; there is no import."), &[
            t("Links einen Ordner öffnen oder in das Fenster ziehen.", "Open a folder on the left or drop it into the window."),
            t("Mit den Tasten 1 bis 5 Sterne vergeben, mit den Pfeiltasten weiterblättern.", "Give stars with the keys 1 to 5 and move on with the arrow keys."),
            t("Mehrere Fotos wählen und vergleichen, um das beste zu finden.", "Select several photos and compare them to find the best one."),
        ], None, &[C(Cmd::X(Extra::Photos)), C(Cmd::X(Extra::PicsFolder)), C(Cmd::X(Extra::PicsCompare)), C(Cmd::X(Extra::PicsTwins))]),
        it(Photos, Icon::Levels, t("Entwickeln und ausgeben", "Developing and Output"), t("Entwickeln ändert nie die Originaldatei. Das geht mit RAW-Dateien und mit gewöhnlichen Bildern.", "Developing never changes the original file. It works with RAW files and with ordinary images."), &[
            t("Ein Foto öffnen und rechts Licht, Farbe und Schärfe einstellen.", "Open a photo and set light, color and sharpness on the right."),
            t("Die Entwicklung kopieren und in andere Fotos derselben Serie einfügen.", "Copy the develop settings and paste them into other photos of the same series."),
            t("Alle markierten Fotos auf einmal verkleinert und umgewandelt ausgeben.", "Output all selected photos at once, resized and converted."),
        ], None, &[C(Cmd::X(Extra::PicsBefore)), C(Cmd::X(Extra::PicsCopy)), C(Cmd::X(Extra::PicsPut)), C(Cmd::X(Extra::PicsOutput))]),
        it(Model, Icon::CadSketch, t("Von der Skizze zum Körper", "From Sketch to Body"), t("Fast jedes Teil beginnt mit einem flachen Umriss, der in die Höhe gezogen wird.", "Almost every part starts as a flat outline that is pulled into shape."), &[
            t("„Skizze erstellen“ wählen und eine Ebene anklicken.", "Choose “Create Sketch” and click a plane."),
            t("Rechteck oder Kreis zeichnen und das Maß gleich eintippen.", "Draw a rectangle or circle and type the dimension right away."),
            t("Die Skizze fertigstellen, dann „Extrudieren“ und am Pfeil ziehen.", "Finish the sketch, then choose “Extrude” and drag the arrow."),
            t("Kanten anklicken und verrunden.", "Click edges and round them."),
        ], Some(Sample::Part), &[C(Cmd::X(Extra::NewModel)), K(CadCmd::Sketch), K(CadCmd::Extrude), K(CadCmd::Fillet)]),
        Topic { mouse: Some(Place::Model), ..it(Model, Icon::Mouse, t("Ansicht drehen und zoomen", "Turning and Zooming the View"), t("Die Belegung stellst du in den Einstellungen unter „Steuerung“ um, dort gibt es fertige Vorlagen.", "Change the assignment in the preferences under “Controls”; ready presets are available there."), &[
            t("Eine Seite des Würfels oben rechts anklicken zeigt das Modell genau von dort.", "Click a side of the cube at the top right to see the model exactly from there."),
            t("Einen Körper ausblenden: auf das Auge links im Browser klicken.", "Hide a body: click its eye in the browser on the left."),
        ], Some(Sample::Part), &[K(CadCmd::Home), K(CadCmd::Fit)]) },
        it(Model, Icon::CadParams, t("Maße später ändern", "Changing Dimensions Later"), t("Jeder Schritt bleibt änderbar. Was darauf aufbaut, rechnet sich neu.", "Every step stays editable. Everything built on it is recalculated."), &[
            t("Das Beispiel öffnen und rechts die Box „Parameter“ aufklappen.", "Open the example and unfold the “Parameters” box on the right."),
            t("Die Breite auf 120 setzen: Platte, Rückwand und Bohrungen folgen.", "Set the width to 120: plate, back and holes follow."),
            t("Unten in der Zeitleiste einen Schritt doppelt anklicken, um ihn zu bearbeiten.", "Double-click a step in the timeline at the bottom to edit it."),
        ], Some(Sample::Part), &[K(CadCmd::Params)]),
        it(Model, Icon::CadHistory, t("Mit der Zeitleiste arbeiten", "Working with the Timeline"), t("Sie enthält jeden Schritt des Modells der Reihe nach. Was ein gewählter Schritt erzeugt hat, leuchtet im Modell auf.", "It holds every step of the model in order. What a selected step created lights up in the model."), &[
            t("Die blaue Marke nach links ziehen: Das Modell geht auf diesen Stand zurück, neue Schritte kommen dort hinzu.", "Drag the blue marker to the left: the model goes back to that state, and new steps are added there."),
            t("Mit Umschalt und Klick einen Bereich wählen, dann die Schritte gemeinsam verschieben, gruppieren oder aussetzen.", "Hold Shift and click to select a range, then move, group or suppress the steps together."),
            t("Ein Rechtsklick auf einen Schritt zeigt alles Weitere, etwa Maße, Kennfarbe und Kopien.", "Right-click a step for everything else, such as its dimensions, color label and copies."),
            t("Die Knöpfe am rechten Ende öffnen die Liste und die große Ansicht mit Namen und Bauteilen.", "The buttons at the right end open the list and the large view with names and components."),
        ], Some(Sample::Part), &[K(CadCmd::StepsWide), K(CadCmd::StepsList), K(CadCmd::Recalc)]),
        it(Model, Icon::Star, t("3D-Werkzeuge einrichten", "Setting Up the 3D Tools"), t("Ein Rechtsklick auf ein Werkzeug zeigt seine Optionen, in der Leiste und im Menü seiner Gruppe.", "A right click on a tool shows its options, in the bar and in the menu of its group."), &[
            t("Einen Startwert festlegen, etwa den Radius, den du am häufigsten brauchst.", "Set a start value, such as the radius you use most."),
            t("Favoriten stehen in jedem Reiter ganz links. Ziehen ordnet die Werkzeuge.", "Favorites stay at the far left in every tab. Dragging sorts the tools."),
            t("Während ein Werkzeug läuft, bietet ein Rechtsklick in der Ansicht Fertig, Abbrechen und Auswahl leeren.", "While a tool is running, a right click in the view offers Done, Cancel and Clear Selection."),
        ], Some(Sample::Part), &[K(CadCmd::Fillet), K(CadCmd::Extrude)]),
        it(Model, Icon::CadPrinter, t("Für den 3D-Druck vorbereiten", "Preparing for 3D Printing"), t("Die Druckprüfung findet Probleme, bevor Material verbraucht ist.", "The print check finds problems before any material is used."), &[
            t("Die Druckprüfung einschalten: Überhänge und dünne Wände werden farbig.", "Turn on the print check: overhangs and thin walls are colored."),
            t("Als STL sichern oder direkt an das Druckprogramm übergeben.", "Save as STL or hand over directly to the slicer."),
        ], Some(Sample::Part), &[K(CadCmd::PrintCheck), K(CadCmd::ExportStl), K(CadCmd::Send)]),
        it(Model, Icon::CadRender, t("Oberflächen, Beschriftung, Rendern", "Surfaces, Labels, Rendering"), t("Aus einem Modell wird ein Bild, das wie fotografiert aussieht.", "Turn a model into an image that looks like a photograph."), &[
            t("Das Beispiel öffnen und die Oberflächen-Bibliothek zeigen. Eine Oberfläche auf den Körper ziehen.", "Open the example and show the surface library. Drag a surface onto the body."),
            t("Hinweise und Maße bleiben beim Drehen an ihrer Stelle und kommen mit ins Bild.", "Notes and dimensions stay in place when turning and appear in the image."),
            t("„Gerenderte Ansicht“ rechnet laufend direkt im Fenster, „Rendern“ gibt das fertige Bild aus.", "“Rendered View” keeps rendering right in the window; “Render” creates the finished image."),
        ], Some(Sample::Vase), &[K(CadCmd::Coats), K(CadCmd::NoteText), K(CadCmd::Live), K(CadCmd::Render), K(CadCmd::Inked)]),
        it(Model, Icon::CadRoof, t("Ein Haus entwerfen", "Designing a House"), t("Der Reiter „Gebäude“ macht aus Linien Wände und setzt Türen, Treppen, Möbel und Dächer.", "The “Building” tab turns lines into walls and adds doors, stairs, furniture and roofs."), &[
            t("Das Beispiel öffnen. Links in der Box „Gebäude“ zeigt das Auge ein einzelnes Geschoss.", "Open the example. In the “Building” box on the left the eye shows a single storey."),
            t("Darunter stehen alle Räume mit ihrer Fläche, dort bekommen sie auch ihre Namen.", "Below it are all rooms with their areas, and that is where you name them."),
            t("„Einrichten“ wählen und die Innenseite einer Wand anklicken: Das Möbel steht mit dem Rücken daran.", "Choose “Furnish” and click the inside of a wall: the piece stands with its back against it."),
            t("„Grundriss“ zeichnet für jedes Geschoss ein eigenes Blatt.", "“Floor Plan” draws a separate sheet for each storey."),
        ], Some(Sample::House), &[K(CadCmd::Wall), K(CadCmd::Storeys), K(CadCmd::Furnish), K(CadCmd::Roof), K(CadCmd::FloorPlan)]),
    ]
}

#[derive(Default)]
pub struct Guide {
    pub open: bool,
    /// Nummer des aufgeschlagenen Themas.
    pub at: Option<usize>,
    q: String,
    /// Seite der Einführung.
    pub page: usize,
}

/// Zeile mit Symbol, Name und einem Zusatz rechts.
fn line(ui: &mut Ui, icon: Icon, name: &str, right: &str, able: bool) -> bool {
    let k = tk();
    let (r, s) = ui.allocate_exact_size(vec2(ui.available_width(), 27.0), if able { Sense::click() } else { Sense::hover() });
    s.widget_info(|| WidgetInfo::labeled(Role::Button, able, name));
    let p = ui.painter();
    if able && (s.hovered() || s.has_focus()) {
        p.rect_filled(r, k.rad(0.7), k.soft);
    }
    let c = if able { k.text } else { k.muted };
    icons::paint(p, Rect::from_center_size(r.left_center() + vec2(15.0, 0.0), Vec2::splat(15.0)), icon, if able { k.accent2 } else { k.muted });
    let e = p.text(r.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, right, FontId::proportional(11.5), k.muted);
    let job = text::LayoutJob { wrap: text::TextWrapping::truncate_at_width((e.min.x - r.min.x - 40.0).max(30.0)), ..text::LayoutJob::simple_singleline(name.into(), FontId::proportional(12.5), c) };
    let g = p.layout_job(job);
    p.galley(r.left_center() + vec2(32.0, -g.size().y / 2.0), g, c);
    able && s.on_hover_cursor(CursorIcon::PointingHand).clicked()
}
/// Nummerierte Schritte.
pub fn steps(ui: &mut Ui, list: &[&str]) {
    let k = tk();
    for (i, s) in list.iter().enumerate() {
        ui.horizontal_top(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 9.0, k.soft);
            ui.painter().text(r.center(), Align2::CENTER_CENTER, (i + 1).to_string(), semibold(11.0), k.accent2);
            ui.add(Label::new(RichText::new(*s).size(12.5)).wrap());
        });
    }
}
/// Karte eines Beispiels.
fn card(ui: &mut Ui, s: Sample) -> bool {
    let k = tk();
    let w = ui.available_width();
    let g = ui.painter().layout(s.text().into(), FontId::proportional(11.5), k.muted, w - 66.0);
    let (r, x) = ui.allocate_exact_size(vec2(w, (g.size().y + 34.0).max(50.0)), Sense::click());
    x.widget_info(|| WidgetInfo::labeled(Role::Button, true, s.name()));
    let hot = x.hovered() || x.has_focus();
    let p = ui.painter();
    p.rect(r, k.rad(1.0), if hot { k.soft } else { k.panel2 }, Stroke::new(1.0, if hot { k.accent } else { k.border2 }), StrokeKind::Inside);
    icons::paint(p, Rect::from_center_size(r.left_center() + vec2(27.0, 0.0), Vec2::splat(24.0)), s.icon(), k.accent2);
    p.text(r.min + vec2(54.0, 9.0), Align2::LEFT_TOP, s.name(), semibold(12.5), k.text);
    p.galley(r.min + vec2(54.0, 27.0), g, k.muted);
    x.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

impl App {
    pub fn open_guide(&mut self, topic: Option<usize>) {
        self.guide.open = true;
        self.guide.at = topic;
        self.guide.q.clear();
    }
    pub fn open_intro(&mut self) {
        self.guide.page = 0;
        self.dialog = Some(Dialog::Intro);
    }
    fn can(&self, d: Do) -> bool {
        let model = self.m().is_some() && !self.pics.on;
        match d {
            K(_) => model,
            C(Cmd::X(Extra::PicsCompare | Extra::PicsTwins | Extra::PicsBefore | Extra::PicsCopy | Extra::PicsPut | Extra::PicsOutput)) => self.pics.on,
            C(Cmd::Undo | Cmd::Redo | Cmd::Save | Cmd::SaveAs) => model || self.d().is_some() && !self.pics.on,
            C(c) => !c.needs_doc() || self.d().is_some() && !model && !self.pics.on,
        }
    }
    pub fn guide_ui(&mut self, ctx: &Context) {
        if self.set.intro && self.dialog.is_none() {
            // Einmal reicht, auch wenn sie gleich wieder geschlossen wird.
            self.set.intro = false;
            self.set.save();
            self.open_intro();
        }
        if !self.guide.open {
            return;
        }
        let k = tk();
        let r = ctx.content_rect();
        let size = vec2(310.0, (r.height() - 230.0).clamp(260.0, 600.0));
        let at = pos2((r.max.x - size.x - 50.0 - self.set.sidebar).max(60.0), (r.min.y + 150.0).min((r.max.y - size.y - 40.0).max(20.0)));
        let frame = Frame::popup(&ctx.style_of(ctx.theme())).inner_margin(Margin::same(14)).corner_radius(k.rad(1.5));
        let mut go = None;
        let mut sample = None;
        Window::new("guide").id(Id::unique("guide")).title_bar(false).resizable(false).default_pos(at).fixed_size(size).frame(frame).show(ctx, |ui| {
            if self.dialog.is_some() {
                ui.disable();
            }
            let list = topics();
            let now = self.guide.at.and_then(|i| list.get(i));
            ui.horizontal(|ui| {
                if now.is_some() && icon_button(ui, Icon::Left, 24.0, false, t("Alle Themen", "All Topics")).clicked() {
                    self.guide.at = None;
                }
                ui.label(RichText::new(now.map_or(t("Hilfe und Beispiele", "Help and Examples"), |n| n.name)).font(semibold(14.0)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, 24.0, false, t("Schließen", "Close")).clicked() {
                        self.guide.open = false;
                    }
                });
            });
            ui.add_space(4.0);
            match now {
                None => {
                    ui.add(TextEdit::singleline(&mut self.guide.q).hint_text(t("In der Hilfe suchen", "Search help")).desired_width(f32::INFINITY).margin(Margin::symmetric(8, 5)));
                    ui.add_space(4.0);
                    ScrollArea::vertical().id_salt("guide-list").auto_shrink(false).show(ui, |ui| {
                        ui.set_width(ui.available_width() - 8.0);
                        ui.spacing_mut().item_spacing.y = 3.0;
                        let q = self.guide.q.trim().to_lowercase();
                        let hit = |x: &Topic| {
                            let all = [x.name, x.intro].into_iter().chain(x.steps.iter().copied()).collect::<Vec<_>>().join(" ").to_lowercase();
                            q.split_whitespace().all(|w| all.contains(w))
                        };
                        let mut none = true;
                        for a in Chapter::ALL {
                            let mut first = true;
                            for (i, x) in list.iter().enumerate().filter(|(_, x)| x.area == a && hit(x)) {
                                if std::mem::take(&mut first) {
                                    ui.add_space(6.0);
                                    ui.label(RichText::new(a.name()).font(semibold(11.5)).color(k.muted));
                                }
                                none = false;
                                if line(ui, x.icon, x.name, "", true) {
                                    self.guide.at = Some(i);
                                }
                            }
                        }
                        if none {
                            hint(ui, t("Nichts gefunden. Die Befehlssuche findet auch einzelne Befehle.", "Nothing found. The command search also finds single commands."));
                        }
                        ui.add_space(8.0);
                        if line(ui, Icon::Magic, t("Einführung noch einmal zeigen", "Show the introduction again"), "", true) {
                            go = Some(C(Cmd::X(Extra::Intro)));
                        }
                    });
                }
                Some(n) => {
                    ScrollArea::vertical().id_salt(("guide-topic", n.name)).auto_shrink([false, true]).show(ui, |ui| {
                        ui.set_width(ui.available_width() - 8.0);
                        ui.spacing_mut().item_spacing.y = 8.0;
                        ui.add(Label::new(RichText::new(n.intro).size(12.5).color(k.muted)).wrap());
                        steps(ui, &n.steps);
                        if let Some(p) = n.mouse {
                            Frame::new().fill(k.panel2).corner_radius(k.rad(0.8)).inner_margin(9.0).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(Label::new(RichText::new(mouse::help(p, true)).size(12.0)).wrap());
                            });
                        }
                        if let Some(s) = n.sample {
                            ui.label(RichText::new(t("Beispiel öffnen", "Open Example")).font(semibold(12.0)));
                            if card(ui, s) {
                                sample = Some(s);
                            }
                        }
                        if !n.dos.is_empty() {
                            ui.label(RichText::new(t("Passende Befehle", "Related Commands")).font(semibold(12.0)));
                            ui.spacing_mut().item_spacing.y = 2.0;
                            for d in &n.dos {
                                let (icon, name, key) = match d {
                                    C(c) => (Icon::Right, c.name(), c.shortcut_text()),
                                    K(c) => (c.icon(), c.name().to_string(), c.key().to_string()),
                                };
                                if line(ui, icon, &name, &key, self.can(*d)) {
                                    go = Some(*d);
                                }
                            }
                        }
                    });
                }
            }
        });
        match go {
            Some(C(c)) => self.run(c),
            Some(K(c)) => self.cad_run(c),
            None => {}
        }
        if let Some(s) = sample {
            self.sample(s);
        }
    }

    /// Einführung in vier Seiten.
    pub fn intro_ui(&mut self, ui: &mut Ui) -> End {
        const PAGES: usize = 4;
        let k = tk();
        let mut e = End::Open;
        let page = self.guide.page.min(PAGES - 1);
        let (title, text) = match page {
            0 => (t("Willkommen bei PixelFlop", "Welcome to PixelFlop"), t("Ein paar Dinge kannst du gleich einstellen. Alles lässt sich später in den Einstellungen ändern.", "You can set up a few things right away. Everything can be changed later in the preferences.")),
            1 => (t("Drei Bereiche, ein Programm", "Three Areas, One Program"), t("Oben rechts im Fenster wechselst du jederzeit zwischen ihnen.", "Switch between them at any time at the top right of the window.")),
            2 => (t("Gut zu wissen", "Good to Know"), t("Damit findest du dich überall zurecht.", "This helps you find your way around everywhere.")),
            _ => (t("Womit möchtest du anfangen?", "Where Would You Like to Start?"), t("Ein Beispiel öffnet sich als neues Dokument, die passende Anleitung steht daneben.", "An example opens as a new document with the matching guide next to it.")),
        };
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
            icons::logo(ui.painter(), r);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(title).font(semibold(18.0)));
                ui.add(Label::new(RichText::new(text).size(12.5).color(k.muted)).wrap());
            });
        });
        ui.add_space(8.0);
        // Feste Höhe, damit die Knöpfe beim Blättern an ihrer Stelle bleiben.
        let h = (ui.ctx().content_rect().height() - 290.0).clamp(160.0, 330.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        let mut body = ui.new_child(UiBuilder::new().id_salt(("intro", page)).max_rect(r));
        ScrollArea::vertical().id_salt("intro-body").auto_shrink(false).show(&mut body, |ui| {
            ui.set_width(ui.available_width() - 8.0);
            ui.spacing_mut().item_spacing.y = 9.0;
            let row = |ui: &mut Ui, icon: Icon, name: &str, text: &str| {
                ui.horizontal_top(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::hover());
                    ui.painter().rect_filled(r, k.rad(0.9), k.soft);
                    icons::paint(ui.painter(), r.shrink(9.0), icon, k.accent2);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(RichText::new(name).font(semibold(13.0)));
                        ui.add(Label::new(RichText::new(text).size(12.5).color(k.muted)).wrap());
                    });
                });
            };
            match page {
                0 => {
                    ui.label(RichText::new(t("Sprache", "Language")).font(semibold(12.5)));
                    let mut l = lang();
                    if choice(ui, "intro-lang", &mut l, &Lang::ALL.map(|l| (l, l.name())), 180.0) {
                        self.run(Cmd::Language(l));
                    }
                    ui.label(RichText::new(t("Theme", "Theme")).font(semibold(12.5)));
                    if let Some(th) = theme_tiles(ui, self.set.theme) {
                        self.set_theme(th);
                    }
                    ui.label(RichText::new(t("Anzeige", "View Mode")).font(semibold(12.5)));
                    ui.horizontal(|ui| self.view_choice(ui));
                    hint(ui, if self.set.simple { t("Nur das Nötigste: Malen, Text, Formen, Zuschneiden und einfache Filter", "Just the essentials: painting, text, shapes, cropping and simple filters") } else { t("Alle Werkzeuge, Filter, Farbeinstellungen und Paneele", "All tools, filters, color settings and panels") });
                }
                1 => {
                    row(ui, Icon::Image, t("Bild", "Image"), t("Fotos bearbeiten, malen und gestalten, mit Ebenen, Masken und Filtern", "Edit photos, paint and design with layers, masks and filters"));
                    row(ui, Icon::PhotoCompare, t("Fotos", "Photos"), t("Ordner durchsehen, bewerten, RAW entwickeln und viele Fotos auf einmal ausgeben", "Browse folders, rate, develop RAW and output many photos at once"));
                    row(ui, Icon::CadBox, t("3D-Modell", "3D Model"), t("Teile für den 3D-Druck, Baugruppen und ganze Häuser nach Maß, mit Zeichnungen und gerenderten Bildern", "Parts for 3D printing, assemblies and whole houses to size, with drawings and rendered images"));
                    row(ui, Icon::Pages, t("Sie arbeiten zusammen", "They Work Together"), t("Ein Foto geht mit einem Klick in den Bildeditor, ein gerendertes Modell kommt dort in Ebenen an.", "A photo goes to the image editor with one click, and a rendered model arrives there in layers."));
                }
                2 => {
                    row(ui, Icon::Mouse, t("Rechtsklick", "Right Click"), t("Öffnet im Bild ein Menü passend zum Werkzeug, etwa mit Reglern für die Pinselgröße.", "Opens a menu in the image that suits the tool, for example with sliders for the brush size."));
                    row(ui, Icon::Search, &format!("{}  {}", t("Befehl suchen", "Find command"), Cmd::Palette.shortcut_text()), t("Tippe, was du tun möchtest, statt in Menüs zu suchen.", "Type what you want to do instead of searching through menus."));
                    row(ui, Icon::Undo, &format!("{}  {}", Cmd::Undo.name(), Cmd::Undo.shortcut_text()), t("Nimmt jeden Schritt zurück. Ausprobieren kostet also nichts.", "Takes back every step, so trying things out costs nothing."));
                    row(ui, Icon::Settings, t("Steuerung anpassen", "Adjust the Controls"), t("Kennst du andere Programme, wähle in den Einstellungen unter „Steuerung“ eine passende Vorlage für die Maus.", "If you are used to other programs, choose a matching mouse preset in the preferences under “Controls”."));
                }
                _ => {
                    for s in Sample::ALL {
                        if card(ui, s) {
                            e = End::Ok;
                            self.guide.page = PAGES + s as usize;
                        }
                    }
                }
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            for i in 0..PAGES {
                let (r, s) = ui.allocate_exact_size(vec2(14.0, 20.0), Sense::click());
                s.widget_info(|| WidgetInfo::selected(Role::Button, true, i == page, format!("{} {}", t("Seite", "Page"), i + 1)));
                ui.painter().circle_filled(r.center(), if i == page { 4.5 } else { 3.5 }, if i == page { k.accent } else { k.border2 });
                if s.clicked() {
                    self.guide.page = i;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let last = page + 1 == PAGES;
                if primary(ui, if last { t("Leer beginnen", "Start Empty") } else { t("Weiter", "Next") }).clicked() {
                    if last { e = End::Cancel } else { self.guide.page = page + 1 }
                }
                if page > 0 && ui.button(t("Zurück", "Back")).clicked() {
                    self.guide.page = page - 1;
                }
                if !last && ui.button(t("Überspringen", "Skip")).clicked() {
                    e = End::Cancel;
                }
            });
        });
        // Erst nach dem Schließen öffnen, sonst wartet das Beispiel auf den Dialog.
        if e == End::Ok {
            let s = Sample::ALL[(self.guide.page - PAGES).min(Sample::ALL.len() - 1)];
            self.guide.page = 0;
            self.sample(s);
            let n = topics().iter().position(|x| x.sample == Some(s));
            self.open_guide(n);
        }
        e
    }
}
