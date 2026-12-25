# Erweiterungen schreiben

Eine Erweiterung ist eine einzelne Textdatei mit der Endung `.pfext`. Sie fügt eigene Befehle zum Menü und eigene 3D-Bausteine hinzu.
Unter „Erweiterungen verwalten …“ öffnet „Eigene schreiben“ ein Beispiel, das sich gleich installieren lässt.
Geschrieben wird in [Rhai](https://rhai.rs/book/), derselben Skriptsprache wie im Skriptfenster.

## Aufbau

```rust
//@ name: Meine Erweiterung
//@ version: 1.0
//@ author: Vorname Nachname
//@ about: Ein Satz, der in der Verwaltung steht.
//@ files: ask

//@ command: rahmen | Rahmen zeichnen
//@ param: breite | Breite | 20 | 1..500 | px
//@ param: farbe | Farbe | #ffffff
fn rahmen(p) {
    let bild = current();
    let b = p.breite;
    bild.add_shape(#{ shape: "rectangle", rect: [b / 2, b / 2, bild.width - b, bild.height - b], stroke: p.farbe, stroke_width: b });
}

//@ brick: scheibe | Unterlegscheibe
//@ param: d | Schraube | 5.0 | 1..40 | mm
//@ param: t | Dicke | 1.0 | 0.4..10 | mm
fn scheibe(p) {
    cylinder(p.d * 2, p.t) - cylinder(p.d + 0.4, p.t * 3).move(0, 0, -p.t)
}
```

| Zeile | Bedeutung |
|---|---|
| `name`, `version`, `author`, `about` | Angaben für die Verwaltung. Der Name ist Pflicht, dazu mindestens ein Befehl oder Baustein. Eine Erweiterung mit demselben Namen ersetzt die vorhandene |
| `files: ask` | Die Erweiterung darf Dateien öffnen, speichern und schließen. PixelFlop fragt jedes Mal nach. Ohne diese Zeile geht es gar nicht |
| `command: funktion \| Beschriftung` | Menüpunkt, der die Funktion aufruft |
| `brick: funktion \| Beschriftung` | 3D-Baustein. Die Funktion gibt einen Körper zurück, mehrere verbindet vorher `join` |
| `param: name \| Beschriftung \| Vorgabe \| Bereich \| Einheit` | Angabe zum Befehl oder Baustein darüber. Bereich und Einheit können fehlen |

Die Vorgabe bestimmt die Art der Angabe:

| Vorgabe | Art |
|---|---|
| `2.5` oder eine Zahl mit Einheit | Zahl |
| `3` ohne Einheit | ganze Zahl |
| `true`, `false` | Schalter |
| `rund/eckig/sechseckig` | Auswahl |
| `#ffcc00` | Farbe, nur bei Befehlen |
| `"Hallo"` | Text, nur bei Befehlen |

Die Funktion bekommt alle Angaben in einem Objekt, oben `p`.

## Befehle

Befehle benutzen dieselben Funktionen wie Skripte: `current()` liefert das offene Bild oder Modell, alle Werkzeuge der KI-Anbindung
stehen als Funktionen bereit, etwa `add_text`, `apply_filter`, `add_feature` oder `add_drawing`. Jeder Aufruf lässt sich rückgängig machen.

## 3D-Bausteine

Alle Maße sind Millimeter, Winkel sind Grad. Grundkörper sitzen in x und y mittig auf dem Nullpunkt.

| Funktion | Ergebnis |
|---|---|
| `box(x, y, z)`, `cylinder(d, h)`, `cone(d1, d2, h)`, `sphere(d)`, `torus(D, d)` | Grundkörper |
| `prism(n, d, h)`, `wedge(x, y, z)`, `tube(außen, innen, h)` | Vieleck, Keil, Rohr |
| `coil(d, steigung, windungen, draht)` | Spirale |
| `threaded(d, steigung, h)`, `gear(modul, zähne, breite)` | Gewindestange, Zahnrad |
| `extrude(punkte, h)`, `extrude(punkte, h, schräge)` | Fläche in die Höhe ziehen |
| `revolve(punkte)`, `revolve(punkte, winkel)` | Fläche um die z-Achse drehen. Punkte sind Abstand zur Achse und Höhe |
| `a + b`, `a - b`, `a & b`, `join(liste)`, `hull(liste)` | Vereinigen, abziehen, Schnittmenge, Hülle |
| `.move(x, y, z)`, `.rotate_x(w)`, `.rotate_y(w)`, `.rotate_z(w)` | Verschieben und drehen |
| `.mirror_x()`, `.mirror_y()`, `.mirror_z()`, `.scale(x, y, z)` | Spiegeln und skalieren |
| `.size`, `.center`, `.volume` | Messwerte |
| `throw "Text"` | Bricht ab und zeigt den Text als Fehler am Schritt |

Der Baustein wird ein Schritt in der Zeitleiste. Seine Angaben bleiben änderbar und dürfen Parameter und Formeln sein. Das Skript wird
im Modell mitgesichert, das Modell öffnet sich deshalb auch ohne die Erweiterung.

## Sicherheit und Grenzen

- Erweiterungen haben keinen Zugang zum Internet, zu anderen Programmen und zu Ordnern.
- Dateien gehen nur mit `files: ask` und nach Rückfrage.
- Bausteine rechnen für sich allein. Sie sehen weder Bilder noch Dateien.
- Ein Baustein darf höchstens 20 Sekunden rechnen, 400 000 Dreiecke und 3000 Körper erzeugen. Eine Datei darf 256 KB groß sein.
- Vor dem Installieren zeigt PixelFlop, was die Erweiterung darf, und auf Wunsch das ganze Skript.
