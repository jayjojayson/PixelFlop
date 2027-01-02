# PixelFlop: Gesamtarchitektur

PixelFlop ist ein natives Programm für Bildbearbeitung und 3D-Zeichnen in Rust. Es nutzt keinen Browser, keine Web-Ansicht und kein Electron.

Mit **[ANNAHME]** markierte Punkte sind Festlegungen, die nicht ausdrücklich vorgegeben waren.

## Überblick

```
crates/pixelflop          Desktop-App: Fenster, Themes, Menüs, Paneele, Werkzeuge, Dialoge
   │            │               │
   ▼            ▼               ▼
pixelflop-core  pixelflop-cad   pixelflop-update
Dokument,       Skizzen,        Release suchen, laden,
Rechnen,        Körper,         prüfen, installieren,
Dateiformate    Zeitleiste      neu starten
```

Dazu kommt `pixelflop-sys`: die Verbindung zum Betriebssystem. Nur dieses kleine Paket darf unsicheren Code enthalten, in allen anderen
verbietet ihn der Compiler. Es reicht unter macOS Dateien aus dem Finder, die Menüleiste und den Stiftdruck weiter, nimmt Farben vom Bildschirm auf und fragt unter Windows und X11 nach
dem Farbprofil des Monitors.

Die Kerne kennen weder Fenster noch Oberfläche. Deshalb sind sie ohne Bildschirm testbar.

## 1. Rust-Kern (`pixelflop-core`)

| Modul | Aufgabe |
|---|---|
| `buffer` | RGBA-Pixel (8 oder 16 Bit je Kanal, nicht vormultipliziert), bei CMYK mit Schwarzkanal, und Graustufenmasken |
| `color` | Farbmodus, ICC-Profile, Umrechnung zwischen Profilen, Bildschirmdarstellung und Farbproof |
| `document` | Dokument, Ebenenbaum mit Gruppen, Masken, Schnittmasken, Ebenenstile |
| `blend` / `compose` | Mischmodi und Zusammenrechnen der Ebenen, parallel über alle Prozessorkerne |
| `near` | Klarheit, Dunst, Lichter und Tiefen und Körnung als Einstellungsebene: Rechnungen, die auch die Umgebung eines Bildpunkts brauchen |
| `adjust` | Nicht-destruktive Einstellungsebenen und dieselben Korrekturen direkt auf Pixel |
| `filters` | Weichzeichnen, Schärfen, Verzerren, Stilisieren, Rendern |
| `selection` | Rechteck, Ellipse, Lasso, Zauberstab, weiche Kante, Erweitern, Farbbereich |
| `paint` | Pinsel, Radierer, Stempel, Reparatur, Abwedeln, Wischen, Verlauf, Füllen |
| `text` / `shape` | Bearbeitbare Text- und Formebenen, die bei Bedarf gerastert werden, Text auf Pfaden und in Formen |
| `figures` / `web` | Mitgelieferte Formen, Ebenen als CSS und SVG |
| `smart` | Smartobjekte mit eigenen Ebenen, Verknüpfungen, Stapelmodi und Rahmen |
| `anim` / `dataset` | Einzelbilder und bewegte Dateien, Variablen und Datensätze |
| `palette` / `measure` / `meta` | Bitmap, Farbtabellen und Überfüllung; Messwerte; Datei-Informationen |
| `scene` | Beleuchtung, Baum und Rahmen |
| `io::fx` | Einstellungsebenen, Füllungen und Ebenenstile in PSD |
| `io::presets` | Vorgabedateien anderer Programme und eigene Sammlungen |
| `area` | Bereiche der Entwicklung: Verlauf, Kreis und Pinselstriche mit eigenen Reglern, unabhängig von der Bildgröße |
| `photo` / `io::raw` | RAW-Dateien lesen und entwickeln, Objektiv- und Weitwinkelkorrektur |
| `shelf` / `output` | Fotos: Vorschau, Angaben neben dem Original, Suche, Serien, Umbenennen; Ausgabevorgaben und Wasserzeichen |
| `twins` / `intake` | Doppelte Fotos aus dem Bildinhalt erkennen; Fotos von einer Karte kopieren und jede Kopie prüfen |
| `stitch` | Aufnahmen ausrichten und überblenden, Panorama, HDR |
| `segment` / `scans` | Motiv, Himmel, Schärfe und Haare finden, Fotos auf einem Scan erkennen |
| `mesh` / `carve` / `calc` | Formgitter und Flächen, inhaltsbasiertes Skalieren, Bild- und Kanalberechnungen |
| `transform` | Skalieren, Drehen, Spiegeln, freies Transformieren, Bild- und Arbeitsflächengröße |
| `history` / `pack` | Protokoll mit Rückgängig und Wiederholen; ältere Schritte als gepackte Kacheln, gleiche Kacheln nur einmal |
| `swap` | Pixelspeicher, der bei vollem Arbeitsspeicher auf die Festplatte ausweicht |
| `kernel` | Aufwendige Rechenkerne mit fester Schnittstelle, auf dem Prozessor oder über eine angemeldete Grafikkarte |
| `io` | `.pfp` (bis 0.3.4 `.pixelflop`), PSD (lesen und schreiben) sowie PNG, JPEG, WebP, TIFF, BMP, GIF und weitere |

Pixeldaten liegen hinter `Arc`. Ein Protokollschritt kopiert deshalb nur die Ebenen, die sich wirklich geändert haben.

### Farbe

- Bei 16 Bit liegen die unteren acht Bit in einer zweiten Ebene. 8-Bit-Bilder brauchen dadurch nicht mehr Speicher als vorher.
- In CMYK-Dokumenten stehen C, M und Y umgekehrt in den drei Farbkanälen (255 heißt keine Farbe), Schwarz liegt daneben.
  So gelten Mischmodi, Pinsel und Filter für beide Farbmodelle, ohne doppelten Code.
- Farben von Text, Formen und Oberfläche bleiben sRGB. Genau gewählte Druckanteile merkt sich das Dokument zusätzlich.
- Gerechnet wird immer in den Werten des Dokuments. Erst für die Anzeige wird nach sRGB umgewandelt.

### Aktionen

Eine Aktion ist eine Liste von Schritten (`actions` in der Oberfläche). Beim Abspielen läuft je Bild der Oberfläche höchstens ein
Schritt, der nächste wartet auf dessen Hintergrundarbeit. Aktionen nutzen dieselben Befehle wie Menü und Dialoge.

### Befehle von außen und Assistent

Kommandozeile, MCP-Server, Skripte und Assistent benutzen dieselbe Werkzeugliste (`mcp`, `remote`). Damit kann keiner etwas, das
die anderen nicht können.

| Modul | Aufgabe |
|---|---|
| `cli` / `mcp` | Kommandozeile und MCP-Server, auf Wunsch unsichtbar mit eigenen Bildern |
| `bridge` | Verbindung eines MCP-Servers zum offenen Fenster, nur auf diesem Rechner und mit zufälligem Schlüssel |
| `net` | MCP über HTTP für andere Rechner im Netz, abgeschaltet bis zur Freigabe, nur mit Schlüssel |
| `script` / `ext` | Skripte (Rhai) und Erweiterungen, ohne eigenen Zugriff auf Netz oder Programme |
| `work` | Filter und Pinsel als Rechenprogramme der Grafikkarte |
| `memory` / `words` | Speichergrenzen und aufgehobene Protokolle; Wörterbücher aus dem Netz |
| `photos` | Der Fotobereich: Übersicht, Einzelbild, Vergleich, Diaschau und Ausgabe |
| `cad::menu` | Rechtsklick-Menüs im Modell, Browser und in der Zeitleiste aus einer gemeinsamen Liste, dazu Zwischenablage für Körper |
| `cad::ribbon` | Anordnung der 3D-Werkzeuge, Favoriten, Startwerte und die Optionen beim Rechtsklick auf ein Werkzeug |
| `cad::timeline` | Zeitleiste als Leiste, große Ansicht und Liste; alle Handgriffe laufen über eine gemeinsame Aufzählung |
| `custom` | Einstellungen für Menüs und Werkzeugleiste; der Baum der Menüs wird beim Zeichnen der Menüleiste mitgelesen |
| `connect` | Anleitung zum Verbinden einer KI-App per MCP |
| `cad::free` | Griffe für freie Formen und Pinsel zum Modellieren |
| `cad::shop` / `cad::laser` | Zuschnittliste, Abwicklung und Plattenbelegung; Laser und Schneidplotter |
| `cad::bench` / `cad::make` | Fräsen, Schichten und Berechnungen mit Anzeige am Modell; dieselben Aufgaben als Werkzeuge |
| `press` / `film` / `motion` | Seiten, Tabellen, Codes, PDF und Vorlagen; Videos und Ton; Zeitleiste mit Schlüsselbildern |
| `ai` / `assist` / `generate` | Anbieter, Gespräch mit Werkzeugen, Bilder erzeugen |

Dateizugriffe des Modells bestätigt der Benutzer. Schlüssel stehen in `keys.json` neben den Einstellungen, lesbar nur für das eigene Konto.

### Anzeige „Einfach“

`simple` enthält die Listen der sichtbaren Werkzeuge, Menüs und Paneele. Ausgeblendete Befehle und Kürzel ruhen, gelöscht wird nichts.

### Fremde Lizenz

RAW-Dateien liest die Bibliothek `rawler` (LGPL-2.1), unverändert von crates.io. PixelFlop selbst steht unter MIT mit offenem Quelltext, jeder
kann das Programm also mit einer geänderten Fassung der Bibliothek neu bauen. Die Lizenztexte liegen den Paketen bei.

## 2. 3D-Kern (`pixelflop-cad`)

Ein Modell ist eine Liste von Schritten mit Parametern. Aus ihr entstehen die Körper jederzeit neu, deshalb bleibt jeder Schritt änderbar.

| Modul | Aufgabe |
|---|---|
| `sketch` / `solve` / `region` | Skizzen mit Maßen und Bedingungen lösen, geschlossene Flächen finden |
| `sizes` / `outline` | Maße an allen Linien einer Skizze; Schnitte durch Netze als Linien, Bögen und Kreise nachzeichnen |
| `metal` / `frame` / `route` | Blech und Abwicklung, Rahmen aus Profilen mit Zuschnitt, Rohre, Kabel und Schweißnähte |
| `patch` / `surface` | Exakte freie Flächen; Flächen füllen, nähen, verlängern, verdicken und stutzen |
| `cage` / `clay` | Freie Formen aus einem groben Netz; Modellieren mit dem Pinsel, das Netz wird unter ihm feiner |
| `nest` | Teile platzsparend auf Platten verteilen |
| `area` | Ebene Flächen verrechnen, versetzen und schraffieren |
| `cam` / `gcode` | Fräsbahnen und Vorschau des Abtrags, Ausgabe für verschiedene Steuerungen |
| `print` / `laser` | Schichten und Druckdatei; Schnittfolge und Gravur |
| `fem` | Belastung, Wärme, Eigenschwingung und Material sparen auf einem Raster aus Quadern |
| `draw` / `parts` | Weitere Kurven und Bearbeitungen in Skizzen, Normteile |
| `make` | Extrudieren, Drehen, Führen, Übergang, Grundkörper, Gewinde, Relief aus Bild |
| `blend` / `offset` / `faces` | Verrunden und Fasen, Aushöhlen, Flächen verschieben, löschen, teilen, ersetzen und prägen, Formschräge |
| `gears` / `joints` | Zahnräder, Riemenscheiben, Keilwellen, Gewindereihen; Laser- und Kunststoffteile, Gitter, Zellen, Hüllen |
| `scan` | Netze säubern, vereinfachen und glatte Flächen darin erkennen |
| `solid` | Körper als geschlossenes oder offenes Dreiecksnetz, jedes Dreieck kennt seine Fläche |
| `refs` | Findet Flächen und Kanten wieder, wenn sich frühere Schritte ändern |
| `model` / `expr` | Schritte, Zeitleiste, Rückgängig, Parameter und Formeln mit Einheiten |
| `course` / `ties` | Schritte gemeinsam verschieben, kopieren, löschen und in Ordner legen; welcher Schritt welchen braucht |
| `asm` | Bauteile, Kopien, Gelenke, Kontakte und Bewegungsstudie |
| `skin` / `trace` | Texturen und Oberflächen, gerendertes Bild mit Licht und Umgebung, Krümmung und Zugänglichkeit |
| `light` / `ride` | Objektiv, eigene Leuchten und Rundumbild beim Rendern; Drehteller, Kreis um das Modell und Kamerafahrt |
| `scene` | Kulissen zum Rendern: gerechnete Böden, Grashalme und unscharfe Ferne, dazu eigene Fotos |
| `bolts` / `sweep` | Löcher übereinander finden und verschrauben; Gelenke durchfahren und Berührungen melden |
| `body` | Körper kopieren und einfügen, die Schritte eines Körpers finden, entfernen oder zu einer festen Form machen |
| `extra` | Auswahlhilfen, verknüpfte Dateien, Verlauf und Vergleich |
| `brick` | Eigene Bausteine als Skript, mit festen Grenzen für Zeit und Größe |
| `sheet` | Technische Zeichnungen: sichtbare und verdeckte Linien, Schnitte, Maße und Zeichen, Schriftfeld, Ausgabe als PDF, DXF und SVG |
| `inspect` | Messen, Gewicht, Überschneidungen, Druckprüfung |
| `step` | STEP lesen und schreiben, IGES, BREP und FreeCAD lesen |
| `cloud` | Aus Punktwolken geschlossene Körper bauen |
| `house` | Türen und Fenster mit Rahmen, Räume für den Grundriss |
| `ecad` / `robot` | Leiterplatten aus KiCad und IDF; Roboter-Modell als URDF |
| `io` / `view` | STL, 3MF, OBJ, PLY, SVG, DXF und das eigene Format `.pf3d` (bis 0.3.4 `.pixelflop3d`); Zeichnen der Ansicht |
| `web` | GLB lesen und schreiben, USDA und USDZ schreiben |

- Körper sind Netze, jedes Dreieck kennt aber die Form seiner Fläche: Zylinder, Kugel oder eine exakte freie Fläche. STEP bekommt daraus wieder echte Flächen. Rundungen sind so fein geteilt, dass sie glatt gedruckt werden.
- Körper verrechnet die Bibliothek `manifold-rust`. Ihr Ergebnis ist immer ein geschlossenes Netz.
- `view` zeichnet auf dem Prozessor: für Vorschaubilder, für Assistenten und wenn keine Grafikkarte passt.
- Lange Berechnungen laufen im Hintergrund, die Oberfläche bleibt bedienbar.

## 3. Oberfläche und Darstellung (`pixelflop`)

- **egui/eframe mit wgpu**: Metal auf macOS, DirectX 12 oder Vulkan auf Windows, Vulkan oder OpenGL unter Linux.
  Die Themes sind damit vollständig selbst gestaltet und auf allen Systemen gleich.
- Für die Anzeige rechnet die Grafikkarte die Ebenen zusammen (`gpu`), beim Speichern immer der Prozessor (`compose`).
  Ohne geeignete Grafikkarte oder nach einem Fehler übernimmt der Prozessor auch die Anzeige.
- Vertrauter Aufbau: Menü, Optionsleiste, Werkzeugleiste links, Dokument-Tabs, Paneele rechts, Statusleiste.
  Die Tastenkürzel entsprechen den gewohnten (V, M, L, W, B, S, E, G, T, U, Strg/Cmd+J, Strg/Cmd+T und so weiter).
- Vier Sprachen: Deutsch und Englisch stehen im Code nebeneinander (`t("Datei", "File")`), Französisch und Spanisch in
  `crates/pixelflop/i18n/*.json` mit dem englischen Text als Schlüssel. Ein Test meldet jeden fehlenden oder überzähligen Eintrag.
- Der 3D-Bereich (`cad`) teilt sich Fenster, Themes, Einstellungen und Assistent mit der Bildbearbeitung. Text und Formen haben ihr eigenes Fenster (`typeset`).
- Die 3D-Ansicht zeichnet die Grafikkarte (`cad/card`). Netze und Linien bleiben dort liegen, beim Drehen wandert nur der Blick. Ein Test vergleicht das Bild mit dem des Prozessors.
- Paneele liegen in Gruppen (`dock`), ihre Anordnung steht in den Einstellungen. Vorgaben verwaltet `library`, eigene Kürzel, Menüs und Werkzeugleiste `custom`.
- `prefs` baut das Einstellungsfenster aus Bereichen (`Page`) und klappbaren Abschnitten (`part`). Neue Einstellungen gehören auch in `Page::finds`, sonst findet die Suche sie nicht.
- `mouse` kennt die Mausbelegung. Ansichten fragen dort nach der Aufgabe einer Taste (`drag`), dem Rad (`wheel`) und ob links gerade die Ansicht bewegt (`taken`), statt Tasten selbst zu prüfen.
- Eigene Farben und Maße (`design`) legen sich über das Theme. Schrift und Akzent werden so abgestimmt, dass sie lesbar bleiben.

### Themes

| Theme | Charakter **[ANNAHME: `lite` und `modern` waren nicht näher beschrieben]** |
|---|---|
| `dark` | Nach dem dunklen Entwurf, seit 0.2.0 in grauerer Abstufung |
| `light` | Farben des bisherigen hellen Entwurfs |
| `lite` | Reduziert und kompakt: flach, neutral, wenige Linien, mehr Platz für das Bild |
| `lite dark` | Wie `lite`, in dunklen Grautönen |
| `modern` | Tiefes Blauviolett mit dem Verlauf des Logos, größere Rundungen, schwebende Paneele |

## 4. Dateizugriff, Installation, Deinstallation

- Öffnen und Speichern laufen über die Systemdialoge (`rfd`). Gespeichert wird erst in eine Nachbardatei und dann umbenannt,
  damit ein Absturz keine vorhandene Datei zerstört.
- Automatische Sicherung im Hintergrund und Rückfrage bei ungespeicherten Änderungen.

| System | Installation | Deinstallation |
|---|---|---|
| macOS | `.dmg`, App in „Programme“ ziehen | App in den Papierkorb legen |
| Windows 11 | Inno-Setup-`.exe`, je Benutzer, ohne Administratorrechte | Einstellungen › Apps |
| Debian/Ubuntu | `.deb` | Paketverwaltung oder `apt remove pixelflop` |
| Andere Linux | `.AppImage` | Datei löschen |

**Warum zwei Linux-Pakete:** Das AppImage läuft auf fast jeder Distribution und kann sich ohne Root-Rechte selbst ersetzen.
Das `.deb` fügt sich in Startmenü, Dateizuordnung und die normale Deinstallation ein.

## 5. Auto-Updater (`pixelflop-update`)

1. Beim Start, höchstens stündlich und bei laufender App einmal täglich, fragt die App das neueste GitHub-Release ab. Das ist in den Einstellungen abschaltbar.
2. Ist die Version neuer, erscheint ein Hinweis mit den Neuerungen.
3. Nach der Bestätigung lädt die App das passende Paket und prüft es gegen `SHA256SUMS`.
4. Ungespeicherte Dokumente werden abgefragt. Erst danach beendet sich die App.
5. Ein Hilfsprozess wartet auf das Ende, installiert und startet PixelFlop neu:

| System | Ablauf |
|---|---|
| macOS | DMG einhängen, neue App neben die alte kopieren, tauschen; bei Fehlern kommt die alte zurück |
| Windows | Installationsprogramm im stillen Modus |
| AppImage | Datei ersetzen |
| `.deb` | Installation über `pkexec`; das System fragt nach dem Passwort |

**Sicherheit:** Die Prüfsumme erkennt beschädigte Downloads, aber kein gekapertes GitHub-Konto. Dafür ist eine
minisign-Signatur vorgesehen: Ist beim Bauen ein öffentlicher Schlüssel hinterlegt, akzeptiert die App nur signierte Updates.

## 6. GitHub-Workflow

`release.yml` startet bei einem veröffentlichten Release, baut auf macOS-, Windows- und Linux-Runnern und hängt
`.dmg`, `.exe`, `.AppImage`, `.deb` und `SHA256SUMS` an dieses Release an. `ci.yml` prüft jeden Push.

Die App schlägt ein Update erst vor, wenn Paket **und** Prüfsummen am Release hängen. So gibt es während des Bauens keine Fehlmeldung.

**[ANNAHME] Signierung:** Ohne kostenpflichtige Zertifikate warnen macOS Gatekeeper und Windows SmartScreen bei der ersten
Installation. Der Workflow signiert, sobald die Zertifikate als GitHub-Secrets hinterlegt sind.
