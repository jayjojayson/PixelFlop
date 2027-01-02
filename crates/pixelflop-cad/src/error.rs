//! Fehler, die die Oberfläche direkt anzeigen kann (deutsch, englisch).

macro_rules! errors {
    ($($name:ident = $de:literal, $en:literal;)*) => {
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub enum Error {
            /// Formel, die sich nicht lesen lässt.
            Formula(String),
            /// Unbekannter Parameter.
            Unknown(String),
            File(String),
            /// Meldung aus einem Bausteinskript.
            Script(String),
            $($name,)*
        }
        impl Error {
            pub fn message(&self, de: bool) -> String {
                match (self, de) {
                    (Error::Formula(s), true) => format!("Diese Angabe ist keine gültige Formel: {s}"),
                    (Error::Formula(s), false) => format!("This is not a valid formula: {s}"),
                    (Error::Unknown(s), true) => format!("Diesen Parameter gibt es nicht: {s}"),
                    (Error::Unknown(s), false) => format!("There is no such parameter: {s}"),
                    (Error::File(s), true) => format!("Dateifehler: {s}"),
                    (Error::File(s), false) => format!("File error: {s}"),
                    (Error::Script(s), true) => format!("Das Skript des Bausteins meldet: {s}"),
                    (Error::Script(s), false) => format!("The script of the part reports: {s}"),
                    $((Error::$name, true) => $de.into(), (Error::$name, false) => $en.into(),)*
                }
            }
            pub fn all() -> Vec<Error> {
                vec![Error::Formula("{}".into()), Error::Unknown("{}".into()), Error::File("{}".into()), Error::Script("{}".into()), $(Error::$name),*]
            }
        }
    };
}
errors! {
    NoSection = "Die Ebene der Skizze schneidet keinen sichtbaren Körper.", "The sketch plane does not cut any visible body.";
    Empty = "Hier ist nichts, woraus ein Körper entstehen könnte.", "There is nothing here to make a body from.";
    Inside = "Die Kamera steckt im Modell. Bitte etwas herauszoomen.", "The camera is inside the model. Please zoom out a little.";
    Squeezed = "Diese GLB-Datei ist gepackt (Draco oder Meshopt) und lässt sich so nicht lesen. Bitte ohne diese Verkleinerung ausgeben.", "This GLB file is compressed (Draco or Meshopt) and cannot be read. Please export it without that compression.";
    NotClosed = "Das Netz ist nicht geschlossen und ergibt keinen Körper.", "The mesh is not closed and does not form a body.";
    OpenSheet = "Das ist eine offene Fläche und kein Volumen. Erst verdicken oder rundum vernähen.", "This is an open surface, not a solid. Thicken it or stitch it closed first.";
    NotOpen = "Dafür braucht es eine offene Fläche.", "This needs an open surface.";
    OpenRim = "Die Kanten ergeben keinen geschlossenen Rand.", "The edges do not form a closed boundary.";
    NoCut = "Das Werkzeug trennt die Fläche nicht vollständig.", "The tool does not fully cut through the surface.";
    Failed = "Die Körper ließen sich nicht verrechnen.", "The bodies could not be combined.";
    Nothing = "Dieser Schritt ändert nichts: Er trifft keinen Körper.", "This step changes nothing: it does not touch any body.";
    AllGone = "Danach wäre nichts mehr übrig.", "Nothing would be left after this.";
    ZeroHeight = "Die Strecke oder der Winkel darf nicht null sein.", "The distance or angle must not be zero.";
    Size = "Diese Maße passen nicht zusammen oder sind nicht größer als null.", "These dimensions do not fit together or are not greater than zero.";
    Taper = "Die Schräge ist für diese Höhe zu groß.", "The taper is too large for this height.";
    CrossesAxis = "Das Profil liegt auf beiden Seiten der Drehachse.", "The profile lies on both sides of the axis.";
    PathStart = "Der Weg muss in der Ebene des Profils beginnen und quer aus ihr herausführen.", "The path must start in the plane of the profile and lead out of it.";
    PathBend = "Der Weg biegt für dieses Profil zu eng ab.", "The path bends too tightly for this profile.";
    Sections = "Dafür braucht es mindestens zwei Profile, geschlossen mindestens drei.", "This needs at least two profiles, or three when closed.";
    SectionHoles = "Profile mit Löchern lassen sich nicht verbinden.", "Profiles with holes cannot be lofted.";
    NoProfile = "Das Profil gibt es in der Skizze nicht mehr.", "The profile no longer exists in the sketch.";
    NoSketch = "Die Skizze gibt es an dieser Stelle nicht.", "The sketch does not exist at this point.";
    NoRods = "Dieser Körper hat keine scharfen Kanten. „Alle Kanten des Netzes“ einschalten.", "This body has no sharp edges. Turn on “All edges of the mesh”.";
    ManyRods = "Das wären zu viele Stäbe. Das Netz vorher vereinfachen.", "That would be too many rods. Simplify the mesh first.";
    NoFace = "Die Fläche gibt es nicht mehr.", "The face no longer exists.";
    NoEdge = "Die Kante gibt es nicht mehr.", "The edge no longer exists.";
    NoBody = "Den Körper gibt es an dieser Stelle nicht.", "The body does not exist at this point.";
    NoPlane = "Die Ebene gibt es an dieser Stelle nicht.", "The plane does not exist at this point.";
    NoAxis = "Daraus ergibt sich keine Achse.", "This does not define an axis.";
    NotFlat = "Dafür muss die Fläche eben sein.", "The face must be flat for this.";
    NotRound = "Dafür muss die Fläche ein Zylinder sein.", "The face must be a cylinder for this.";
    FilletSize = "Der Radius oder die Fase ist für diese Kante zu groß.", "The radius or chamfer is too large for this edge.";
    FilletEdge = "Diese Kante lässt sich nicht verrunden, die Flächen gehen schon glatt ineinander über.", "This edge cannot be rounded, its faces already meet smoothly.";
    Thickness = "Der Abstand ist für diesen Körper zu groß.", "The distance is too large for this body.";
    ShellRound = "Die Wand ist dicker als eine Rundung am Körper. Dünner wählen oder erst aushöhlen und dann verrunden.", "The wall is thicker than a rounded edge. Choose a thinner wall, or hollow the body first and round it afterwards.";
    NoHeal = "Die Lücke lässt sich mit den Nachbarflächen nicht schließen.", "The neighboring faces cannot close the gap.";
    NoPoint = "Der gewählte Punkt ist nicht mehr da.", "The selected point no longer exists.";
    NoRim = "Diese Fläche ist kein umlaufender Rand. Erst den Körper aushöhlen.", "This face is not a surrounding rim. Shell the body first.";
    Outside = "Das Profil ragt über die Fläche hinaus.", "The profile extends beyond the face.";
    Angle = "Dieser Winkel ist nicht möglich.", "This angle is not possible.";
    Conflict = "Das widerspricht den vorhandenen Bedingungen und Maßen.", "This conflicts with the existing constraints and dimensions.";
    Redundant = "Das ist durch die vorhandenen Bedingungen schon festgelegt.", "This is already determined by the existing constraints.";
    Pick = "Diese Auswahl passt nicht dazu.", "This selection does not fit.";
    Count = "Diese Anzahl ist nicht möglich.", "This count is not possible.";
    Damaged = "Die Datei ist beschädigt oder unvollständig.", "The file is damaged or incomplete.";
    Foreign = "Das ist keine Datei von PixelFlop. Andere Programme nutzen dieselbe Endung, vermutlich gehört sie zu einem davon.", "This is not a PixelFlop file. Other programs use the same extension, so it probably belongs to one of them.";
    Newer = "Die Datei stammt aus einer neueren Version von PixelFlop.", "This file was made with a newer version of PixelFlop.";
    NoWall = "Dort steht keine senkrechte Wand.", "There is no upright wall there.";
    NoOutline = "Dafür braucht es Wände mit gleicher Oberkante.", "This needs walls with a common top edge.";
    Outline = "Diese Dachform braucht rechtwinklige Außenwände.", "This roof shape needs outer walls at right angles.";
    Pitch = "Die Neigung muss zwischen 3° und 75° liegen, die Dicke über 0.", "The pitch must be between 3° and 75° and the thickness above 0.";
    NoWalls = "Zuerst Wände bauen.", "Build walls first.";
    Stairs = "Diese Maße ergeben keine Treppe.", "These sizes do not make a staircase.";
    NoCloud = "Aus diesen Punkten ergibt sich keine Oberfläche. Eine gröbere Feinheit wählen.", "These points do not form a surface. Choose a coarser detail.";
    NoRoom = "An der Schnittfläche ist kein Platz für die Verbinder. Durchmesser oder Tiefe verkleinern.", "There is no room for the connectors on the cut face. Reduce the diameter or the depth.";
    OpenRib = "Die Linie führt nicht bis an den Körper. Andere Seite wählen oder die Linie anders legen.", "The line does not lead to the body. Choose the other side or draw the line differently.";
    OpenLoop = "Die Gelenke lassen sich so nicht schließen.", "The joints cannot be closed this way.";
    ScriptHead = "Der Erweiterung fehlen Name oder Befehle im Kopf.", "The extension has no name or no commands in its header.";
    ScriptLimit = "Das Skript rechnet zu lange oder erzeugt zu viel und wurde angehalten.", "The script takes too long or creates too much and was stopped.";
    NotSheet = "Das ist kein Blech mit gleichmäßiger Dicke.", "This is not a sheet with an even thickness.";
    SheetEdge = "Dafür braucht es eine gerade Außenkante eines Blechs.", "This needs a straight outer edge of a sheet.";
    SheetClosed = "Das Blech läuft ringsum und lässt sich nicht abwickeln. Erst an einer Stelle auftrennen.", "The sheet runs all the way around and cannot be unfolded. Cut it open first.";
    SheetOverlap = "Flach ausgelegt überlappt sich das Blech.", "The sheet overlaps itself when laid flat.";
    FlangeShort = "Die Lasche ist für Radius, Dicke oder Abstände zu klein.", "The flange is too small for this radius, thickness or these gaps.";
    FoldPlace = "In der Biegung liegt mehr als nur flaches Blech. Linie verschieben oder Radius verkleinern.", "There is more than flat sheet in the bend. Move the line or reduce the radius.";
    FoldHits = "Nach dem Biegen stößt das Blech an sich selbst.", "The sheet would run into itself after bending.";
    Members = "Hier ist keine Linie, an der ein Profil entlanglaufen könnte.", "There is no line here for a profile to follow.";
    WeldEdge = "An dieser Kante berühren sich keine zwei Flächen für eine Naht.", "No two faces meet at this edge for a weld.";
    NestFit = "Ein Teil ist größer als die Platte.", "One part is larger than the stock sheet.";
    Loose = "Das Teil ist nicht rundum festgehalten. Mehr Flächen oder Richtungen festhalten.", "The part is not held firmly. Hold more faces or directions.";
    NoLoad = "Es wirkt noch keine Kraft.", "There is no load yet.";
    NoCool = "Es fehlt eine feste Temperatur oder Luft, die kühlt.", "A fixed temperature or cooling air is missing.";
    Stopped = "Abgebrochen.", "Cancelled.";
    Format = "Dieses 3D-Format wird nicht unterstützt.", "This 3D format is not supported.";
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message(false))
    }
}
impl std::error::Error for Error {}
