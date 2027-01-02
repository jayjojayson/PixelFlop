<p align="center"><img src="packaging/icons/128.png" width="96" alt=""></p>

<h1 align="center">PixelFlop</h1>

<p align="center">
  <a href="https://github.com/jayjojayson/PixelFlop/releases"><img src="https://img.shields.io/github/v/release/jayjojayson/PixelFlop?label=version&color=blue" alt="Version"></a>
  <a href="https://github.com/jayjojayson/PixelFlop/actions/workflows/ci.yml"><img src="https://github.com/jayjojayson/PixelFlop/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/jayjojayson/PixelFlop/releases"><img src="https://img.shields.io/github/downloads/jayjojayson/PixelFlop/total.svg" alt="Downloads"></a>
  <a href="https://github.com/jayjojayson/PixelFlop/blob/main/LICENSE"><img src="https://img.shields.io/github/license/jayjojayson/PixelFlop.svg" alt="Lizenz"></a>
  <a href="README.md"><img src="https://img.shields.io/badge/Sprache-Deutsch-red.svg" alt="Deutsch"></a>
  <a href="docs/FUNKTIONSUMFANG.md"><img src="https://img.shields.io/badge/Programm-DE%20%7C%20EN%20%7C%20FR%20%7C%20ES-blue.svg" alt="Programm auf Deutsch, Englisch, Französisch und Spanisch"></a>
</p>
<p align="center">
Wenn dir PixelFlop gefällt, freue ich mich über einen Stern ⭐. 🤗
</p>
<div align="center">

[![Buy Me a Coffee](https://img.shields.io/badge/Ko--fi-Buy%20Me%20a%20Coffee-darkgreen?style=flat&logo=ko-fi&logoColor=white)](https://ko-fi.com/jayjojayson)
[![Support](https://img.shields.io/badge/%20-Support%20Me-darkgreen?style=flat&logo=paypal&logoColor=white)](https://www.paypal.me/quadFlyerFW)

</div>

Kombiniertes Tool für Bildberarbeitung und 3D Objekterstellung, in einem eigenständigen Programm für macOS, Windows und Linux, geschrieben in Rust.
Der Startbildschirm fragt, womit es losgehen soll. Oben rechts lässt sich jederzeit zwischen „Bild“, „Fotos“ und „3D“ wechseln.

## Bildbearbeitung 

![Bildbearbeitung im Theme Dark](docs/bilder/dark.jpg)

![Dokument mit mehreren Seiten](docs/bilder/seiten.jpg)

- Ebenen, Masken, 16 Einstellungsebenen, Ebenenstile, Smartobjekte, Formen und Text
- Text auf Pfaden und in Formen, Zeichen- und Absatzformate, Glyphen, Suchen und Ersetzen, Rechtschreibprüfung
- 64 Werkzeuge und 131 Filter mit Vorschau im Bild
- Sehr große Bilder bis eine Milliarde Pixel, Filter und Pinsel auf der Grafikkarte
- Pinsel mit Druck, Neigung und Drehung des Stifts, Stabilisierung, Gesten für Trackpad und Touchbildschirm
- RAW-Entwicklung, Panorama, HDR, Korrekturpinsel und Auswahl von Motiv, Himmel und Schärfe
- Öffnet PSD, PNG, JPEG, HEIC, AVIF, WebP, TIFF, SVG und mehr, speichert Projekte verlustfrei als `.pfp`
- RGB, CMYK, Lab und Graustufen, bis 32 Bit je Kanal, Farbprofile und Farbproof
- Vorgaben für Pinsel, Verläufe, Muster, Stile und Formen in Gruppen, auch aus Dateien anderer Programme
- Zeitleiste mit Schlüsselbildern, Videoebenen, Tonspuren und Zwiebelhaut, Ausgabe als MP4, AVI, GIF, WebP oder PNG
- Mehrere Seiten, verkettete Textrahmen, Tabellen, QR- und Strichcodes, Vorlagen vom Buch bis zum Etikett
- PDF öffnen und für die Druckerei als PDF/X mit Beschnitt und Marken ausgeben
- Aktionen aufzeichnen, abspielen und auf ganze Ordner anwenden, Serienbilder aus Tabellen

## 3D-Zeichnen

![3D-Bereich im Theme Dark](docs/bilder/3d.jpg)

![Freie Form mit Netz und Griffen](docs/bilder/freiform.jpg)

![Technische Zeichnung mit Schnitt und Einzelheit](docs/bilder/zeichnung.jpg)

![Spannung in einem belasteten Teil](docs/bilder/belastung.jpg)

![Haus mit Wänden, Tür und Fenster](docs/bilder/haus.jpg)

- Skizze zeichnen, Maße direkt an den Linien ändern und in die Höhe ziehen, dazu drehen, führen, bohren, verrunden, aushöhlen und mehr
- Jeder Schritt steht in der Zeitleiste, bleibt änderbar und lässt sich verschieben, in Ordner legen, kopieren und als Film abspielen, Maße dürfen Parameter und Formeln sein
- Rechtsklick auf jedes 3D-Werkzeug für Startwerte, Favoriten und eigene Tasten
- Freie Formen aus einem einfachen Netz ziehen und Körper mit dem Pinsel modellieren wie Ton
- Flächen ohne Dicke ziehen, füllen, vernähen, verlängern, stutzen und verdicken
- Metallbau: Blechteile mit Abwicklung, Rahmen aus Profilen mit Zuschnittliste, Rohre, Kabel und Schweißnähte
- Baugruppen mit Gelenken, Bewegungsstudie, Explosionsansicht und Stückliste
- Technische Zeichnungen mit Schnitten, Bemaßung, Schriftfeld und Stückliste als PDF, DXF oder SVG
- Rendern auf der Grafikkarte, auch laufend in der Ansicht, mit eigenen Leuchten, HDR-Umgebung, Schärfentiefe und realistischem Hintergrund; als Film dreht sich das Objekt oder die Kamera kreist darum
- 60 fertige Oberflächen, Beschriftung am Modell und Strichzeichnungen als Vektorebenen
- Texturen und Varianten eines Teils als Tabelle
- Teilebibliothek mit Schrauben, Muttern und Lagern samt passender Bohrung
- Druckprüfung für Bauraum, Überhänge, Wandstärke und Gewicht, Vorschlag für die Ausrichtung
- Fertige Bausteine: Zahnräder, Riemenscheiben, Schraubdome, Schnapphaken, Fingerzinken und Wabengitter
- Fräsbahnen mit Werkzeugtabelle und Vorschau des Abtrags, Ausgabe als G-Code
- Eigene Schichtvorschau und Druckdatei für 3D-Drucker, mit Stützen und Füllung
- Laser und Schneidplotter mit Schnittbreite, Reihenfolge und Gravur, Teile platzsparend auf Platten verteilt
- Belastung, Verformung, Wärme und Eigenfrequenzen berechnen, Material sparen
- Speichert STL, 3MF, OBJ und PLY für den 3D-Drucker, STEP für CAD-Programme sowie GLB und USD für Webseiten, Spiele und Render-Programme, liest STEP, IGES, BREP, FreeCAD, STL, 3MF, OBJ, PLY, GLB, SVG und DXF
- Gebäude mit Wänden, Türen, Fenstern, Decken, Treppen, Dächern und Möbeln, mehrere Geschosse mit Grundriss und Raumliste
- Punktwolken und Scans nachbauen, Schnitte durch Netze als Skizze übernehmen, Leiterplatten einlesen, Roboter-Modelle als URDF ausgeben
- Werkzeugleiste und Menüs mit der Maus nach eigenen Wünschen anordnen
- Maustasten, Mausrad und Tastenkürzel frei belegen
- Bilder als Relief oder Vorlage übernehmen, Ansichten in der Bildbearbeitung weiterverwenden

## Fotos verwalten

![Fotobereich mit Übersicht und Angaben](docs/bilder/fotos.jpg)

- Ordner mit Vorschau, Sternen, Farben, Stichwörtern, Suche und Filter
- Viele Fotos gemeinsam einstellen, RAW-Entwicklung kopieren und einfügen, die Originale bleiben unverändert
- Fotos von Kamera oder Speicherkarte übernehmen, mit Ordnern nach Datum und zweiter Sicherung
- Doppelte und fast gleiche Fotos im ganzen Bestand finden und aufräumen
- Teile eines Fotos mit Verlauf, Kreis und Pinsel getrennt entwickeln, auch auf vielen Fotos zugleich
- Aufnahmen vergleichen, Serien und Belichtungsreihen erkennen
- Umbenennen in Serie, Sammlungen und Diaschau
- Ausgabe für Web und Druck, auf Wunsch mit Wasserzeichen

## In allen Bereichen

- Assistent mit lokalem oder Online-Modell nach Wahl (Ollama, LM Studio, OpenRouter, ChatGPT, Gemini, Claude)
- Erweiterungen mit eigenen Befehlen und 3D-Bausteinen, [selbst geschrieben](docs/ERWEITERUNGEN.md) oder von anderen
- Skripte, Kommandozeile und MCP-Server, auf Wunsch auch für eine KI im eigenen Netzwerk
- Anleitung zum Verbinden der eigenen KI-App, mit fertigem Eintrag zum Kopieren
- Einführung beim ersten Start und eingebaute Hilfe mit Beispielen
- Anzeige „Einfach“ oder „Experte“
- Fünf Themes: Dark, Light, Lite, Lite Dark und Modern
- Eigene Farben, Schrift und Maße für die Oberfläche, frei anordenbare Paneele, Tastenkürzel und Werkzeugleiste
- Deutsch, Englisch, Französisch und Spanisch
- Aktualisiert sich nach Rückfrage selbst

Was fehlt, steht offen in [docs/FUNKTIONSUMFANG.md](docs/FUNKTIONSUMFANG.md).

| Light | Lite |
|---|---|
| ![](docs/bilder/light.jpg) | ![](docs/bilder/lite.jpg) |
| **Lite Dark** | **Modern** |
| ![](docs/bilder/lite-dark.jpg) | ![](docs/bilder/modern.jpg) |

## Installieren und entfernen

| System | Installieren | Entfernen |
|---|---|---|
| macOS | `.dmg` öffnen, PixelFlop in „Programme“ ziehen | App in den Papierkorb legen |
| Windows 11 | `-setup.exe` starten, keine Administratorrechte nötig | Einstellungen › Apps |
| Ubuntu, Debian | `sudo apt install ./pixelflop_…_amd64.deb` | `sudo apt remove pixelflop` |
| Andere Linux | `.AppImage` ausführbar machen und starten | Datei löschen |

Einstellungen und automatische Sicherungen liegen unter macOS in `~/Library/Application Support/PixelFlop`, unter Linux in
`~/.config/pixelflop` und `~/.local/share/pixelflop`. Unter Windows fragt die Deinstallation, ob sie mit gelöscht werden sollen.

## Entwickeln

```sh
cargo run --release -p pixelflop            # starten
cargo test --workspace                      # alle Tests, auch die der Oberfläche
```

- [Changelog](CHANGELOG.md)
- [Architektur](docs/ARCHITEKTUR.md)
- [Funktionsumfang und Annahmen](docs/FUNKTIONSUMFANG.md)

---

AI tools helped make this project.
