//! Befehle des 3D-Bereichs mit Namen, Symbol und Taste, dazu Menü und Werkzeugleiste.

use super::Mode;
use super::ribbon;
use super::world::Probe;
use crate::app::App;
use crate::commands::{Cmd, menu_item};
use crate::icons::{self, Icon};
use crate::lang::{Lang, lang, t};
use crate::more::Extra;
use crate::system::{Pick, note, recent, recording, sub};
use crate::theme::{Theme, semibold, tk};
use crate::widgets::primary;
use eframe::egui::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Group {
    Sketch,
    Create,
    Modify,
    /// Maschinenteile, Verbindungen und Kunststoffteile.
    Kit,
    /// Blech, Profile, Rohre und Nähte.
    Metal,
    /// Wände, Türen, Fenster und Grundriss.
    House,
    /// Bauteile, Gelenke und Bewegung.
    Asm,
    /// Flächen ohne Dicke, freie Formen und Modellieren.
    Skin,
    Repeat,
    Build,
    Check,
    Insert,
    /// Fräsen, Schneiden und Drucken.
    Make,
    /// Festigkeit, Wärme und Schwingungen.
    Calc,
    Output,
    View,
    /// Hinweise, Maße und Nummern am Modell.
    Mark,
    /// Auswahlhilfen, auch während ein Schritt offen ist.
    Pick,
    /// Nur beim Skizzieren.
    Draw,
    Change,
    Rule,
    /// Nur auf Zeichnungsblättern.
    Sheet,
    Note,
    Sign,
}
impl Group {
    pub fn name(self) -> &'static str {
        match self {
            Group::Sketch => t("Skizze", "Sketch"),
            Group::Create => t("Erstellen", "Create"),
            Group::Modify => t("Ändern", "Modify"),
            Group::Skin => t("Freiform", "Freeform"),
            Group::Kit => t("Bauteile", "Parts"),
            Group::Metal => t("Metallbau", "Metalwork"),
            Group::House => t("Gebäude", "Building"),
            Group::Asm => t("Baugruppe", "Assembly"),
            Group::Pick => t("Auswahl", "Select"),
            Group::Repeat => t("Muster", "Pattern"),
            Group::Build => t("Konstruktion", "Construct"),
            Group::Check => t("Prüfen", "Inspect"),
            Group::Make => t("Fertigen", "Manufacture"),
            Group::Calc => t("Berechnen", "Simulate"),
            Group::Insert => t("Einfügen", "Insert"),
            Group::Output => t("Ausgabe", "Output"),
            Group::View => t("Ansicht", "View"),
            Group::Mark => t("Beschriften", "Label"),
            Group::Draw => t("Zeichnen", "Draw"),
            Group::Change => t("Bearbeiten", "Edit"),
            Group::Rule => t("Bedingungen", "Constraints"),
            Group::Sheet => t("Zeichnung", "Drawing"),
            Group::Note => t("Bemaßung", "Dimensions"),
            Group::Sign => t("Zeichen", "Symbols"),
        }
    }
}

macro_rules! cads {
    ($($name:ident $group:ident $icon:ident $key:literal $simple:literal $de:literal $en:literal $tde:literal $ten:literal;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
        pub enum CadCmd { $($name),* }
        impl CadCmd {
            pub const ALL: &'static [CadCmd] = &[$(CadCmd::$name),*];
            pub fn name(self) -> &'static str { match self { $(CadCmd::$name => t($de, $en)),* } }
            pub fn tip(self) -> &'static str { match self { $(CadCmd::$name => t($tde, $ten)),* } }
            pub fn icon(self) -> Icon { match self { $(CadCmd::$name => Icon::$icon),* } }
            pub fn group(self) -> Group { match self { $(CadCmd::$name => Group::$group),* } }
            /// Taste ohne Umschalttasten; ein `+` davor steht für die Umschalttaste.
            pub fn key(self) -> &'static str { crate::custom::own_cad_key(self).unwrap_or(match self { $(CadCmd::$name => $key),* }) }
            /// Gehört der Befehl zur Anzeige „Einfach“?
            pub fn simple(self) -> bool { match self { $(CadCmd::$name => $simple),* } }
        }
    };
}
cads! {
    Sketch Sketch CadSketch "S" true "Skizze erstellen" "Create Sketch" "Auf einer Ebene oder ebenen Fläche zeichnen" "Draw on a plane or a flat face";
    EditSketch Sketch Pencil "" true "Skizze bearbeiten" "Edit Sketch" "Die gewählte oder letzte Skizze öffnen" "Open the selected or the last sketch";
    CutSketch Sketch CadSection "" false "Skizze aus Schnitt" "Sketch from Section" "Umriss eines Körpers oder Netzes an einer Ebene als Linien und Bögen nachzeichnen" "Trace the outline of a body or mesh at a plane as lines and arcs";
    Extrude Create CadExtrude "E" true "Extrudieren" "Extrude" "Ein Profil in die Höhe ziehen oder damit ausschneiden" "Pull a profile into a body or cut with it";
    Revolve Create CadRevolve "" true "Drehen" "Revolve" "Ein Profil um eine Achse drehen" "Spin a profile around an axis";
    Sweep Create CadSweep "" false "Führen" "Sweep" "Ein Profil an einem Weg entlangziehen" "Pull a profile along a path";
    Loft Create CadLoft "" false "Übergang" "Loft" "Mehrere Profile weich verbinden" "Blend several profiles into one body";
    Box Create CadBox "" true "Quader" "Box" "Quader auf eine Ebene oder Fläche setzen" "Place a box on a plane or face";
    Cylinder Create CadCylinder "" true "Zylinder" "Cylinder" "Zylinder auf eine Ebene oder Fläche setzen" "Place a cylinder on a plane or face";
    Cone Create CadCone "" false "Kegel" "Cone" "Kegel oder Kegelstumpf" "Cone or truncated cone";
    Sphere Create CadSphere "" true "Kugel" "Sphere" "Kugel um einen Punkt" "Sphere around a point";
    Torus Create CadTorus "" false "Ring" "Torus" "Ring mit rundem Querschnitt" "Ring with a round section";
    Prism Create CadPrism "" false "Vieleck-Säule" "Prism" "Säule mit gleichmäßigem Vieleck, etwa eine Mutter" "Column with a regular polygon, such as a nut";
    Wedge Create CadWedge "" false "Keil" "Wedge" "Rampe mit rechtem Winkel" "Ramp with a right angle";
    Tube Create CadTube "" false "Rohr" "Tube" "Hohler Zylinder" "Hollow cylinder";
    Coil Create CadCoil "" false "Spirale" "Coil" "Feder oder Wendel" "Spring or helix";
    Hole Create CadHole "H" true "Bohrung" "Hole" "Löcher mit Senkung oder Gewinde bohren" "Drill holes with countersink or thread";
    Thread Create CadThread "" false "Gewinde" "Thread" "Gewinde auf einen runden Bolzen schneiden" "Cut a thread onto a round rod";
    Rib Create CadRib "" false "Rippe oder Steg" "Rib or Web" "Aus einer Linie eine Verstärkung bis zum Körper bauen" "Turn a line into a reinforcement up to the body";
    Part Kit CadScrew "" false "Normteil" "Standard Part" "Schraube, Mutter, Scheibe, Einpressmutter oder Lager mit passender Bohrung" "Screw, nut, washer, insert or bearing with a matching hole";
    Bolts Kit CadBolts "" false "Schraubenverbindungen" "Bolted Joints" "Übereinander liegende Löcher finden und Schraube, Scheiben und Mutter dazu vorschlagen" "Find aligned holes and suggest screw, washers and nut for them";
    Gear Kit CadGear "" false "Zahnrad" "Gear" "Stirnrad, Hohlrad oder Zahnstange mit Evolventenzähnen" "Spur gear, ring gear or rack with involute teeth";
    Pulley Kit CadPulley "" false "Riemenscheibe" "Pulley" "Für Zahnriemen wie GT2, HTD oder T5" "For timing belts such as GT2, HTD or T5";
    Splined Kit CadSplined "" false "Keilwelle" "Splined Shaft" "Welle mit geraden Keilen oder die passende Nabe" "Shaft with straight splines or the matching hub";
    Brick Kit CadBrick "" false "Eigener Baustein" "Custom Part" "Teil aus einer Erweiterung setzen" "Place a part from an extension";
    Boss Kit CadBoss "" false "Schraubdom" "Screw Boss" "Säule mit Schraubloch und Rippen" "Column with a screw hole and ribs";
    Lip Kit CadLip "" false "Falz" "Lip or Groove" "Steg oder Nut an einem Rand, damit Deckel und Gehäuse ineinander greifen" "Lip or groove along a rim so that lid and case interlock";
    SnapHook Kit CadSnap "" false "Schnapphaken" "Snap Hook" "Federnder Haken mit Aussparung im Gegenstück" "Springy hook with a pocket in the counterpart";
    Fingers Kit CadFingers "" false "Fingerzinken" "Finger Joint" "Zwei Platten an der Ecke verzahnen" "Interlock two panels at the corner";
    Tabs Kit CadTabs "" false "Zapfen und Schlitze" "Tabs and Slots" "Zapfen an einer Kante und Schlitze im Gegenstück" "Tabs on one edge and slots in the counterpart";
    Dogbone Kit CadDogbone "" false "Fräsecken" "Dogbone Corners" "Innenecken freistellen, damit eckige Teile hineinpassen" "Relieve inner corners so that square parts fit";
    Metal Metal CadMetal "" false "Blech" "Sheet Metal" "Aus einem Profil eine Platte oder aus einem Linienzug ein gebogenes Blech machen" "Turn a profile into a plate or a run of lines into a bent sheet";
    Flange Metal CadFlange "" false "Lasche" "Flange" "An Blechkanten Laschen mit Biegung ansetzen" "Attach flanges with a bend to sheet edges";
    Fold Metal CadFold "" false "Blech biegen" "Bend Sheet" "Ein Blech an einer gezeichneten Linie biegen" "Bend a sheet along a drawn line";
    Unfold Metal CadUnfold "" false "Abwickeln" "Unfold" "Ein gebogenes Blech flach auslegen" "Lay a bent sheet out flat";
    FlatOut Metal CadFlatOut "" false "Zuschnitt ausgeben" "Export Flat Pattern" "Abwicklung mit Biegelinien und Biegetabelle als DXF oder SVG" "Flat pattern with bend lines and bend table as DXF or SVG";
    Nest Metal CadNest "" false "Auf Platten verteilen" "Nest on Sheets" "Flache Teile platzsparend auf Platten legen und als DXF oder SVG sichern" "Lay flat parts on sheets to save material and store them as DXF or SVG";
    Frame Metal CadBeams "" false "Rahmen" "Frame" "Rohre, Träger und Stäbe entlang von Linien und Kanten" "Tubes, beams and bars along lines and edges";
    Route Metal CadRoute "" false "Rohr oder Kabel" "Pipe or Cable" "Durch Punkte oder entlang einer Skizze verlegen" "Run through points or along a sketch";
    Weld Metal CadWeldBead "" false "Schweißnaht" "Weld" "Naht dort, wo Körper aneinanderstoßen" "Seam where bodies meet";
    CutList Metal CadCutList "" false "Zuschnittliste" "Cut List" "Längen, Schnitte und Biegungen aller Stäbe und Rohre, auf Stangen verteilt" "Lengths, cuts and bends of all bars and pipes, spread over stock lengths";
    Wall House CadWall "" false "Wände" "Walls" "Aus den Linien einer Skizze Wände mit Dicke und Höhe bauen" "Turn the lines of a sketch into walls with thickness and height";
    Door House CadDoor "" false "Tür" "Door" "Tür mit Rahmen und Blatt in eine Wand setzen" "Put a door with frame and leaf into a wall";
    Window House CadWindow "" false "Fenster" "Window" "Fenster mit Rahmen und Scheibe in eine Wand setzen" "Put a window with frame and pane into a wall";
    Gap House CadGap "" false "Durchbruch" "Wall Opening" "Eine Wand ohne Rahmen öffnen" "Open up a wall without a frame";
    Slab House CadSlab "" false "Decke" "Floor Slab" "Decke auf die Wände legen oder eine Bodenplatte darunter" "Put a ceiling on the walls or a base slab below them";
    Roof House CadRoof "" false "Dach" "Roof" "Sattel-, Walm- oder Pultdach auf die Wände setzen" "Put a gable, hip or shed roof on the walls";
    Stairs House CadStairs "" false "Treppe" "Stairs" "Gerade, mit Podest oder gewendelt, samt Geländer und Öffnung in der Decke" "Straight, with landing or spiral, with railing and the opening in the slab";
    Furnish House CadFurnish "" false "Einrichten" "Furnish" "Möbel, Küche und Bad als fertige Teile in jeder Größe aufstellen" "Place furniture, kitchen and bathroom parts in any size";
    Storeys House CadStoreys "" false "Geschosse und Räume" "Storeys and Rooms" "Geschosse aufsetzen und einzeln zeigen, Räume benennen, Flächen ablesen" "Add storeys and show them one by one, name rooms, read their areas";
    FloorPlan House CadFloor "" false "Grundriss" "Floor Plan" "Zeichnungsblatt mit Wänden, Türen, Fenstern und Raumflächen" "Drawing sheet with walls, doors, windows and room areas";
    SkinPull Skin SkinPull "" false "Fläche ziehen" "Pull Surface" "Linien einer Skizze zu einer Fläche ohne Dicke ziehen" "Pull sketch lines into a surface without thickness";
    SkinTurn Skin SkinTurn "" false "Fläche drehen" "Revolve Surface" "Linien um eine Achse zu einer Fläche drehen" "Spin lines around an axis into a surface";
    SkinSweep Skin SkinSweep "" false "Fläche führen" "Sweep Surface" "Linien an einem Weg entlang zu einer Fläche ziehen" "Pull lines along a path into a surface";
    SkinLoft Skin SkinLoft "" false "Flächenübergang" "Loft Surface" "Mehrere Linienzüge durch eine Fläche verbinden" "Connect several runs of lines with a surface";
    SkinFill Skin SkinFill "" false "Fläche füllen" "Fill Surface" "Einen geschlossenen Rand aus Linien oder Kanten mit einer Fläche schließen" "Close a rim of lines or edges with a surface";
    SkinCopy Skin SkinCopy "" false "Fläche kopieren" "Copy Surface" "Flächen eines Körpers herauslösen, auf Wunsch mit Abstand" "Take faces off a body, with an offset if wanted";
    SkinStitch Skin SkinStitch "" false "Flächen vernähen" "Stitch Surfaces" "Flächen an ihren Rändern verbinden, rundum geschlossen wird daraus ein Körper" "Join surfaces at their rims, closed all round they become a body";
    SkinExtend Skin SkinExtend "" false "Fläche verlängern" "Extend Surface" "Eine Fläche an ihren Rändern weiterführen" "Continue a surface beyond its rims";
    SkinThick Skin SkinThick "" false "Fläche verdicken" "Thicken Surface" "Aus einer Fläche einen Körper mit Wandstärke machen" "Turn a surface into a body with a wall thickness";
    SkinTrim Skin SkinTrim "" false "Fläche stutzen" "Trim Surface" "Flächen oder Körper an einer Ebene, Fläche oder einem Körper abschneiden" "Cut surfaces or bodies off at a plane, surface or body";
    FreeForm Skin FreeForm "" true "Freie Form" "Free Form" "Weiche Formen aus einem einfachen Netz ziehen" "Pull soft shapes out of a simple cage";
    Sculpt Skin Sculpt "" true "Modellieren" "Sculpt" "Einen Körper mit dem Pinsel wie Ton formen" "Shape a body like clay with a brush";
    Relief Create CadRelief "" false "Relief aus Bild" "Relief from Image" "Helligkeit eines Bildes in Höhe umsetzen" "Turn the brightness of an image into height";
    Fillet Modify CadFillet "F" true "Verrunden" "Fillet" "Kanten abrunden" "Round edges";
    Chamfer Modify CadChamfer "" true "Fase" "Chamfer" "Kanten abschrägen" "Bevel edges";
    Shell Modify CadShell "" true "Aushöhlen" "Shell" "Körper hohl machen, gewählte Flächen bleiben offen" "Hollow a body, chosen faces stay open";
    Draft Modify CadDraft "" false "Formschräge" "Draft" "Flächen gegen eine Ebene neigen" "Tilt faces against a plane";
    PushPull Modify CadPush "Q" true "Drücken/Ziehen" "Press/Pull" "Flächen nach außen oder innen schieben" "Move faces outward or inward";
    DeleteFace Modify CadFaceDel "" false "Fläche löschen" "Delete Face" "Fläche entfernen und die Lücke mit den Nachbarn schließen" "Remove a face and close the gap with its neighbors";
    SplitFace Modify CadFaceCut "" false "Fläche teilen" "Split Face" "Flächen an einer Ebene oder Skizze trennen" "Divide faces at a plane or sketch";
    ReplaceFace Modify CadFaceTo "" false "Fläche ersetzen" "Replace Face" "Flächen auf eine andere Ebene verlegen" "Move faces onto another plane";
    Dome Modify CadDome "" false "Kuppel" "Dome" "Ebene Fläche wölben" "Bulge a flat face";
    Emboss Modify CadEmboss "" false "Prägen" "Emboss" "Text oder Profile auf ebene und runde Flächen aufbringen" "Put text or profiles onto flat and round faces";
    Corner Modify CadCorner "" false "Ecke abschneiden" "Cut Corner" "Körperecken schräg abschneiden" "Slice off the corners of a body";
    Combine Modify CadCombine "" true "Kombinieren" "Combine" "Körper verbinden, abziehen oder schneiden" "Join, subtract or intersect bodies";
    Split Modify CadSplit "" false "Teilen" "Split" "Körper an einer Ebene trennen" "Cut bodies apart at a plane";
    SplitFit Modify CadSplit "" false "An Bauraum teilen" "Split to Fit Printer" "Zu große Körper mit Passstiften in druckbare Stücke trennen" "Cut oversized bodies into printable pieces with alignment pins";
    Move Modify Move "M" true "Verschieben und drehen" "Move and Rotate" "Körper bewegen, drehen oder kopieren" "Move, rotate or copy bodies";
    LayFlat Modify CadBed "" true "Auf Druckbett legen" "Lay on Print Bed" "Gewählte Fläche nach unten auf die Grundebene legen" "Put the chosen face down on the ground plane";
    Orient Modify CadOrient "" true "Druckausrichtung" "Print Orientation" "Die Lage mit den wenigsten Stützen vorschlagen" "Suggest the position that needs the fewest supports";
    Scale Modify CadScale "" false "Skalieren" "Scale" "Körper vergrößern oder verkleinern" "Enlarge or shrink bodies";
    Warp Modify CadWarp "" false "Verformen" "Deform" "Körper biegen, verdrehen, verjüngen oder strecken" "Bend, twist, taper or stretch bodies";
    Struts Modify CadStruts "" false "Gerüst aus Kanten" "Frame from Edges" "Aus jeder Kante eines Körpers einen runden Stab machen" "Turn every edge of a body into a round rod";
    Cells Modify CadCells "" false "Zellen" "Cells" "Räume zwischen sich schneidenden Körpern einzeln füllen" "Fill the spaces between intersecting bodies one by one";
    Hull Modify CadHull "" false "Hüllkörper" "Hull" "Kleinste Hülle, Kiste oder Zylinder um Körper" "Tightest hull, box or cylinder around bodies";
    MeshFix Modify CadMeshFix "" false "Netz verbessern" "Improve Mesh" "Krümel entfernen, Dreiecke verringern, glatte Flächen erkennen" "Remove crumbs, reduce triangles, recognize smooth faces";
    Mirror Repeat CadMirror "" false "Spiegeln" "Mirror" "Körper oder Schritte an einer Ebene spiegeln" "Mirror bodies or steps at a plane";
    PatRect Repeat CadPatRect "" false "Rechteckmuster" "Rectangular Pattern" "In Reihen wiederholen" "Repeat in rows";
    PatCirc Repeat CadPatCirc "" false "Kreismuster" "Circular Pattern" "Um eine Achse wiederholen" "Repeat around an axis";
    PatPath Repeat CadPatPath "" false "Muster am Weg" "Path Pattern" "Entlang einer Skizzenlinie wiederholen" "Repeat along a sketch line";
    PatPoints Repeat CadPatPoints "" false "Muster auf Punkten" "Point Pattern" "An jedem Punkt einer Skizze wiederholen" "Repeat at every point of a sketch";
    Grid Repeat CadHoney "" false "Wabengitter" "Honeycomb Grid" "Öffnungen als Waben, Quadrate, Kreise oder Dreiecke in eine Fläche schneiden" "Cut honeycombs, squares, circles or triangles into a face";
    Remove Modify Trash "" true "Körper entfernen" "Remove Body" "Gewählte Körper weglassen" "Leave out the chosen bodies";
    PlaneOffset Build CadPlane "" false "Ebene mit Abstand" "Offset Plane" "Parallel zu einer Ebene oder Fläche" "Parallel to a plane or face";
    PlaneAngle Build CadPlaneAngle "" false "Ebene mit Winkel" "Angled Plane" "Um eine Achse oder Kante geneigt" "Tilted around an axis or edge";
    PlaneMid Build CadPlaneMid "" false "Mittelebene" "Midplane" "Genau zwischen zwei Ebenen" "Exactly between two planes";
    PlaneThrough Build CadPlane3 "" false "Ebene durch drei Punkte" "Plane Through Three Points" "Aus Ecken, Kanten oder Skizzenpunkten" "From corners, edges or sketch points";
    PlaneTangent Build CadPlaneTan "" false "Tangentialebene" "Tangent Plane" "Berührt eine runde Fläche" "Touches a round face";
    PlanePath Build CadPlanePath "" false "Ebene am Weg" "Plane Along Path" "Quer zu einer Skizzenlinie" "Across a sketch line";
    Axis Build CadAxis "" false "Achse" "Axis" "Aus einer Kante oder runden Fläche" "From an edge or a round face";
    AxisPoints Build CadAxis2 "" false "Achse durch zwei Punkte" "Axis Through Two Points" "Aus Ecken, Kanten oder Skizzenpunkten" "From corners, edges or sketch points";
    AxisPlanes Build CadAxisCut "" false "Achse aus zwei Ebenen" "Axis From Two Planes" "Wo sich zwei Ebenen schneiden" "Where two planes meet";
    Point Build CadPoint "" false "Konstruktionspunkt" "Construction Point" "Fester Punkt für Ebenen, Achsen und Muster" "Fixed point for planes and axes";
    Params Build CadParams "" false "Parameter" "Parameters" "Benannte Maße, die sich in jedem Feld verwenden lassen" "Named dimensions usable in every field";
    Variants Build CadVariants "" false "Varianten" "Variants" "Tabelle mit mehreren Ausführungen desselben Modells" "Table with several versions of the same model";
    Component Asm CadComp "" false "Bauteil bilden" "Create Component" "Gewählte Körper zu einem beweglichen Bauteil zusammenfassen" "Group the selected bodies into one movable component";
    CompCopy Asm Duplicate "" false "Bauteil kopieren" "Copy Component" "Die Kopie folgt jeder Änderung am Vorbild" "The copy follows every change to the original";
    Joint Asm CadJoint "J" false "Gelenk" "Joint" "Zwei Bauteile verbinden: starr, drehend, schiebend oder als Kugel" "Connect two components: rigid, revolute, sliding or ball";
    Contact Asm CadContact "" false "Kontakt" "Contact" "Zwei Bauteile festlegen, die sich nicht durchdringen dürfen" "Choose two components that must not pass through each other";
    SweepJoint Asm CadRange "" false "Gelenk durchfahren" "Sweep Joint" "Ein Gelenk über seinen ganzen Bereich bewegen und melden, wo sich Teile zuerst berühren oder zu nah kommen" "Move a joint through its whole range and report where parts first touch or come too close";
    Study Asm CadStudy "" false "Bewegungsstudie" "Motion Study" "Gelenke über die Zeit bewegen und als Animation ausgeben" "Move joints over time and export the animation";
    Explode Asm CadExplode "" false "Explosionsansicht" "Exploded View" "Teile auseinanderziehen, ohne das Modell zu ändern" "Pull the parts apart without changing the model";
    PartList Asm CadList "" false "Stückliste" "Parts List" "Teile mit Anzahl, Werkstoff und Gewicht" "Parts with quantity, material and weight";
    Measure Check Ruler "I" true "Messen" "Measure" "Abstände, Winkel, Längen und Flächen" "Distances, angles, lengths and areas";
    Section Check CadSection "" false "Schnitt" "Section View" "Körper aufgeschnitten zeigen" "Show bodies cut open";
    PrintCheck Check CadPrinter "" true "Druckprüfung" "Print Check" "Überhänge, Wandstärke und Bauraum prüfen" "Check overhangs, wall thickness and build volume";
    Clash Check CadClash "" false "Überschneidungen" "Interference" "Körper finden, die ineinander stecken" "Find bodies that overlap";
    Mass Check CadMass "" false "Schwerpunkt" "Center of Mass" "Schwerpunkt aller sichtbaren Körper im Bild zeigen" "Show the center of mass of all visible bodies";
    Bend Check CadBend "" false "Krümmung" "Curvature" "Wölbungen farbig zeigen, enge Radien am kräftigsten" "Show curvature in color, tight radii strongest";
    Zebra Check CadZebra "" false "Zebrastreifen" "Zebra Stripes" "Gespiegelte Streifen machen Knicke und Dellen sichtbar" "Reflected stripes reveal kinks and dents";
    Reach Check CadReach "" false "Zugänglichkeit" "Tool Access" "Zeigt, welche Flächen ein Werkzeug erreicht" "Shows which faces a tool can reach";
    Compare Check CadCompare "" false "Vergleichen" "Compare" "Unterschiede zu einem anderen Stand oder einer Datei zeigen" "Show differences to another version or file";
    History Check CadHistory "" false "Verlauf der Datei" "File History" "Frühere Stände ansehen und zurückholen" "Look at earlier versions and bring them back";
    Mill Make CadMill "" false "Fräsen" "Mill" "Werkzeugbahnen rechnen, den Abtrag ansehen und G-Code sichern" "Calculate toolpaths, preview the removal and save G-code";
    Laser Make CadLaser "" false "Laser und Schneidplotter" "Laser and Cutting Plotter" "Flache Teile oder Skizzen schneiden, ritzen und Bilder gravieren" "Cut flat parts or sketches, score lines and engrave images";
    Slice Make CadLayers "" true "Schichten für den Druck" "Slice for Printing" "Körper in Schichten zerlegen, ansehen und als Druckdatei sichern" "Slice bodies into layers, preview them and save the print file";
    Stress Calc CadLoad "" false "Belastung" "Load" "Spannung, Verformung und Sicherheit unter Kräften" "Stress, deformation and safety under forces";
    Warm Calc CadHeat "" false "Wärme" "Heat" "Temperaturen im Körper bei Heizung und Kühlung" "Temperatures inside a body with heating and cooling";
    Tune Calc CadTune "" false "Eigenfrequenzen" "Natural Frequencies" "Bei welchen Frequenzen ein Teil von selbst schwingt" "The frequencies at which a part vibrates by itself";
    Lighten Calc CadLean "" false "Material sparen" "Save Material" "Eine leichtere Form finden, die dieselbe Last trägt" "Find a lighter shape that carries the same load";
    Link Insert Link "" false "Verknüpfte Datei" "Linked File" "Ein anderes Modell einfügen, das seiner Datei folgt" "Insert another model that follows its file";
    Relink Insert Update "" false "Verknüpfungen aktualisieren" "Update Links" "Verknüpfte Dateien neu einlesen" "Read linked files again";
    ImportMesh Insert CadMesh "" true "Körper aus Datei" "Bodies from File" "STEP, IGES, BREP, FreeCAD, STL, 3MF, OBJ, GLB und weitere einlesen" "Read STEP, IGES, BREP, FreeCAD, STL, 3MF, OBJ, GLB and more";
    ImportCloud Insert CadCloud "" false "Punktwolke oder Scan" "Point Cloud or Scan" "Aus gemessenen Punkten einen Körper nachbauen" "Rebuild a body from measured points";
    ImportBoard Insert CadBoard "" false "Leiterplatte" "Circuit Board" "Platine mit Bauteilen aus KiCad oder IDF einlesen" "Read a board with components from KiCad or IDF";
    ImportLines Insert Curve "" false "SVG oder DXF als Skizze" "SVG or DXF as Sketch" "Linien einer Zeichnung übernehmen" "Take over the lines of a drawing";
    Canvas Insert Image "" false "Bildvorlage" "Reference Image" "Ein Bild zum Nachzeichnen auf eine Ebene legen" "Put an image on a plane to trace it";
    ExportStl Output CadPrinter "" true "STL für den 3D-Druck" "STL for 3D Printing" "Sichtbare oder gewählte Körper als STL sichern" "Save visible or selected bodies as STL";
    Export3mf Output CadPrinter "" true "3MF für den 3D-Druck" "3MF for 3D Printing" "Mit Namen, Farben und Maßeinheit" "With names, colors and units";
    Send Output CadSend "" true "An Druckprogramm übergeben" "Send to Slicer" "Körper direkt in PrusaSlicer, OrcaSlicer, Bambu Studio, Cura und andere öffnen" "Open the bodies in PrusaSlicer, OrcaSlicer, Bambu Studio, Cura and others";
    ExportStep Output CadBox "" false "STEP für CAD-Programme" "STEP for CAD Programs" "Mit runden Flächen, Namen und Farben" "With round faces, names and colors";
    ExportObj Output CadMesh "" false "OBJ" "OBJ" "Netz für andere 3D-Programme" "Mesh for other 3D programs";
    ExportPly Output CadMesh "" false "PLY mit Farben" "PLY with Colors" "Netz mit den Farben der Körper" "Mesh with the colors of the bodies";
    ExportGlb Output CadMesh "" false "GLB für Web und Spiele" "GLB for Web and Games" "Mit Namen, Farben, Glanz und Durchsicht" "With names, colors, gloss and transparency";
    ExportUsd Output CadMesh "" false "USD für Render-Programme" "USD for Rendering Programs" "Als USDZ auch für die Vorschau auf Telefonen" "As USDZ also for previews on phones";
    ExportRobot Output CadRobot "" false "Roboter-Modell (URDF)" "Robot Model (URDF)" "Bauteile und Gelenke für Simulationen wie ROS und Gazebo" "Components and joints for simulators such as ROS and Gazebo";
    Drawing Output CadSheet "" false "Technische Zeichnung" "Technical Drawing" "Blatt mit Ansichten, Maßen, Schriftfeld und Stückliste" "Sheet with views, dimensions, title block and parts list";
    ExportSketch Output Curve "" false "Skizze als DXF oder SVG" "Sketch as DXF or SVG" "Für Laser, Fräse oder Plotter" "For laser cutters, mills or plotters";
    Render Output CadRender "" true "Rendern" "Render" "Bild mit Licht, Schatten und Spiegelungen berechnen" "Calculate an image with light, shadows and reflections";
    Inked Output CadInk "" true "Strichzeichnung" "Line Drawing" "Umriss, Kanten und verdeckte Linien der Ansicht als Vektorebenen, etwa für Anleitungen" "Outline, edges and hidden lines of the view as vector layers, for manuals and the like";
    ToImage Output Image "" true "Ansicht als Bild" "View as Image" "Die Ansicht in der Bildbearbeitung öffnen" "Open the view in the image editor";
    Play View StepPlay "" true "Aufbau abspielen" "Play Construction" "Zeigt, wie das Modell Schritt für Schritt entsteht" "Shows how the model is built step by step";
    StepsWide View CadSteps "" true "Große Zeitleiste" "Large Timeline" "Schritte mit Nummer und Namen, eine Zeile je Bauteil" "Steps with number and name, one row per component";
    StepsList View CadList "" true "Verlauf als Liste" "Timeline as List" "Alle Schritte untereinander am linken Rand" "All steps in a list on the left side";
    Recalc View Update "" false "Alles neu berechnen" "Recalculate All" "Rechnet jeden Schritt neu und nennt den langsamsten" "Recalculates every step and names the slowest";
    Fit View CadFit "" true "Alles zeigen" "Show All" "Ansicht passend zoomen" "Zoom to fit";
    Home View CadHome "" true "Ausgangsansicht" "Home View" "Schräg von vorn auf alles" "At an angle from the front";
    Top View CadTop "" true "Von oben" "From Above" "Senkrecht nach unten schauen" "Look straight down";
    Front View CadTop "" true "Von vorn" "From the Front" "Auf die Vorderseite schauen" "Look at the front";
    Side View CadTop "" true "Von rechts" "From the Right" "Auf die rechte Seite schauen" "Look at the right side";
    LookAt View Eye "" false "Auf Fläche schauen" "Look at Face" "Senkrecht auf die gewählte Fläche" "Straight at the selected face";
    SaveView View CadViews "" false "Ansicht merken" "Save View" "Blick, Schnitt und Sichtbarkeit unter einem Namen festhalten" "Keep camera, section and visibility under a name";
    NoteText Mark CadLeader "" true "Hinweis" "Note" "Text mit Hinweislinie, der an seiner Stelle am Modell bleibt" "Text with a leader line that stays at its spot on the model";
    NoteSize Mark CadNoteSize "" true "Maß am Modell" "Model Dimension" "Abstand zweier Stellen als Maßlinie am Modell" "Distance between two spots as a dimension line on the model";
    NoteNumber Mark CadNoteNumber "" true "Nummer" "Number" "Fortlaufende Nummern mit Hinweislinie" "Consecutive numbers with a leader line";
    Labels Mark Eye "" true "Beschriftung zeigen" "Show Labels" "Hinweise, Maße und Nummern zeigen, auch in gerenderten Bildern und Strichzeichnungen" "Show notes, dimensions and numbers, also in rendered images and line drawings";
    Coats View CadCoats "" true "Oberflächen-Bibliothek" "Surface Library" "Fertige Metalle, Hölzer, Steine, Stoffe, Leder, Lacke und Glas zum Aufziehen auf Körper" "Ready metals, woods, stones, fabrics, leathers, lacquers and glass to drag onto bodies";
    Live View CadLive "" true "Gerenderte Ansicht" "Rendered View" "Licht, Schatten und Spiegelungen direkt in der Ansicht; das Bild wird feiner, solange sie stillsteht" "Light, shadows and reflections right in the view; the image refines while it stands still";
    Quad View CadQuad "" false "Vier Ansichten" "Four Views" "Schräg, von oben, von vorn und von rechts nebeneinander" "Angled, top, front and right side by side";
    Alike Pick CadAlike "" true "Gleiche wählen" "Select Similar" "Alle Kanten oder Flächen gleicher Art und Größe" "All edges or faces of the same kind and size";
    Chain Pick CadChain "" true "Kantenzug wählen" "Select Edge Chain" "Alle Kanten, die ohne Knick anschließen" "All edges that continue without a kink";
    KeepSet Pick CadSet "" false "Auswahl merken" "Save Selection" "Auswahl unter einem Namen festhalten" "Keep the selection under a name";
    Persp View CadPersp "" false "Perspektive" "Perspective" "Perspektivisch oder parallel darstellen" "Perspective or parallel projection";
    Edges View CadEdges "" false "Kanten zeigen" "Show Edges" "Körperkanten nachzeichnen" "Draw the edges of bodies";
    Wire View CadMesh "" false "Drahtgitter" "Wireframe" "Nur Kanten, ohne Flächen" "Edges only, no faces";
    Origin View CadAxis "" false "Grundebenen zeigen" "Show Origin Planes" "Die drei Grundebenen einblenden" "Show the three origin planes";
    DrawSelect Draw PathSelect "V" true "Auswählen" "Select" "Punkte und Linien wählen und ziehen" "Select and drag points and lines";
    DrawLine Draw Line "L" true "Linie" "Line" "Linienzug, Doppelklick oder Esc beendet ihn" "Connected lines, double-click or Esc ends them";
    DrawRect Draw Rect "R" true "Rechteck" "Rectangle" "Über zwei Ecken" "From two corners";
    DrawRectMid Draw CadRectMid "" true "Rechteck aus der Mitte" "Center Rectangle" "Mitte und Ecke" "Center and corner";
    DrawRect3 Draw CadRect3 "" false "Gedrehtes Rechteck" "Rotated Rectangle" "Grundseite und Höhe" "Base side and height";
    DrawCircle Draw CadCircle "C" true "Kreis" "Circle" "Mitte und Radius" "Center and radius";
    DrawCircle2 Draw CadCircle2 "" false "Kreis über Durchmesser" "Two-Point Circle" "Zwei gegenüberliegende Punkte" "Two opposite points";
    DrawCircle3 Draw CadCircle3 "" false "Kreis durch drei Punkte" "Three-Point Circle" "Drei Punkte auf dem Rand" "Three points on the rim";
    CircleTan2 Draw CadCircleTan "" false "Kreis an zwei Linien" "Two-Tangent Circle" "Berührt zwei Linien, Größe frei wählbar" "Touches two lines, any size";
    CircleTan3 Draw CadCircleTan3 "" false "Kreis an drei Linien" "Three-Tangent Circle" "Berührt drei Linien" "Touches three lines";
    DrawArc Draw CadArc "A" true "Bogen durch drei Punkte" "Three-Point Arc" "Anfang, Ende und ein Punkt darauf" "Start, end and a point on it";
    DrawArcMid Draw CadArcMid "" false "Bogen um Mitte" "Center Arc" "Mitte, Anfang und Ende" "Center, start and end";
    DrawArcOn Draw CadArcOn "" false "Bogen tangential" "Tangent Arc" "Setzt eine Linie oder einen Bogen ohne Knick fort" "Continues a line or arc without a kink";
    DrawPolygon Draw Polygon "" true "Vieleck" "Polygon" "Gleichmäßiges Vieleck um eine Mitte" "Regular polygon around a center";
    PolygonSide Draw CadPolySide "" false "Vieleck über Seite" "Edge Polygon" "Gleichmäßiges Vieleck über einer gezeichneten Seite" "Regular polygon on a drawn side";
    DrawSlot Draw CadSlot "" true "Langloch" "Slot" "Zwei Mitten und Breite" "Two centers and a width";
    SlotArc Draw CadSlotArc "" false "Langloch als Bogen" "Arc Slot" "Mitte, Anfang, Ende und Breite" "Center, start, end and width";
    DrawEllipse Draw Ellipse "" false "Ellipse" "Ellipse" "Mitte, lange Achse, Breite" "Center, long axis, width";
    DrawSpline Draw Curve "" false "Weiche Kurve" "Spline" "Durch beliebig viele Punkte, Doppelklick beendet" "Through any number of points, double-click ends it";
    DrawHandles Draw CadHandles "" false "Weiche Kurve mit Griffen" "Spline with Handles" "An jedem Punkt lassen sich Richtung und Schwung ziehen" "Direction and swing can be dragged at every point";
    DrawControl Draw CadControl "" false "Kurve mit Kontrollpunkten" "Control Point Spline" "Die Punkte ziehen die Kurve an, ohne auf ihr zu liegen" "The points attract the curve without lying on it";
    DrawConic Draw CadConic "" false "Kegelschnitt" "Conic Curve" "Anfang, Ende, Ecke und Fülle: Ellipse, Parabel oder Hyperbel" "Start, end, corner and fullness: ellipse, parabola or hyperbola";
    DrawBlend Draw CadBlend "" false "Übergangskurve" "Blend Curve" "Verbindet zwei Kurven ohne Knick" "Joins two curves without a kink";
    DrawPoint Draw CadPoint "" false "Punkt" "Point" "Etwa für Bohrungen" "For holes, for example";
    DrawText Draw Text "T" true "Text" "Text" "Schrift als Profil zum Extrudieren" "Lettering as a profile to extrude";
    Project Draw CadProject "P" false "Kante übernehmen" "Project Edge" "Körperkanten in die Skizze übertragen" "Copy body edges into the sketch";
    TakeCut Draw CadSection "" false "Schnitt übernehmen" "Take Section" "Was die Ebene der Skizze aus den sichtbaren Körpern schneidet, als Linien und Bögen übernehmen" "Take what the sketch plane cuts out of the visible bodies as lines and arcs";
    Dim Change CadDim "D" true "Bemaßen" "Dimension" "Linie, Kreis oder zwei Punkte anklicken und Maß eingeben" "Click a line, a circle or two points and enter the size";
    Trim Change CadTrim "X" true "Stutzen" "Trim" "Linienstück bis zur nächsten Kreuzung entfernen" "Remove a piece up to the next crossing";
    Extend Change CadExtend "" false "Verlängern" "Extend" "Linie bis zur nächsten Kurve verlängern" "Lengthen a line to the next curve";
    Break Change CadBreak "" false "Auftrennen" "Break" "Kurve an einer Stelle teilen" "Split a curve at a point";
    Round Change CadRound "" true "Ecke verrunden" "Fillet Corner" "Zwei Linien mit einem Bogen verbinden" "Join two lines with an arc";
    Bevel Change CadBevel "" false "Ecke abschrägen" "Chamfer Corner" "Ecke gerade abschneiden" "Cut a corner straight";
    Offset Change CadOffset "O" true "Versetzen" "Offset" "Linienzug in gleichem Abstand kopieren" "Copy a chain at an even distance";
    Flip Change CadMirror "" false "Spiegeln an Linie" "Mirror at Line" "Auswahl an der zuletzt gewählten Linie spiegeln" "Mirror the selection at the line picked last";
    Shift Change Move "" false "Verschieben, drehen, skalieren" "Move, Rotate, Scale" "Auswahl mit genauen Werten bewegen oder kopieren" "Move or copy the selection with exact values";
    GridCopy Change CadPatRect "" false "Muster in Reihen" "Pattern in Rows" "Auswahl in Spalten und Reihen wiederholen" "Repeat the selection in columns and rows";
    RingCopy Change CadPatCirc "" false "Muster im Kreis" "Pattern in a Circle" "Auswahl um eine Mitte wiederholen" "Repeat the selection around a center";
    Aux Change CadAux "" true "Hilfslinie" "Construction Line" "Zwischen Profil- und Hilfslinie wechseln" "Switch between profile and construction line";
    RuleFlat Rule CadHoriz "" true "Waagerecht oder senkrecht" "Horizontal or Vertical" "Linie oder zwei Punkte ausrichten" "Align a line or two points";
    RuleSame Rule CadSame "" true "Zusammenlegen" "Coincident" "Punkte verbinden oder auf eine Kurve setzen" "Join points or put them on a curve";
    RuleParallel Rule CadParallel "" false "Parallel" "Parallel" "Zwei Linien gleich ausrichten" "Give two lines the same direction";
    RulePerp Rule CadPerp "" false "Rechtwinklig" "Perpendicular" "Zwei Linien im rechten Winkel" "Two lines at a right angle";
    RuleTangent Rule CadTangent "" false "Tangential" "Tangent" "Linie und Kreis berühren sich ohne Knick" "Line and circle touch without a kink";
    RuleEqual Rule CadEqual "" true "Gleich groß" "Equal" "Gleiche Länge oder gleicher Radius" "Same length or same radius";
    RuleMiddle Rule CadMiddle "" false "Mittelpunkt" "Midpoint" "Punkt in die Mitte einer Linie" "Point at the middle of a line";
    RuleConc Rule CadRings "" false "Gemeinsame Mitte" "Concentric" "Zwei Kreise um denselben Punkt" "Two circles around the same point";
    RuleCol Rule CadCollinear "" false "In einer Flucht" "Collinear" "Zwei Linien auf derselben Geraden" "Two lines on the same straight line";
    RuleSym Rule CadMirror "" false "Symmetrisch" "Symmetric" "Zwei Punkte zu einer Linie" "Two points about a line";
    RuleFix Rule Lock "" true "Festhalten" "Fix" "Punkt an seiner Stelle halten" "Keep a point in place";
    SheetNew Sheet CadSheetNew "" false "Neues Blatt" "New Sheet" "Weiteres Zeichnungsblatt anlegen" "Add another drawing sheet";
    ViewBase Sheet CadBox "" false "Ansicht einfügen" "Insert View" "Modell von vorn, oben, schräg oder wie in der 3D-Ansicht" "Model from the front, top, at an angle or as in the 3D view";
    ViewSide Sheet CadSheetSide "" false "Ansicht ableiten" "Projected View" "Eine vorhandene Ansicht zur Seite klappen" "Fold an existing view out to the side";
    ViewCut Sheet CadSheetCut "" false "Schnittansicht" "Section View on Sheet" "Schnitt entlang einer Linie, auch mit Stufen oder nur zur Hälfte" "Section along a line, also stepped or half";
    ViewZoom Sheet CadSheetZoom "" false "Einzelheit" "Detail View" "Eine kleine Stelle vergrößert daneben zeigen" "Show a small area enlarged beside it";
    SheetTable Sheet CadList "" false "Stückliste auf dem Blatt" "Parts Table" "Tabelle über dem Schriftfeld ein- oder ausblenden" "Show or hide the table above the title block";
    SheetOut Sheet CadSheetOut "" false "Zeichnung ausgeben" "Export Drawing" "Als PDF, DXF oder SVG sichern" "Save as PDF, DXF or SVG";
    SheetDim Note CadDim "D" false "Maß setzen" "Add Dimension" "Kante, Kreis, zwei Punkte oder zwei Kanten anklicken" "Click an edge, a circle, two points or two edges";
    SheetAuto Note CadDimAuto "" false "Automatisch bemaßen" "Dimension Automatically" "Außenmaße, Bohrungen und Mittellinien setzen" "Add overall sizes, holes and center lines";
    SheetCross Note CadCross "" false "Mittellinie" "Center Line" "Kreis, runde Fläche oder zwei Punkte anklicken" "Click a circle, a round face or two points";
    SheetText Note CadNote "T" false "Hinweistext" "Text Note" "Text mit Hinweislinie oder frei auf dem Blatt" "Text with a leader or free on the sheet";
    SheetRough Sign CadRough "" false "Oberflächenzeichen" "Surface Finish Symbol" "Rauheit einer Fläche angeben" "State the roughness of a face";
    SheetWeld Sign CadWeld "" false "Schweißzeichen" "Welding Symbol" "Naht mit Art, Dicke und Länge" "Seam with type, size and length";
    SheetFrame Sign CadFrame "" false "Form- und Lagetoleranz" "Geometric Tolerance" "Rahmen mit Zeichen, Wert und Bezügen" "Frame with symbol, value and datums";
    SheetDatum Sign CadDatum "" false "Bezug" "Datum" "Fläche oder Kante als Bezug kennzeichnen" "Mark a face or edge as a datum";
    SheetBalloon Sign CadBalloon "" false "Positionsnummer" "Balloon" "Nummer eines Teils aus der Stückliste" "Number of a part from the parts list";
    SheetBalloons Sign CadBalloons "" false "Alle Teile nummerieren" "Number All Parts" "Positionsnummern für alle Teile setzen" "Add balloons for all parts";
}

impl Group {
    /// Grundfarbe der Werkzeugsymbole.
    fn tone(self) -> Color32 {
        match self {
            Group::Sketch | Group::Draw | Group::Output | Group::Sheet => icons::GREEN,
            Group::Build | Group::Check | Group::Kit | Group::Metal | Group::House | Group::Make | Group::Calc => icons::ORANGE,
            Group::Insert | Group::Rule | Group::Asm | Group::Skin | Group::Pick | Group::Sign => icons::VIOLET,
            Group::Create | Group::Modify | Group::Repeat | Group::Change | Group::View | Group::Mark | Group::Note => icons::BLUE,
        }
    }
}
impl CadCmd {
    pub fn tone(self) -> Color32 {
        self.group().tone()
    }
    /// Zeichnet das farbige Symbol.
    pub fn paint(self, p: &Painter, r: Rect, fade: f32) {
        icons::paint_color(p, r, self.icon(), self.group().tone(), fade);
    }
    /// Knopf mit farbigem Symbol und Namen darunter.
    fn button(self, g: Group, ui: &mut Ui, r: Rect, name: &std::sync::Arc<Galley>, on: bool, small: bool) -> Response {
        let k = tk();
        let x = ui.interact(r, Id::unique(("cad-tool", g, self)), Sense::click_and_drag());
        let able = ui.is_enabled();
        x.widget_info(|| WidgetInfo::selected(Role::Button, able, on, self.name()));
        if on || x.hovered() && able {
            ui.painter().rect_filled(r.shrink(1.0), k.rad(0.9), if on { k.soft } else { k.panel3 });
        }
        if on {
            ui.painter().rect_stroke(r.shrink(1.0), k.rad(0.9), Stroke::new(1.0, k.accent), StrokeKind::Inside);
        }
        let c = if small { r.center() } else { pos2(r.center().x, r.min.y + 15.0) };
        self.paint(ui.painter(), Rect::from_center_size(c, Vec2::splat(24.0)), if able { 1.0 } else { 0.4 });
        if small {
            return x;
        }
        ui.painter().galley_with_override_text_color(pos2(r.center().x, r.min.y + 29.0), name.clone(), if able { k.text } else { k.muted });
        x
    }
    pub fn shortcut(self) -> Option<Key> {
        Key::from_name(self.key()).filter(|_| !self.key().is_empty())
    }
    /// Fenster und Ansichten, die am Modell nichts bauen.
    pub fn shows(self) -> bool {
        use CadCmd::*;
        matches!(self, Variants | CutList | FlatOut | Nest | Mass | Bend | Zebra | Reach | Compare | History | Render | SaveView | Quad | Live | Inked) || matches!(self.group(), Group::Make | Group::Calc)
    }
    pub fn draws(self) -> bool {
        matches!(self.group(), Group::Draw | Group::Change | Group::Rule)
    }
    /// Arbeitet auf einem Zeichnungsblatt.
    pub fn paper(self) -> bool {
        matches!(self.group(), Group::Sheet | Group::Note | Group::Sign)
    }
    pub(super) fn hover(self) -> impl FnOnce(&mut Ui) {
        move |ui| {
            let k = self.key();
            ui.label(RichText::new(if k.is_empty() { self.name().into() } else { format!("{} ({k})", self.name()) }).strong());
            ui.label(RichText::new(self.tip()).size(11.5).color(tk().muted));
            ui.label(RichText::new(t("Rechtsklick zeigt Optionen.", "Right-click for options.")).size(11.0).color(tk().accent2));
        }
    }
}

/// Werkzeuge der Leiste; was nicht hier steht, liegt im Aufklappmenü der Gruppe.
pub(super) const MAIN: &[CadCmd] = {
    use CadCmd::*;
    &[
        Sketch, Extrude, Revolve, Box, Cylinder, Hole, PushPull, Fillet, Chamfer, Shell, Combine, Move, FreeForm, Sculpt, Gear, Joint, PatRect, PlaneOffset, Params, Measure, PrintCheck, Mill, Slice, Stress, ImportMesh, ImportCloud, ImportBoard, ExportStl, Wall, Door, Window, Gap, Slab, Roof, Stairs, Furnish, Storeys, FloorPlan, Drawing, SheetNew, ViewBase, ViewSide, ViewCut, ViewZoom, SheetTable, SheetOut, SheetDim, SheetAuto, SheetCross, SheetText, SheetRough, SheetWeld, SheetFrame, SheetDatum, SheetBalloon, SheetBalloons, DrawSelect, DrawLine, DrawRect, DrawCircle, DrawArc,
        DrawPolygon, DrawSlot, DrawText, Dim, Trim, Offset, Round, Aux, RuleFlat, RuleSame, RuleParallel, RulePerp, RuleTangent, RuleEqual,
    ]
};

/// So breit wie der längste Name mit Symbol und Taste.
fn menu_width(ui: &Ui, all: &[CadCmd]) -> f32 {
    let wide = |s: &str, n: f32| ui.painter().layout_no_wrap(s.into(), FontId::proportional(n), Color32::PLACEHOLDER).size().x;
    let name = all.iter().map(|c| wide(c.name(), 12.5)).fold(0.0, f32::max);
    let key = all.iter().map(|c| wide(c.key(), 11.5)).fold(0.0, f32::max);
    (32.0 + name + if key > 0.0 { key + 24.0 } else { 0.0 } + 12.0).ceil().max(130.0)
}

/// Höhe der Reiterzeile.
const TAB_ROW: f32 = 28.0;
type Tab = (&'static str, &'static [Group]);
const TABS: [&[Group]; 10] = [
    &[Group::Sketch, Group::Create, Group::Modify, Group::Repeat, Group::Build],
    &[Group::Skin],
    &[Group::Kit],
    &[Group::Metal],
    &[Group::House],
    &[Group::Asm],
    &[Group::Check, Group::Calc],
    &[Group::Make, Group::Output],
    &[Group::Insert],
    &[Group::View, Group::Mark, Group::Pick],
];
/// Reiter der Leiste mit ihren Gruppen.
fn tabs() -> [Tab; 10] {
    let n = [t("Modell", "Model"), Group::Skin.name(), Group::Kit.name(), Group::Metal.name(), Group::House.name(), Group::Asm.name(), Group::Check.name(), t("Fertigen und Ausgeben", "Make and Export"), Group::Insert.name(), Group::View.name()];
    std::array::from_fn(|i| (n[i], TABS[i]))
}

impl App {
    pub fn cad_shows(&self, c: CadCmd) -> bool {
        !self.set.simple || c.simple()
    }
    fn cad_marked(&self, c: CadCmd) -> Option<bool> {
        let d = self.m()?;
        Some(match c {
            CadCmd::Persp => d.cam.persp,
            CadCmd::Edges => d.edges,
            CadCmd::Wire => d.wire,
            CadCmd::Origin => d.origin,
            CadCmd::Section => d.section.is_some(),
            CadCmd::PrintCheck => d.check.is_some(),
            CadCmd::Measure => matches!(d.mode, Mode::Measure(_)),
            CadCmd::Play => d.play.is_some(),
            CadCmd::Sketch => matches!(d.mode, Mode::Place),
            CadCmd::Joint => matches!(d.mode, Mode::Join(_)),
            CadCmd::Study => d.film.is_some(),
            CadCmd::Mill | CadCmd::Slice | CadCmd::Stress | CadCmd::Warm | CadCmd::Tune | CadCmd::Lighten => d.bench.as_ref().is_some_and(|b| b.cmd(d) == c),
            CadCmd::Explode => d.apart,
            CadCmd::Mass => d.mass,
            CadCmd::Zebra => d.zebra,
            CadCmd::Bend => d.probe.as_ref().is_some_and(|p| p.what == Probe::Bend),
            CadCmd::Reach => d.probe.as_ref().is_some_and(|p| matches!(p.what, Probe::Reach(..))),
            CadCmd::Compare => d.diff.is_some(),
            CadCmd::Quad => d.quad.is_some(),
            CadCmd::Live => d.live.is_some(),
            CadCmd::Labels => d.labels,
            CadCmd::NoteText | CadCmd::NoteSize | CadCmd::NoteNumber => matches!(&d.mode, Mode::Mark(m) if super::mark::note_name(m.sort) == c.name()),
            CadCmd::Coats => self.cad.shelf.open,
            CadCmd::StepsWide => self.set.steps_large,
            CadCmd::StepsList => self.set.steps_list,
            CadCmd::Drawing => matches!(d.mode, Mode::Sheet(_)),
            CadCmd::SheetTable => match &d.mode {
                Mode::Sheet(e) => d.design.model.sheets.iter().any(|s| s.id == e.id && s.table),
                _ => false,
            },
            c if c.paper() => match &d.mode {
                Mode::Sheet(e) => e.tool == Some(c),
                _ => false,
            },
            c if c.draws() => match &d.mode {
                Mode::Sketch(s) => s.tool == c,
                _ => false,
            },
            _ => return None,
        })
    }

    /// Leiste unter dem Menü: oben Reiter, darunter je Gruppe die Werkzeuge mit Namen. Der Gruppenname öffnet die ganze Liste.
    pub fn cad_ribbon(&mut self, ui: &mut Ui) {
        let sketching = matches!(self.m().map(|d| &d.mode), Some(Mode::Sketch(_)));
        let paper = matches!(self.m().map(|d| &d.mode), Some(Mode::Sheet(_)));
        let k = tk();
        let slim_id = Id::unique("cad-ribbon-slim");
        let slim = ui.data_mut(|d| *d.get_persisted_mut_or(slim_id, false));
        let mut tab = self.cad.tab.min(TABS.len() - 1);
        let own = paper || sketching;
        let mut aside = own && self.cad.aside;
        let fold = std::cell::Cell::new(false);
        let head = Rect::from_min_size(ui.max_rect().min, vec2(ui.max_rect().width(), TAB_ROW * k.density));
        let mut top = ui.new_child(UiBuilder::new().id_salt("cad-tabs").max_rect(head).layout(Layout::left_to_right(Align::Center)));
        {
            let ui = &mut top;
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.add_space(8.0);
            let lift = self.cad.lift.is_some();
            let entry = |ui: &mut Ui, name: &str, on: bool| {
                let text = ui.painter().layout_no_wrap(name.into(), if on { semibold(12.5) } else { FontId::proportional(12.5) }, Color32::PLACEHOLDER);
                let (r, x) = ui.allocate_exact_size(vec2(text.size().x + 20.0, head.height()), Sense::click());
                x.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, name));
                ui.painter().galley_with_override_text_color(r.center() - text.size() / 2.0, text, if on { k.accent2 } else if x.hovered() { k.text } else { k.muted });
                if on {
                    ui.painter().hline(r.x_range().shrink(8.0), r.max.y - 1.0, Stroke::new(2.0, k.accent));
                }
                fold.set(fold.get() | x.double_clicked());
                // Ein gezogenes Werkzeug öffnet den Reiter, über den es kommt.
                x.clicked() || lift && !on && ui.input(|i| i.pointer.latest_pos()).is_some_and(|p| r.contains(p))
            };
            // Skizze und Blatt haben einen eigenen Reiter; die übrigen bleiben daneben erreichbar.
            if own && entry(ui, if paper { Group::Sheet.name() } else { t("Skizze zeichnen", "Draw Sketch") }, !aside) {
                aside = false;
                fold.set(slim || fold.get());
            }
            for (i, (name, groups)) in tabs().into_iter().enumerate() {
                if CadCmd::ALL.iter().any(|c| groups.contains(&c.group()) && self.cad_shows(*c)) && entry(ui, name, i == tab && (aside || !own)) {
                    (tab, aside) = (i, own);
                    // Bei eingeklappter Leiste zeigt ein Klick auf einen anderen Reiter sie wieder.
                    fold.set(slim || fold.get());
                }
            }
            let r = Rect::from_center_size(pos2(head.max.x - 18.0, head.center().y), Vec2::splat(22.0));
            let x = ui.interact(r, slim_id.with("knopf"), Sense::click());
            let name = if slim { t("Werkzeuge zeigen", "Show tools") } else { t("Werkzeuge einklappen", "Collapse tools") };
            x.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
            super::panels::fold(ui.painter(), r.center(), !slim, if x.hovered() { k.text } else { k.muted });
            fold.set(fold.get() | x.on_hover_text(name).clicked());
        }
        (self.cad.tab, self.cad.aside) = (tab, aside);
        if fold.get() {
            ui.data_mut(|d| d.insert_persisted(slim_id, !slim));
        }
        if slim {
            return;
        }
        let body = Rect::from_min_max(head.left_bottom(), ui.max_rect().max);
        let mut low = ui.new_child(UiBuilder::new().id_salt("cad-tools").max_rect(body).layout(Layout::left_to_right(Align::Min)));
        let ui = &mut low;
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(8.0);
        if paper || sketching {
            let mut done = None;
            ui.allocate_ui_with_layout(vec2(108.0, body.height()), Layout::top_down(Align::Min), |ui| {
                ui.add_space(6.0);
                ui.spacing_mut().item_spacing.y = 4.0;
                if primary(ui, if paper { t("Zurück zum Modell", "Back to Model") } else { t("Skizze fertig", "Finish Sketch") }).clicked() {
                    done = Some(true);
                }
                if sketching && ui.button(t("Verwerfen", "Discard")).clicked() {
                    done = Some(false);
                }
            });
            match done {
                Some(_) if paper => return self.cad_rest(),
                Some(keep) => return self.sketch_done(keep),
                None => ui.add_space(8.0),
            }
        }
        let groups: &[Group] = if aside { tabs()[tab].1 } else if paper { &[Group::Sheet, Group::Note, Group::Sign] } else if sketching { &[Group::Draw, Group::Change, Group::Rule] } else { tabs()[tab].1 };
        let mut go = None;
        // Selbst gewählte Werkzeuge zuerst, dann die wichtigen; die übrigen folgen, solange Platz ist.
        let list: Vec<(Group, Vec<CadCmd>, Vec<(CadCmd, std::sync::Arc<Galley>, f32)>)> = groups
            .iter()
            .map(|g| {
                let all = self.ribbon_menu(*g);
                let show = self.ribbon_quick(*g, &all).into_iter().map(|c| {
                    let mut job = text::LayoutJob::simple(c.name().into(), FontId::proportional(10.5), Color32::PLACEHOLDER, 78.0);
                    (job.halign, job.wrap.max_rows) = (Align::Center, 2);
                    let g = ui.painter().layout_job(job);
                    let w = if self.set.ways.is_small(c) { 34.0 } else { (g.size().x + 8.0).max(50.0) };
                    (c, g, w)
                });
                (*g, all.clone(), show.collect())
            })
            .filter(|g: &(Group, Vec<CadCmd>, _)| !g.1.is_empty())
            .collect();
        let names: Vec<_> = list.iter().map(|g| ui.painter().layout_no_wrap(g.0.name().into(), FontId::proportional(11.0), Color32::PLACEHOLDER)).collect();
        let wide = |i: usize, n: usize| list[i].2[..n].iter().map(|c| c.2).sum::<f32>().max(names[i].size().x + 24.0) + 13.0;
        let window = groups.contains(&Group::View);
        let liked = if aside || !(paper || sketching) { self.liked() } else { vec![] };
        if !liked.is_empty() {
            self.liked_group(ui, &liked, body.height(), &mut go);
        }
        let room = ui.available_width() - 8.0 - if window { 150.0 } else { 0.0 };
        let mut count = vec![0; list.len()];
        let own: Vec<bool> = list.iter().map(|g| self.ribbon_own(g.0)).collect();
        for pass in 0..3 {
            let mut full = vec![false; list.len()];
            while full.contains(&false) {
                for i in 0..list.len() {
                    let next = count[i];
                    if list[i].2.get(next).is_none_or(|c| !own[i] && (pass == 0 || pass == 1 && !MAIN.contains(&c.0))) {
                        full[i] = true;
                    }
                    if full[i] {
                        continue;
                    }
                    count[i] += 1;
                    if (0..list.len()).map(|i| wide(i, count[i])).sum::<f32>() > room {
                        count[i] = next;
                        full[i] = true;
                    }
                }
            }
        }
        let mut spots = ribbon::Spots::default();
        let foot = 20.0;
        for (i, (g, all, show)) in list.iter().enumerate() {
            let w = wide(i, count[i]);
            let (area, _) = ui.allocate_exact_size(vec2(w, body.height()), Sense::hover());
            let mut x = area.min.x;
            let mut edges = vec![x];
            // Beim Umstellen bleibt stehen, was gerade zu sehen ist.
            let firm = count[i].max(if own[i] { show.len() } else { show.iter().filter(|c| MAIN.contains(&c.0)).count() });
            let quick: Vec<CadCmd> = show[..firm].iter().map(|c| c.0).collect();
            for (c, name, w) in &show[..count[i]] {
                let r = Rect::from_min_size(pos2(x, area.min.y + 3.0), vec2(*w, area.height() - foot - 4.0));
                x += w;
                edges.push(x);
                let on = self.cad_marked(*c) == Some(true);
                let b = c.button(*g, ui, r, name, on, self.set.ways.is_small(*c));
                if b.drag_started() {
                    self.cad.lift = Some(ribbon::Lift { tool: *c, from: Some(*g) });
                }
                Popup::context_menu(&b).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| self.ribbon_context(ui, *g, Some((*c, &quick))));
                if b.on_hover_ui(c.hover()).clicked() {
                    go = Some(*c);
                }
            }
            spots.rows.push(ribbon::Row { group: *g, rect: Rect::from_min_max(area.min, pos2(area.max.x, area.max.y - foot)), edges, quick: quick.clone() });
            let r = Rect::from_min_max(pos2(area.min.x, area.max.y - foot), pos2(area.max.x - 13.0, area.max.y - 2.0));
            let b = ui.interact(r, Id::unique(("cad-group", g.name())), Sense::click());
            b.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{} …", g.name())));
            if b.hovered() {
                ui.painter().rect_filled(r, k.rad(0.6), k.panel3);
            }
            let col = if b.hovered() { k.text } else { k.muted };
            let left = r.center().x - (names[i].size().x + 13.0) / 2.0;
            ui.painter().galley_with_override_text_color(pos2(left, r.center().y - names[i].size().y / 2.0), names[i].clone(), col);
            super::panels::fold(ui.painter(), pos2(left + names[i].size().x + 8.0, r.center().y), true, col);
            if i + 1 < list.len() {
                ui.painter().vline(area.max.x - 6.5, (area.min.y + 8.0)..=(area.max.y - 6.0), Stroke::new(1.0, k.border));
            }
            let w = menu_width(ui, all);
            let more = self.cad.options.filter(|o| all.contains(o));
            let open = Popup::menu(&b).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                // Ein Rechtsklick auf eine Zeile zeigt an derselben Stelle die Optionen des Werkzeugs.
                if let Some(c) = more {
                    if super::menu::back(ui, c) {
                        self.cad.options = None;
                    }
                    self.ribbon_context(ui, *g, Some((c, &quick)));
                    return (vec![], Rect::NOTHING);
                }
                ui.set_width(w);
                let mut lines = vec![];
                let area = ScrollArea::vertical().max_height(560.0).show(ui, |ui| {
                    for c in all {
                        let r = self.cad_item(ui, *c, &mut go);
                        if r.drag_started() {
                            self.cad.lift = Some(ribbon::Lift { tool: *c, from: None });
                        }
                        if r.secondary_clicked() {
                            self.cad.options = Some(*c);
                        }
                        lines.push(r.rect);
                    }
                });
                if self.ribbon_moved(*g) {
                    ui.separator();
                    if ui.add(Button::new(t("Reihenfolge zurücksetzen", "Reset Order")).wrap_mode(TextWrapMode::Extend)).clicked() {
                        self.ribbon_reset_menu(*g);
                        ui.close();
                    }
                }
                (lines, area.inner_rect)
            });
            if open.is_none() && more.is_some() {
                self.cad.options = None;
            }
            if let Some(o) = open.filter(|_| more.is_none()) {
                let (lines, view) = o.inner;
                spots.menu = Some(ribbon::Menu { group: *g, rect: o.response.rect, view, lines, all: all.clone() });
            }
            // Eigene Kennung, sonst teilte es sich den Zustand mit dem Aufklappmenü.
            Popup::context_menu(&b).id(b.id.with("order")).show(|ui| self.ribbon_context(ui, *g, None));
            b.on_hover_text(t("Alle Werkzeuge der Gruppe. Ziehen ordnet Werkzeuge im Menü und in der Leiste.", "All tools of the group. Drag to arrange tools in the menu and the toolbar."));
        }
        self.ribbon_drag(ui.ctx(), &spots);
        let mut act = None;
        if window {
            self.window_group(ui, body.height(), foot, &mut act);
        }
        if let Some(c) = act {
            self.run(c);
        }
        if let Some(c) = go {
            self.cad_run(c);
        }
    }
    /// Gruppe „Fenster“ im Reiter „Ansicht“: Aussehen, Sprache und Umfang der Oberfläche.
    fn window_group(&self, ui: &mut Ui, h: f32, foot: f32, go: &mut Option<Cmd>) {
        use Cmd::*;
        let k = tk();
        let (area, _) = ui.allocate_exact_size(vec2(144.0, h), Sense::hover());
        ui.painter().vline(area.min.x - 6.5, (area.min.y + 8.0)..=(area.max.y - 6.0), Stroke::new(1.0, k.border));
        let row = (h - foot - 6.0) / 3.0;
        let list = [
            (t("Theme", "Theme"), self.set.theme.name(), Theme::ALL.map(SetTheme).to_vec()),
            (t("Sprache", "Language"), lang().name(), Lang::ALL.map(Language).to_vec()),
            (t("Umfang", "Features"), if self.set.simple { t("Einfach", "Simple") } else { t("Experte", "Expert") }, vec![X(Extra::Simple), X(Extra::Expert)]),
        ];
        let entry = |ui: &mut Ui, c: Cmd, go: &mut Option<Cmd>| {
            let mark = match c {
                X(Extra::Simple) => Some(self.set.simple),
                X(Extra::Expert) => Some(!self.set.simple),
                SetTheme(x) => Some(self.set.theme == x),
                Language(x) => Some(lang() == x),
                _ => None,
            };
            menu_item(ui, c, c.name(), true, mark, go);
        };
        for (i, (name, now, all)) in list.into_iter().enumerate() {
            let r = Rect::from_min_size(area.min + vec2(0.0, 3.0 + row * i as f32), vec2(area.width() - 8.0, row));
            let b = ui.interact(r, Id::unique(("cad-window", i)), Sense::click());
            b.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{name}: {now}")));
            if b.hovered() {
                ui.painter().rect_filled(r, k.rad(0.6), k.panel3);
            }
            ui.painter().text(r.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, name, FontId::proportional(11.0), k.muted);
            ui.painter().text(r.left_center() + vec2(58.0, 0.0), Align2::LEFT_CENTER, now, FontId::proportional(11.0), k.text);
            super::panels::fold(ui.painter(), r.right_center() - vec2(9.0, 0.0), true, k.muted);
            Popup::menu(&b).show(|ui| all.into_iter().for_each(|c| entry(ui, c, go)));
        }
        let name = t("Fenster", "Window");
        let r = Rect::from_min_max(pos2(area.min.x, area.max.y - foot), pos2(area.max.x - 8.0, area.max.y - 2.0));
        let b = ui.interact(r, Id::unique("cad-window"), Sense::click());
        b.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{name} …")));
        if b.hovered() {
            ui.painter().rect_filled(r, k.rad(0.6), k.panel3);
        }
        let col = if b.hovered() { k.text } else { k.muted };
        let at = ui.painter().text(r.center() - vec2(6.0, 0.0), Align2::CENTER_CENTER, name, FontId::proportional(11.0), col);
        super::panels::fold(ui.painter(), pos2(at.max.x + 8.0, r.center().y), true, col);
        Popup::menu(&b).show(|ui| [ZoomIn, ZoomOut, HidePanels, Fullscreen].into_iter().for_each(|c| entry(ui, c, go)));
    }
    /// Höhe der Leiste, eingeklappt nur die Reiter.
    pub fn ribbon_height(ui: &Ui) -> f32 {
        let slim = ui.data_mut(|d| *d.get_persisted_mut_or(Id::unique("cad-ribbon-slim"), false));
        TAB_ROW * tk().density + if slim { 0.0 } else { 82.0 }
    }
    fn cad_item(&self, ui: &mut Ui, c: CadCmd, go: &mut Option<CadCmd>) -> Response {
        let k = tk();
        let on = self.cad_marked(c) == Some(true);
        if recording() {
            let key = Key::from_name(c.key()).and_then(|k| crate::system::keys(Modifiers::NONE, k));
            note(ui, Pick::Model(c), c.name(), true, on, key);
            return ui.allocate_response(Vec2::ZERO, Sense::hover());
        }
        let (r, s) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click_and_drag());
        s.widget_info(|| WidgetInfo::selected(Role::Button, true, on, c.name()));
        if s.hovered() || on {
            ui.painter().rect_filled(r, k.rad(0.6), if on { k.soft } else { k.panel3 });
        }
        c.paint(ui.painter(), Rect::from_center_size(r.left_center() + vec2(15.0, 0.0), Vec2::splat(18.0)), 1.0);
        ui.painter().text(r.left_center() + vec2(32.0, 0.0), Align2::LEFT_CENTER, c.name(), FontId::proportional(12.5), k.text);
        ui.painter().text(r.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, c.key(), FontId::proportional(11.5), k.muted);
        let s = s.on_hover_ui(c.hover());
        if s.clicked() {
            *go = Some(c);
            ui.close();
        }
        s
    }

    /// Alle Werkzeuge einer Gruppe untereinander.
    fn cad_items(&self, ui: &mut Ui, g: Group, go: &mut Option<CadCmd>) {
        let all = self.ribbon_menu(g);
        if !recording() {
            ui.set_width(menu_width(ui, &all));
        }
        all.into_iter().for_each(|c| _ = self.cad_item(ui, c, go));
    }

    pub fn cad_menu(&mut self, ui: &mut Ui) {
        use Cmd::*;
        let (mut go, mut act) = (None, None);
        let has = self.m().is_some();
        MenuBar::new().ui(ui, |ui| {
            sub(ui, t("Datei", "File"), |ui| {
                ui.set_min_width(230.0);
                for (n, c) in [(t("Neues 3D-Modell", "New 3D Model"), X(Extra::NewModel)), (t("Neues Bild …", "New Image…"), New), (Extra::Photos.name(), X(Extra::Photos))] {
                    menu_item(ui, c, n.into(), has, None, &mut go);
                }
                menu_item(ui, Open, Open.name(), has, None, &mut go);
                ui.add_enabled_ui(!self.set.recent.is_empty(), |ui| sub(ui, t("Zuletzt verwendet", "Open Recent"), |ui| recent(ui, self, &mut go)));
                crate::custom::line(ui);
                for c in [Save, SaveAs] {
                    menu_item(ui, c, c.name(), has || !c.needs_doc(), None, &mut go);
                }
                for g in [Group::Insert, Group::Output] {
                    ui.add_enabled_ui(has, |ui| {
                        sub(ui, g.name(), |ui| self.cad_items(ui, g, &mut act));
                    });
                }
                crate::custom::line(ui);
                for c in [Close, Quit] {
                    menu_item(ui, c, c.name(), has, None, &mut go);
                }
            });
            sub(ui, t("Bearbeiten", "Edit"), |ui| {
                ui.set_min_width(230.0);
                for c in [Undo, Redo] {
                    menu_item(ui, c, c.name(), has, None, &mut go);
                }
                crate::custom::line(ui);
                for c in [Cut, Copy, Paste, Clear] {
                    menu_item(ui, c, if c == Clear { t("Löschen", "Delete").into() } else { c.name() }, has, None, &mut go);
                }
                crate::custom::line(ui);
                sub(ui, Group::Pick.name(), |ui| self.cad_items(ui, Group::Pick, &mut act));
                crate::custom::line(ui);
                sub(ui, t("Erweiterungen", "Extensions"), |ui| self.ext_menu(ui, &mut go));
                for c in [X(Extra::Assistant), Palette, Prefs] {
                    menu_item(ui, c, c.name(), true, None, &mut go);
                }
            });
            sub(ui, t("Hilfe", "Help"), |ui| {
                ui.set_min_width(200.0);
                for c in [X(Extra::Help), X(Extra::Intro), Palette, X(Extra::Connect), CheckUpdate, Website, X(Extra::Issues), About] {
                    menu_item(ui, c, c.name(), true, None, &mut go);
                }
                crate::custom::line(ui);
                if !recording() {
                    ui.label(RichText::new(crate::mouse::help(crate::mouse::Place::Model, true)).size(11.5).color(tk().muted));
                }
            });
        });
        if let Some(c) = go {
            self.run(c);
        }
        if let Some(c) = act {
            self.cad_run(c);
        }
    }
}
