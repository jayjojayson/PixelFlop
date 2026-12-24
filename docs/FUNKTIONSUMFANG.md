# Funktionsumfang

Diese Seite sagt offen, was PixelFlop kann und was noch fehlt.

## Vorhanden

| Bereich | Umfang |
|---|---|
| Werkzeuge | 46: Auswahl (Rechteck, Ellipse, Zeile, Spalte, drei Lassos, Schnellauswahl, Zauberstab), Freistellen, Pipette, Lineal, Bereichsreparatur, Reparaturpinsel, rote Augen, Pinsel, Buntstift, Farbe ersetzen, Stempel, Protokollpinsel, Radiergummis, Verlauf, Füllen, Weich- und Scharfzeichner, Wischfinger, Abwedler, Nachbelichter, Schwamm, Zeichenstifte, Pfadauswahl, Text, Formen, Hand, Zoom |
| Pinsel | Größe, Härte, Deckkraft, Fluss, Abstand, Rundheit, Winkel, Streuung, Variation, Glättung, neun Vorgaben |
| Ebenen | Gruppen, Schnittmasken, Ebenenmasken, Füllebenen, Smartobjekte mit bearbeitbaren Smartfiltern, Mehrfachauswahl, Ausrichten und Verteilen, Sperren, Farbmarken, Deckkraft und Fläche, 28 Mischmodi |
| Einstellungsebenen | 16: Helligkeit/Kontrast, Tonwerte, Kurven, Belichtung, Dynamik, Farbton/Sättigung, Farbbalance, Schwarzweiß, Fotofilter, Kanalmixer, Farbtabelle (`.cube`), Umkehren, Tontrennung, Schwellenwert, Verlaufsumsetzung, Selektive Farbe |
| Weitere Korrekturen | Tiefen/Lichter, Tonwertangleichung, Auto-Farbton, -Kontrast und -Farbe |
| Ebenenstile | Schlagschatten, Schatten nach innen, Schein nach außen und innen, Kante, Glanz, Farb-, Verlaufs- und Musterüberlagerung, Kontur |
| Filter | 49 in acht Gruppen, mit Vorschau im Bild |
| Auswahl | Farbbereich, Kante verfeinern, Maskierungsmodus, Erweitern, Verkleinern, Rahmen, Abrunden, weiche Kante, als Kanal speichern |
| Transformieren | Skalieren, Drehen, Verzerren, Perspektive, genaue Werte |
| Vektoren und Text | Formebenen mit Verlauf und gestrichelter Kontur, Arbeitspfad, Punkt- und Absatztext, Text in Form umwandeln |
| Farbe | RGB und CMYK mit 8 oder 16 Bit je Kanal, ICC-Profile lesen, zuweisen, umwandeln und einbetten, Farbproof mit Farbumfang-Warnung, Druckauszüge |
| Aktionen | Befehle, Filter, Korrekturen, Auswahlen, Ebenen- und Größenänderungen aufzeichnen und abspielen, als Datei sichern, Stapelverarbeitung für Ordner |
| Protokoll | Alle Schritte anwählbar, Zahl einstellbar |
| Öffnen | `.pixelflop`, PSD/PSB (RGB, CMYK, 8 und 16 Bit), PNG, JPEG, WebP, TIFF, BMP, GIF, ICO, TGA, QOI, PNM, HDR, EXR, DDS, Farbfeld, SVG |
| Speichern | `.pixelflop` verlustfrei, PSD-Kopie mit Ebenen |
| Exportieren | PNG, JPEG, WebP, TIFF, BMP, GIF, TGA, QOI, ICO; 16 Bit in PNG und TIFF, CMYK in JPEG und TIFF |
| Oberfläche | Fünf Themes, Deutsch und Englisch, Befehlssuche, Hilfslinien, Raster, Lineale, Einrasten |
| Sicherheit | Automatische Sicherung, Wiederherstellung nach Absturz, Rückfrage vor dem Schließen |

## Fehlt

| Bereich | Was fehlt |
|---|---|
| Farbe | Kein Lab, Graustufen-, Duplex- oder Mehrkanalmodus, keine Volltonfarben, keine 32 Bit. HDR und EXR werden beim Öffnen auf 16 Bit umgerechnet |
| Werkzeuge | Objektauswahl, Zeichenflächen, Slices, perspektivisches Freistellen, Ausbessern, inhaltsbasiertes Verschieben, Mischpinsel, Hintergrund-Radiergummi, Musterstempel, Notiz, Zählung |
| Pinsel | Struktur, dualer Pinsel, Farbeinstellungen, nasse Kanten, eigene Pinselspitzen |
| Ebenen | Vektormasken, Verknüpfen, Verkrümmen |
| Vektoren | Formen miteinander verrechnen, mehrere gespeicherte Pfade |
| Text | Nur ein Format je Textebene, keine Schrift von rechts nach links |
| Formate | Schreiben von mehrlagigem TIFF und PSB, OpenRaster, XCF, Krita, PDN |
| Automatisierung | Pinselstriche in Aktionen, Kommandozeile, MCP-Schnittstelle, Drucken |
| Leistung | Die Ebenen berechnet der Prozessor, nicht die Grafikkarte. Das Bild wird nur angezeigt über die Grafikkarte |

## Bekannte Grenzen je System

- **macOS:** Doppelklick auf eine Datei im Finder öffnet sie nicht in PixelFlop, weil die Fensterbibliothek das Ereignis nicht
  weiterreicht. Öffnen über das Menü und Ziehen ins Fenster gehen. Stiftdruck wird nicht ausgewertet. Die Menüs sitzen im Fenster.
- **Linux mit Wayland:** Dateien ins Fenster zu ziehen funktioniert dort nicht (winit 0.30).
- Der Arbeitspfad gehört nicht zum Protokoll.

## Annahmen

- **[ANNAHME] Themes:** `dark` und `light` stammen aus dem Entwurf. Dafür, wie sich `lite` und `modern` unterscheiden, gab es keine
  Vorgabe. `lite` ist als ruhige, kompakte Fassung ohne Farbakzent ausgelegt, `modern` mit schwebenden Flächen und Farbverlauf.
- **[ANNAHME] PSD:** Geschrieben nach der öffentlichen Formatbeschreibung. Eine PSD aus 0.1.0 (RGB, 8 Bit) ließ sich im
  Ursprungsprogramm öffnen und bearbeiten. 16 Bit und CMYK sind mit Apples Farbsystem gegengeprüft, dort noch nicht.
  Was PSD nicht aufnehmen kann, meldet PixelFlop beim Speichern.
- **[ANNAHME] Druckprofil:** Mitgeliefert ist ein eigenes, allgemeines Profil für gestrichenes Papier („PixelFlop Coated CMYK“). Es ist gerechnet,
  nicht an einer Druckmaschine gemessen. Für Druckaufträge das Profil der Druckerei laden.
- Der Bildschirm wird als sRGB angesteuert. Das Profil des eigenen Monitors wertet PixelFlop nicht aus.
- **[ANNAHME] Windows:** Das Installationsprogramm ist auf Windows 11 ausgelegt und lässt auch Windows 10 ab Version 1809 zu.
- **[ANNAHME] Linux:** Pakete nur für x86_64, ab glibc 2.35 (Ubuntu 22.04, Debian 12).
