# PixelFlop: Gesamtarchitektur

PixelFlop ist ein nativer Bildbearbeitungs-Editor in Rust. Er nutzt keinen Browser, keine Web-Ansicht und kein Electron.
`pixelflop.html` ist nur noch die visuelle Vorlage.

Mit **[ANNAHME]** markierte Punkte sind Festlegungen, die nicht ausdrücklich vorgegeben waren.

## Überblick

```
crates/pixelflop          Desktop-App: Fenster, Themes, Menüs, Paneele, Werkzeuge, Dialoge
   │            │
   ▼            ▼
pixelflop-core  pixelflop-update
Dokument,       Release suchen, laden,
Rechnen,        prüfen, installieren,
Dateiformate    neu starten
```

Der Kern kennt weder Fenster noch Oberfläche. Deshalb ist er ohne Bildschirm testbar.

## 1. Rust-Kern (`pixelflop-core`)

| Modul | Aufgabe |
|---|---|
| `buffer` | RGBA-Pixel (8 oder 16 Bit je Kanal, nicht vormultipliziert), bei CMYK mit Schwarzkanal, und Graustufenmasken |
| `color` | Farbmodus, ICC-Profile, Umrechnung zwischen Profilen, Bildschirmdarstellung und Farbproof |
| `document` | Dokument, Ebenenbaum mit Gruppen, Masken, Schnittmasken, Ebenenstile |
| `blend` / `compose` | Mischmodi und Zusammenrechnen der Ebenen, parallel über alle Prozessorkerne |
| `adjust` | Nicht-destruktive Einstellungsebenen und dieselben Korrekturen direkt auf Pixel |
| `filters` | Weichzeichnen, Schärfen, Verzerren, Stilisieren, Rendern |
| `selection` | Rechteck, Ellipse, Lasso, Zauberstab, weiche Kante, Erweitern, Farbbereich |
| `paint` | Pinsel, Radierer, Stempel, Reparatur, Abwedeln, Wischen, Verlauf, Füllen |
| `text` / `shape` | Bearbeitbare Text- und Formebenen, die bei Bedarf gerastert werden |
| `photo` / `io::raw` | RAW-Dateien lesen und entwickeln, Objektiv- und Weitwinkelkorrektur |
| `stitch` | Aufnahmen ausrichten und überblenden, Panorama, HDR |
| `segment` / `scans` | Motiv, Himmel, Schärfe und Haare finden, Fotos auf einem Scan erkennen |
| `mesh` / `carve` / `calc` | Formgitter und Flächen, inhaltsbasiertes Skalieren, Bild- und Kanalberechnungen |
| `transform` | Skalieren, Drehen, Spiegeln, freies Transformieren, Bild- und Arbeitsflächengröße |
| `history` | Protokoll mit Rückgängig und Wiederholen |
| `io` | `.pixelflop`, PSD (lesen und schreiben) sowie PNG, JPEG, WebP, TIFF, BMP, GIF und weitere |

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
| `script` | Skripte (Rhai), ohne eigenen Zugriff auf Netz oder Programme |
| `ai` / `assist` / `generate` | Anbieter, Gespräch mit Werkzeugen, Bilder erzeugen |

Dateizugriffe des Modells bestätigt der Benutzer. Schlüssel stehen in `keys.json` neben den Einstellungen, lesbar nur für das eigene Konto.

### Anzeige „Einfach“

`simple` enthält die Listen der sichtbaren Werkzeuge, Menüs und Paneele. Ausgeblendete Befehle und Kürzel ruhen, gelöscht wird nichts.

### Fremde Lizenz

RAW-Dateien liest die Bibliothek `rawler` (LGPL-2.1), unverändert von crates.io. PixelFlop selbst steht unter MIT mit offenem Quelltext, jeder
kann das Programm also mit einer geänderten Fassung der Bibliothek neu bauen. Die Lizenztexte liegen den Paketen bei.

## 2. Oberfläche und Darstellung (`pixelflop`)

- **egui/eframe mit wgpu**: Metal auf macOS, DirectX 12 oder Vulkan auf Windows, Vulkan oder OpenGL unter Linux.
  Die Themes sind damit vollständig selbst gestaltet und auf allen Systemen gleich.
- Für die Anzeige rechnet die Grafikkarte die Ebenen zusammen (`gpu`), beim Speichern immer der Prozessor (`compose`).
  Ohne geeignete Grafikkarte oder nach einem Fehler übernimmt der Prozessor auch die Anzeige.
- Vertrauter Aufbau: Menü, Optionsleiste, Werkzeugleiste links, Dokument-Tabs, Paneele rechts, Statusleiste.
  Die Tastenkürzel entsprechen den gewohnten (V, M, L, W, B, S, E, G, T, U, Strg/Cmd+J, Strg/Cmd+T und so weiter).
- Vier Sprachen: Deutsch und Englisch stehen im Code nebeneinander (`t("Datei", "File")`), Französisch und Spanisch in
  `crates/pixelflop/i18n/*.json` mit dem englischen Text als Schlüssel. Ein Test meldet jeden fehlenden oder überzähligen Eintrag.
- Eigene Farben und Maße (`design`) legen sich über das Theme. Schrift und Akzent werden so abgestimmt, dass sie lesbar bleiben.

### Themes

| Theme | Charakter **[ANNAHME: `lite` und `modern` waren nicht näher beschrieben]** |
|---|---|
| `dark` | Nach dem dunklen Entwurf, seit 0.2.0 in grauerer Abstufung |
| `light` | Farben des bisherigen hellen Entwurfs |
| `lite` | Reduziert und kompakt: flach, neutral, wenige Linien, mehr Platz für das Bild |
| `lite dark` | Wie `lite`, in dunklen Grautönen |
| `modern` | Tiefes Blauviolett mit dem Verlauf des Logos, größere Rundungen, schwebende Paneele |

## 3. Dateizugriff, Installation, Deinstallation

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

## 4. Auto-Updater (`pixelflop-update`)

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

## 5. GitHub-Workflow

`release.yml` startet bei einem veröffentlichten Release, baut auf macOS-, Windows- und Linux-Runnern und hängt
`.dmg`, `.exe`, `.AppImage`, `.deb` und `SHA256SUMS` an dieses Release an. `ci.yml` prüft jeden Push.

Die App schlägt ein Update erst vor, wenn Paket **und** Prüfsummen am Release hängen. So gibt es während des Bauens keine Fehlmeldung.

**[ANNAHME] Signierung:** Ohne kostenpflichtige Zertifikate warnen macOS Gatekeeper und Windows SmartScreen bei der ersten
Installation. Der Workflow signiert, sobald die Zertifikate als GitHub-Secrets hinterlegt sind.
