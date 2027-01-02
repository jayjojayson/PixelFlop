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
| Filter | 123 in 13 Gruppen, mit Vorschau im Bild |
| Auswahl | Farbbereich, Kante verfeinern, Maskierungsmodus, Erweitern, Verkleinern, Rahmen, Abrunden, weiche Kante, als Kanal speichern |
| Transformieren | Skalieren, Drehen, Verzerren, Perspektive, genaue Werte |
| Vektoren und Text | Formebenen mit Verlauf und gestrichelter Kontur, Arbeitspfad, Punkt- und Absatztext, Text in Form umwandeln |
| Farbe | RGB und CMYK mit 8 oder 16 Bit je Kanal, ICC-Profile lesen, zuweisen, umwandeln und einbetten, Farbproof mit Farbumfang-Warnung, Druckauszüge |
| Aktionen | Befehle, Filter, Korrekturen, Auswahlen, Ebenen- und Größenänderungen aufzeichnen und abspielen, als Datei sichern, Stapelverarbeitung für Ordner |
| Protokoll | Alle Schritte anwählbar, Zahl einstellbar |
| Öffnen | `.pfp` und das ältere `.pixelflop`, PSD/PSB (RGB, CMYK, 8 und 16 Bit), PNG, JPEG, WebP, TIFF, BMP, GIF, ICO, TGA, QOI, PNM, HDR, EXR, DDS, FITS, Farbfeld, SVG, Rohdaten von Kameras (DNG, CR2, CR3, NEF, ARW, RAF und weitere) |
| Speichern | `.pfp` verlustfrei, PSD-Kopie mit Ebenen |
| Exportieren | PNG, JPEG, WebP, TIFF, BMP, GIF, TGA, QOI, ICO; 16 Bit in PNG und TIFF, CMYK in JPEG und TIFF |
| Oberfläche | Fünf Themes, Deutsch, Englisch, Französisch und Spanisch, Befehlssuche, Hilfslinien, Raster, Lineale, Einrasten |
| Sicherheit | Automatische Sicherung, Wiederherstellung nach Absturz, Rückfrage vor dem Schließen |

### Seit 0.2.1

| Bereich | Umfang |
|---|---|
| Farbe | Lab, Graustufen, Duplex, Mehrkanal, 32 Bit je Kanal, Volltonfarben |
| Werkzeuge | Objektauswahl, Zeichenflächen, Slices, perspektivisches Freistellen, Ausbessern, inhaltsbasiertes Verschieben, Mischpinsel, Hintergrund-Radiergummi, Musterstempel, Notiz, Zählung |
| Pinsel | Struktur, dualer Pinsel, Farbeinstellungen, nasse Kanten, eigene Pinselspitzen |
| Ebenen und Vektoren | Vektormasken, Verknüpfen, Verkrümmen, Formen verrechnen, mehrere gespeicherte Pfade |
| Text | Mehrere Formate je Textebene, Schrift von rechts nach links |
| Formate | OpenRaster, XCF und Krita lesen und schreiben, PDN lesen, PSB und TIFF mit Ebenen schreiben, PDF ausgeben |
| Automatisierung | Pinselstriche in Aktionen, Kommandozeile (`pixelflop help`), MCP-Server (`pixelflop mcp`), Drucken |
| Leistung | Ebenen werden für die Anzeige auf der Grafikkarte zusammengerechnet, gespeichert wird das Ergebnis des Prozessors |

### Seit 0.2.2

| Bereich | Umfang |
|---|---|
| Malen | Verflüssigen, Symmetrie (Achsen, radial, Mandala) |
| Filter | 72 weitere: Kunst-, Mal-, Zeichen-, Strukturierungs-, Video- und weitere Filter |
| Ebenen | Ebenenkompositionen, Kanten säubern, Maske aus Transparenz, Aufräumen, Ebene als PNG |
| Auswahl | Motiv, Vergrößern, Ähnliches, aus Helligkeit, Auswahl transformieren, Ebenen auswählen |
| Bearbeiten | Einfügen an Originalposition, in und außerhalb der Auswahl, Verblassen, Erneut transformieren |
| Bild | Gleiche Farbe, Kanäle in Bilder aufteilen, Alles einblenden |
| Text | Groß- und Kleinschreibung, Blindtext, Text in Form oder Arbeitspfad |
| Ansicht und Protokoll | Hilfslinienlayout, Druckgröße, Ebene einpassen, Schnappschüsse |
| Design | Eigene Farben, Schrift, Größen, Ecken und Abstände, speicherbare Designs, Hell und Dunkel wie im System |

### Seit 0.2.3

| Bereich | Umfang |
|---|---|
| Fotos | RAW-Entwicklung, Panorama, HDR aus einer Belichtungsreihe, Ebenen automatisch ausrichten und überblenden (auch Schärfe stapeln) |
| Korrigieren | Korrekturpinsel, Objektivkorrektur mit Farbsäumen und Perspektive, Weitwinkelkorrektur |
| Auswahl | Himmel, Fokusbereich, Haare und Fransen verfeinern |
| Verformen | Inhaltsbasiert skalieren, Formgitter, perspektivisch verkrümmen, Fluchtpunkt mit Stempel in Perspektive |
| Rechnen | Filtergalerie, Bildberechnungen, Kanalberechnungen |
| Scans | Mehrere Fotos auf einmal freistellen und gerade ausrichten |
| Anzeige | „Einfach“ für das Nötigste, „Experte“ für alles |
| Automatisierung | Skripte, Befehlszeile und Assistent im Programm, MCP-Server für das offene Fenster |
| Modelle | Lokal über Ollama oder LM Studio, online über OpenRouter, ChatGPT, Gemini und Claude, eigene Server; Bilder erzeugen, sofern der Dienst das kann |

Der Assistent braucht einen eigenen Zugang zum gewählten Dienst, je nach Tarif kostet er Geld. PixelFlop schickt nur dann etwas an einen
Dienst, wenn du eine Nachricht oder eine Bildbeschreibung absendest. Schlüssel liegen in einer Datei, die nur das eigene Benutzerkonto lesen darf.

RAW-Dateien rechnet PixelFlop aus den Rohdaten, solange das Bild geöffnet ist. Danach bleibt das entwickelte Bild mit 16 Bit.

„Motiv auswählen“ rechnet auf dem eigenen Rechner nach Farben und Kanten. Es findet abgesetzte Motive gut, unruhige Hintergründe weniger.
Schnappschüsse gelten, solange das Bild geöffnet ist.

Unter Windows heißt das Programm für die Kommandozeile `pixelflop-cli.exe`.

### Seit 0.2.4: Text und Vektoren

| Bereich | Umfang |
|---|---|
| Text | Auf Pfaden und in Formen, Grundlinie, Breite, Höhe, hoch- und tiefgestellt, Unterschneidung, OpenType-Merkmale, Einzüge und Abstände je Absatz |
| Formate | Zeichen- und Absatzformate, denen Texte folgen |
| Schreiben | Glyphen, Suchen und Ersetzen über alle Textebenen, Rechtschreibprüfung, fehlende Schriften ersetzen, Punkttext in Absatztext und zurück |
| Formen | 36 fertige Formen, eigene Formen sichern, Auswahl in Form umwandeln |
| Austausch | Ebene als CSS oder SVG kopieren |

Die Rechtschreibprüfung nutzt Hunspell-Wörterbücher, die auf dem Rechner liegen oder die du lädst. PixelFlop bringt keine mit.

### Seit 0.2.4: 3D-Zeichnen

| Bereich | Umfang |
|---|---|
| Skizze | Linie, Rechtecke, Kreise, Bögen, Vieleck, Langloch, Ellipse, weiche Kurve, Punkt und Text auf Ebenen und ebenen Flächen; Stutzen, Verlängern, Auftrennen, Versetzen, Spiegeln, Ecken runden, Kanten übernehmen |
| Maße und Bedingungen | Waagerecht/senkrecht, parallel, rechtwinklig, tangential, gleich, gemeinsame Mitte, symmetrisch und weitere; die Skizze zeigt, was noch frei beweglich ist |
| Körper aus Skizzen | Extrudieren, Drehen, Führen, Übergang |
| Grundkörper | Quader, Zylinder, Kegel, Kugel, Ring, Vieleck-Säule, Keil, Rohr, Spirale |
| Ändern | Bohrung mit Senkung oder Gewinde, Gewinde, Verrunden, Fase, Aushöhlen, Formschräge, Drücken/Ziehen, Kombinieren, Teilen, Verschieben, Skalieren, Spiegeln, Muster |
| Ablauf | Zeitleiste zum Bearbeiten, Umsortieren, Ausschalten und Abspielen des Aufbaus, Parameter mit Formeln und Einheiten, Rückgängig |
| Prüfen | Messen, Schnitt, Überschneidungen, Druckprüfung mit Bauraum, Überhang, Wandstärke und Gewicht |
| Dateien | Eigenes Format `.pf3d` (ältere `.pixelflop3d` öffnen weiter); STL, 3MF, OBJ und GLB lesen und schreiben, PLY und USD schreiben, SVG und DXF als Skizze lesen und schreiben |
| Verbindung zum Bild | Bild als Relief oder Vorlage, Ansicht als Bild |
| Automatisierung | 15 Werkzeuge für Assistent, MCP und Skripte, Umwandeln und Auskunft auf der Kommandozeile |

### Seit 0.2.5: Bildbearbeitung

| Bereich | Umfang |
|---|---|
| Smartobjekte | Inhalt bearbeiten, ersetzen und exportieren, mit Dateien verknüpfen, Paket mit allen Dateien, elf Stapelmodi |
| Rahmen | Rechteckig, rund oder aus Text und Formen; Bild ausfüllen oder ganz zeigen |
| Paneele | 19, frei anzuordnen: rechts, links oder schwebend; Arbeitsbereiche sichern |
| Vorgaben | Pinsel, Formen, Verläufe, Stile, Muster, Farbfelder und Werkzeuge in Gruppen, mit Suche, als `.pfset` sichern |
| Fremde Vorgaben | ABR, GRD, PAT, ASL, CSH, ACO, ASE, ACT, GPL, GBR, GIH, VBR, GGR lesen; ASE, ACO und GPL schreiben |
| Anpassen | Tastenkürzel, Menüs und Werkzeugleiste |
| Ebenen | Suchen und filtern nach Art, Name und Farbmarkierung |
| Kopierquelle | Fünf Plätze, Drehung und Skalierung der Kopie |

### Seit 0.2.5: 3D-Zeichnen

| Bereich | Umfang |
|---|---|
| Skizze | Weitere Bögen, Kreise und Kurven, Stutzen durch Ziehen, Ausrichtungslinien, Muster, Verschieben, Drehen, Skalieren |
| Maße | Toleranzen, Anzeigemaße, Parameter jederzeit änderbar |
| Körper | Dünne Wand, Rippe und Steg, Teilen mit Passstiften, Teilebibliothek |
| Druck | Ausrichtung vorschlagen, Übergabe an ein Druckprogramm |

### Seit 0.2.6: 3D-Zeichnen

| Bereich | Umfang |
|---|---|
| Dateien | STEP lesen und schreiben, mit runden Flächen, Namen und Farben |
| Flächen | Löschen, teilen, ersetzen, Kuppel, Prägen auf ebenen und runden Flächen |
| Kanten und Ecken | Verrundung mit zwei Radien und in Mustern, Ecken abschneiden, Fräsecken |
| Körper | Zellen füllen, Hüllkörper, Netz verbessern |
| Bauteile | Zahnrad, Hohlrad, Zahnstange, Riemenscheibe, Keilwelle, Schraubdom, Falz, Schnapphaken, Fingerzinken, Zapfen und Schlitze |
| Muster | Am Weg, auf Punkten, Wabengitter |
| Hilfsgeometrie | Ebene durch drei Punkte, tangential und am Weg, Achse durch zwei Punkte oder aus zwei Ebenen, Punkte |
| Gewinde | Reihen M, M fein, UNC, UNF und G |
| Darstellung | Auf der Grafikkarte, ersatzweise auf dem Prozessor |

### Seit 0.2.7: Bildbearbeitung

| Bereich | Umfang |
|---|---|
| Bewegung | Zeitleiste mit Einzelbildern, Übergängen und Wiederholung; GIF, WebP und PNG mit Bewegung lesen und schreiben |
| Ansicht | Drehen, spiegeln, mehrere Fenster, gekoppelte Ansichten, Mustervorschau, vier Arten von Farbfehlsichtigkeit |
| Messen | Zehn Farbaufnehmer, Messprotokoll mit Maßstab, Gruppen beim Zählen, Ausgabe als CSV |
| Farbe | Bitmap, indizierte Farben mit Farbtabelle, Überfüllung in CMYK |
| Datei-Informationen | EXIF, IPTC und XMP lesen und schreiben, Aufnahmedaten entfernen |
| Serien | Bildprozessor, Kontaktabzug, Einpassen, Variablen und Datensätze |
| Aktionen | Bedingte Schritte, Programm zum Daraufziehen |
| Filter | Drei Beleuchtungen, neu beleuchten, Baum, verzierter Rahmen, Passepartout, Büttenrand |
| Malen | Kunstprotokollpinsel |
| Dateien | EXR mit mehreren Teilen, PDN schreiben, Bild aus der Zwischenablage, als Smartobjekt öffnen |

### Seit 0.2.7: 3D-Zeichnen

| Bereich | Umfang |
|---|---|
| Baugruppen | Bauteile mit eigenem Ursprung, mitgeführte Kopien, verknüpfte Dateien |
| Gelenke | Starr, drehend, schiebend, zylindrisch, Kugel; Grenzen und Antrieb durch andere Gelenke |
| Bewegung | Bewegungsstudie mit Kontakten, Ausgabe als GIF, WebP, PNG mit Bewegung oder Einzelbilder |
| Übersicht | Explosionsansicht, Stückliste, Varianten als Tabelle |
| Aussehen | Glanz, Metall, Durchsicht, Texturen, Farbe je Fläche, gerendertes Bild |
| Ansichten | Merken, vier nebeneinander |
| Auswahl | Gleiche, Kantenzug, Auswahlsätze |
| Prüfen | Krümmung, Zebrastreifen, Schwerpunkt, Zugänglichkeit |
| Stände | Vergleich und Verlauf in der Projektdatei |

### Seit 0.2.8: Technische Zeichnungen

| Bereich | Umfang |
|---|---|
| Ansichten | Vorn, hinten, links, rechts, oben, unten, schräg oder wie die 3D-Ansicht; abgeleitete Ansichten bleiben in einer Flucht |
| Schnitte und Einzelheiten | Gerade, gestufte und halbe Schnitte mit Schraffur, vergrößerte Ausschnitte |
| Maße | Länge, Abstand, Durchmesser, Halbmesser, Winkel; Zusätze, Hilfsmaße, Abmaße und Passungen; automatisch oder von Hand |
| Zeichen | Mittellinien, Oberflächen, acht Nahtarten, 14 Form- und Lagetoleranzen, Bezüge, Hinweise, Positionsnummern |
| Blatt | Papiergrößen und eigene Maße, Rahmen mit Feldern, Schriftfeld, Stückliste, Vorlagen, mehrere Blätter je Modell |
| Ausgabe | PDF mit allen Blättern, DXF mit Ebenen, SVG |

### Seit 0.2.8: Bildbearbeitung und Programm

| Bereich | Umfang |
|---|---|
| PSD, PSB, TIFF | Einstellungsebenen, Füllebenen, Muster und Ebenenstile bleiben bearbeitbar |
| Monitorprofil | Vom System oder selbst gewählt |
| macOS | Öffnen aus dem Finder, Menüleiste, Stiftdruck |
| Erweiterungen | Eigene Befehle und 3D-Bausteine als `.pfext`, siehe [Erweiterungen schreiben](ERWEITERUNGEN.md) |

### Seit 0.2.9: Bildbearbeitung

| Bereich | Umfang |
|---|---|
| Große Bilder | Bis 100.000 Pixel Kantenlänge und eine Milliarde Pixel, Auslagern auf die Festplatte, Anzeige in Stücken |
| Grafikkarte | Bewegungs-, Dreh-, Zoom-, Pfad-, Form- und Objektivunschärfe, Matter machen, Ölfarbe, große runde Pinsel |
| Protokoll | Gepackt im Speicher, bei Projekten nach dem Schließen erhalten, Platz einstellbar |
| Pinsel | Neigung und Drehung des Stifts, Stabilisierung, Farbdynamik je Strich |
| Gesten | Drehen, Zoomen und Verschieben mit zwei Fingern, Tippen für Rückgängig und Wiederherstellen |
| Wörterbücher | 21 Sprachen zum Herunterladen |

### Seit 0.2.9: Metallbau

| Bereich | Umfang |
|---|---|
| Blech | Grundblech, Laschen, Biegen an einer Linie, Freischnitt, K-Faktor |
| Abwicklung | Als Körper oder als DXF und SVG mit Biegelinien und Biegetabelle |
| Rahmen | Neun Profilarten und eigener Querschnitt, Gehrung oder stumpf, Zuschnittliste |
| Rohre und Kabel | Durch Punkte oder entlang einer Skizze, mit Bögen, weich oder mit Durchhang |
| Schweißnähte | Kehlnähte, durchgehend oder unterbrochen, mit Gesamtlänge |
| Platten | Teile platzsparend verteilen, je Werkstoff und Dicke |

### Seit 0.3.0: Fotos verwalten

| Bereich | Umfang |
|---|---|
| Übersicht | Ordner mit Vorschau, auch samt Unterordnern, Sterne, fünf Farben, Ablehnen, Stichwörter, Suche, Filter und Sortierung |
| Entwicklung | RAW-Einstellungen kopieren, einfügen, als Vorgabe sichern und auf viele Fotos anwenden |
| Vergleich | Mehrere Fotos nebeneinander, Serien und Belichtungsreihen, Schärfe je Aufnahme |
| Ordnen | Umbenennen nach Muster, Sammlungen, Diaschau |
| Ausgabe | Vorgaben für Web und Druck, Wasserzeichen aus Text oder Bild |

Die Angaben stehen als `.xmp` neben dem Foto. Das Original ändert PixelFlop nie.

### Seit 0.3.0: Flächen und freie Formen

| Bereich | Umfang |
|---|---|
| Freie Form | Fünf Ausgangsformen, Ecken, Kanten und Flächen ziehen, elf Bearbeitungen, scharfe Kanten, Spiegeln an drei Ebenen |
| Modellieren | Sieben Pinsel, Größe und Stärke, Umkehren, Spiegeln, einstellbare Feinheit |
| Flächen | Ziehen, drehen, führen, Übergang, füllen mit Wölbung, kopieren mit Abstand |
| Bearbeiten | Vernähen, verlängern, verdicken, an Ebene, Fläche oder Körper stutzen |
| Austausch | STEP mit exakten freien Flächen, offene Flächen bleiben beim Schreiben und Lesen offen |

### Seit 0.3.1: Bewegung und Video

| Bereich | Umfang |
|---|---|
| Schlüsselbilder | Lage, Deckkraft, Stil und Inhalt je Ebene, sieben Verläufe, volle Umdrehungen |
| Video | Als Ebene einfügen, kürzen, teilen, Geschwindigkeit, Lautstärke |
| Ton | MP3, WAV, M4A, AAC, FLAC, OGG und AIFF, Ein- und Ausblenden, Lautstärke |
| Zeichentrick | Zwiebelhaut mit einstellbarer Zahl der Nachbarbilder |
| Ausgabe | MP4 (H.264, HEVC), MOV (ProRes 4444, nur macOS), AVI, WebP, PNG, GIF, einzelne Bilder |

Videoformate wie H.264 und HEVC sind lizenzpflichtig. PixelFlop bringt dafür nichts mit, sondern nutzt, was das System kann:

| System | Liest und schreibt Video mit |
|---|---|
| macOS | AVFoundation, schon enthalten |
| Windows | Media Foundation, schon enthalten; HEVC braucht je nach Rechner eine Erweiterung aus dem Store |
| Linux | `ffmpeg`, aus der Paketverwaltung zu installieren |

AVI mit JPEG-Bildern liest und schreibt PixelFlop auf allen Systemen selbst.

### Seit 0.3.1: Layout und Druck

| Bereich | Umfang |
|---|---|
| Seiten | Mehrere Seiten, Doppelseiten, Ränder, Beschnitt, Seitenzahlen, Ebene auf alle Seiten |
| Text | Verkettete Rahmen, Fortsetzung auf neuen Seiten |
| Tabellen | Kopfzeilen, Farben, Linien, verbundene Zellen, Einfügen aus Tabellenkalkulationen |
| PDF | Öffnen mit Seitenauswahl; Ausgabe als PDF, PDF/X-1a und PDF/X-4 mit Marken, Heft und Nutzen |
| Vorlagen | Buch, Broschüre, Faltblatt, Postkarte, Visitenkarte, Etiketten, mit oder ohne Beispieltext |
| Codes | QR, Code 128, Code 39, EAN-13, EAN-8, UPC-A |

### Seit 0.3.1: Fertigen und Berechnen

| Bereich | Umfang |
|---|---|
| Fräsen | Sieben Arbeitsgänge, vier Fräser- und Bohrerarten, Rohteil und Nullpunkt, Haltestege, Vorschau des Abtrags, G-Code für vier Steuerungen |
| 3D-Druck | Schichtvorschau, fünf Füllungen, Stützen, Rand, Vase, Druckzeit und Filament, G-Code für Marlin, Klipper und RepRap |
| Laser und Plotter | Schnittbreite, Reihenfolge, Ritzen, Gravur von Bildern, Schleppmesser; GRBL, Marlin, HPGL, SVG, DXF |
| Belastung | Kraft, Druck, Drehmoment, Eigengewicht, Wärmedehnung; Spannung, Verformung und Sicherheit |
| Wärme | Feste Temperatur, Leistung und Kühlung durch Luft oder Wasser |
| Schwingung | Eigenfrequenzen mit und ohne Halterung |
| Material sparen | Form nach Belastung ausdünnen, als neuer Körper |

Alle Berechnungen sind Näherungen für gleichmäßiges Material. Sie helfen beim Entwerfen, ersetzen aber keinen Nachweis für Teile, von denen
Sicherheit abhängt. G-Code vor dem ersten Lauf in der Steuerung prüfen und ohne Material probefahren.

### Seit 0.3.2: HEIC, Fotos gemeinsam bearbeiten, Gebäude und Austausch

| Bereich | Umfang |
|---|---|
| HEIC und AVIF | Lesen mit Aufnahmedaten und Farbprofil; HEIC schreiben auf dem Mac. Windows braucht die HEIF- und HEVC-Erweiterungen aus dem Microsoft Store, Linux das Programm `heif-dec` |
| Fotos | Regler für alle markierten Fotos, gleicher Wert oder gleiche Änderung; Entwicklung ganz oder teilweise kopieren und einfügen |
| 3D-Oberfläche | Werkzeugleiste mit zehn Reitern, frei verschiebbare Boxen, sichtbare Werkstoffe, 18 Werkstoffe |
| Gebäude | Wände, Türen, Fenster, Durchbrüche, Grundriss mit Türbögen und Raumflächen |
| CAD lesen | IGES, BREP, FreeCAD (`.fcstd`), PLY und OFF |
| Punktwolken | PLY, PCD, XYZ, PTS und ASC; Maßstab, Feinheit, Abweichung und Glätten bleiben änderbar |
| Leiterplatten | KiCad (`.kicad_pcb`) und IDF (`.emn` mit `.emp`) |
| Roboter | URDF als ZIP mit Netzen, Gelenken, Grenzen, Gewicht und Trägheit |

### Seit 0.3.3: Schneller skizzieren und direkt ziehen

| Bereich | Umfang |
|---|---|
| Maße in der Skizze | Längen, Durchmesser und Winkel an allen Linien, beim Zeichnen eintippen oder später anklicken; mit Einheit; nur zum Bearbeiten, nicht in Zeichnungen und Ausgaben |
| Werkzeugleiste anordnen | Werkzeuge in Leiste und Menüs mit der Maus sortieren, auch über Gruppen und Reiter hinweg, jederzeit zurücksetzbar |
| Skizze aus Schnitt | Umriss von Körpern, Netzen und Scans an einer Ebene als Linien, Bögen und Kreise, mit einstellbarer Genauigkeit |
| Ziehen im Zeichenpanel | Ringe zum Drehen von Körpern, zwei Pfeile bei der Extrusion mit zwei Seiten |
| Bedienung | Links drehen, rechts verschieben, Mausrad zoomt, Auswahlrahmen mit Cmd oder Strg, alles umstellbar; schlankes Menü, alle Werkzeuge in den Reitern |

### Seit 0.3.4: Eigene Maussteuerung, Vorher/Nachher und Rendern wie im Fotostudio

| Bereich | Umfang |
|---|---|
| Maussteuerung | Drehen, Verschieben, Zoomen und Auswahlrahmen frei auf Maus- und Zusatztasten legen, getrennt für Bild, Fotos, 3D und Zeichnungsblatt; Mausrad, Tempo, einfacher Klick, fünf Vorlagen |
| Einstellungen | Bereiche in einer Seitenleiste, Suche, klappbare Abschnitte, jeder Bereich einzeln zurücksetzbar |
| Vorher/Nachher in „Fotos“ | Bearbeitet, Original oder geteiltes Bild mit verschiebbarer Linie; Tasten B und T |
| Fotos in der Bildbearbeitung | Übergabe samt Entwicklung, Speichern legt `<Name>_changed_copy` neben das Original, Ebenen bleiben erhalten, beide bilden einen Stapel |
| Bereiche in der Fotoentwicklung | Verlauf, Kreis und Pinsel mit eigenen Reglern, Rand an Kanten im Motiv, Anzeige in Rot; einzeln oder gemeinsam auf viele Fotos übertragbar |
| Kamera beim Rendern | Brennweite, Schärfentiefe mit Klick in die Vorschau, Blick in der Vorschau ziehen, Kameras im Modell merken |
| Licht beim Rendern | Flächenlicht, Punktlicht und Strahler; eigenes Rundumbild als HDR, EXR, JPG oder PNG, drehbar |
| Gerenderter Film | Objekt dreht sich, Kamera kreist um das feststehende Objekt, Kamerafahrt mit eigenen oder vorgeschlagenen Stationen und Bewegungsstudie als GIF, WebP, PNG oder Video, mit Fortschritt und Abbrechen |
| Hintergrund beim Rendern | Wiese, Betonboden, Holzbretter, Tisch im Raum, Marmorplatte oder eigenes Foto; getrennt vom Licht, mit Schatten, Maßstab, Drehung und Unschärfe der Ferne; für Bild und Film |
| Schraubenverbindungen | übereinander liegende Löcher finden, Schraube, Scheiben und Mutter in passender Größe vorschlagen und einsetzen |
| Gelenk durchfahren | erste Berührung und unterschrittenen Mindestabstand melden, Stelle zeigen, freien Bereich als Grenzen übernehmen |
| Auswahlpinsel | Auswahl aufmalen mit weicher Kante und sichtbarer Farbfläche |
| Einstellungsebenen | dazu Klarheit, Dunst entfernen, Lichter und Tiefen, Körnung |
| Kurvenstift | Punkte setzen, die Linie rundet sich von selbst; Ecken mit Alt oder Doppelklick |
| Pipette | mit Lupe; „Vom Bildschirm“ nimmt Farben außerhalb des Fensters auf |

### Seit 0.3.5: Rechtsklick-Menü, gegliederte Einstellungen und kurze Endungen

| Bereich | Umfang |
|---|---|
| Rechtsklick auf Körper | gleiches Menü im Modell und im Browser: Werkstoff, Erscheinungsbild, Kennfarbe, Deckkraft, Ausschneiden, Kopieren, Einfügen, Sperren, Isolieren, Kantenlinien, Verlauf suchen und entfernen, Ausgabe |
| Kollisionsgeometrie | je Körper für das Roboter-Modell: Netz, umhüllende Form, Quader, Zylinder, Kugel oder keine |
| Ursprungsebenen | 50 mm groß, bei winzigen Modellen kleiner und bei sehr großen größer |
| Einstellungen | Menüs gegliedert wie im Programm, Werkzeugleiste mit farbigen Symbolen und benannten Gruppen |
| Dateiendungen | `.pfp` für Bilder und `.pf3d` für Modelle, die bisherigen bleiben lesbar |
| KI-App verbinden | Anleitung mit fertigem Befehl oder Eintrag unter Einstellungen › KI Assistent |

### Seit 0.3.6: GLB und USD, doppelte Fotos, Übernehmen von der Karte

| Bereich | Umfang |
|---|---|
| Ansicht verschieben | mit gedrückter Maus auf der Fläche neben dem Bild, in fast jedem Werkzeug |
| Menüs | rollen in niedrigen Fenstern; „Datei“ mit Weitere Exporte, Bilder einfügen und Automatisieren |
| Vorlage für 3D | Knopf rechts in der Optionsleiste |
| Werkzeugleiste | farbige, größere Symbole, auf Wunsch grau |
| Holz | Maserung, Jahresringe und Poren nach der Form des Körpers, in der Ansicht und beim Rendern |
| Metall | Gedreht, Sonnenschliff, Perlschliff und Streifenschliff, passend zur Achse des Körpers |
| FITS | Bilder aus der Astronomie öffnen, mit automatischer Streckung und 32 Bit |
| GLB und USD | GLB schreiben und lesen, USDZ und USDA schreiben, mit Namen, Farben, Glanz und Durchsicht, ohne Texturen |
| Doppelte Fotos | in allen Ordnern: genau gleich, gleiches Bild oder ähnlich; Aufräumen in den Papierkorb nach Rückfrage |
| Kamera/Karte übernehmen | Ordner nach Datum, Umbenennen, Videos, zweite Sicherung, jede Kopie geprüft; die Karte bleibt unverändert |
| Startseite | zuletzt verwendete Dateien mit Vorschau, Anzahl einstellbar; Links zum Projekt |

### Seit 0.3.7: Skizzen und 3D-Werkzeuge schneller bedienen

| Bereich | Umfang |
|---|---|
| Eingabefelder beim Zeichnen | bleiben nach dem Loslassen der Maus offen, an der Form und rechts in der Box |
| Auswahl in der Skizze | Länge, Winkel, Durchmesser und Radius direkt ändern, auch für mehrere Elemente |
| Größe ziehen | eine Seite, Ecke oder Rundung allein ändert die Form an dieser Stelle, alle Seiten zusammen verschieben sie |
| Mehrere Stellen, ein Maß | Kreise, Vielecke, Rechtecke aus der Mitte und Ecken in der Skizze, Kanten, Flächen und Stellen im 3D-Bereich, Gewinde auf mehreren runden Flächen |
| Rechtsklick in der Skizze | Verschieben, Kopieren, Vervielfältigen, Bemaßen, Bedingungen, Löschen und mehr |
| Hilfslinien | von berührten Punkten und Linienmitten, Verlängerung und Lot, auch beim Ziehen |
| Gerüst aus Kanten | aus jeder Kante eines Körpers wird ein runder Stab |
| Verformen | Körper biegen, verdrehen, verjüngen und strecken, auch nur in einem Bereich |
| Füllwerkzeug | Lücken in Linien schließen, Farbe unter die Linien ziehen, Rand zeichnen |

### Seit 0.3.8: Rendern, Beschriften, Häuser und Hilfe

| Bereich | Umfang |
|---|---|
| Rechtsklick im Bild | Menü passend zum Werkzeug, mit Schiebereglern für Pinsel und andere Malwerkzeuge |
| Hilfe | Einführung beim ersten Start, Anleitungen mit Suche, passenden Befehlen und fünf Beispielen |
| Rendern | auf der Grafikkarte, laufend in der Ansicht, Rauschen glätten, Übergabe in Ebenen mit einer Auswahl je Körper; realistische Hintergründe rechnet der Prozessor |
| Strichzeichnung | Umriss, Kanten und verdeckte Linien als Vektorebenen |
| Beschriftung am Modell | Hinweise, Maße und Nummern, auch im gerenderten Bild |
| Oberflächen | 60 fertige mit Vorschaubild; das Gewicht richtet sich weiter nach dem Material, nicht nach der Oberfläche |
| Dächer | Sattel-, Walm- und Pultdach; Sattel- und Walmdach brauchen rechtwinklige Außenwände |
| Decken und Treppen | Decke oder Bodenplatte, Treppe gerade, mit Podest oder gewendelt; die Decke muss vor der Treppe da sein, damit sie sich öffnet |
| Geschosse und Räume | einzeln zeigen, Grundriss je Geschoss, Raumliste mit Flächen auch als CSV |
| Einrichtung | 25 Möbel, Küchen- und Badteile in jeder Größe |

### Seit 0.3.9: Zeitleiste und Rechtsklick auf Werkzeuge

| Bereich | Umfang |
|---|---|
| Zeitmarke | mit der Maus ziehen; neue Schritte kommen an dieser Stelle hinzu |
| Mehrere Schritte | Bereich wählen und gemeinsam verschieben, aussetzen, kopieren, kennzeichnen oder löschen |
| Ordner | Schritte zusammenfassen, zuklappen, benennen und als Ganzes verschieben |
| Ansichten | Leiste, große Ansicht mit Nummern, Namen, einer Zeile je Bauteil und Gelenken, Liste am linken Rand |
| Zusammenhänge | worauf ein Schritt aufbaut und was ihn braucht; verschieben geht nur, wenn danach kein Schritt scheitert |
| Löschen | nennt vorher die Schritte, die danach nicht mehr gelingen |
| Kopierte Schritte | auch in ein anderes Modell; fehlen dort die passenden Flächen oder Kanten, brauchen sie eine neue Auswahl |
| Rechtsklick auf ein 3D-Werkzeug | Startwert, Ergebnis, verwandte Werkzeuge, Platz in der Leiste, klein anzeigen, Favorit, Taste |
| Rechtsklick in der 3D-Ansicht | auch während ein Werkzeug läuft; bei Flächen der Schritt, aus dem sie stammen |
| Tasten der 3D-Werkzeuge | ein Buchstabe oder eine Ziffer, frei wählbar |

### KI-App auf diesem Rechner verbinden

Unter Einstellungen › KI Assistent oder Hilfe › „KI-App verbinden (MCP)“ die App auswählen, den Befehl oder Eintrag kopieren und den Schritten folgen.
Geschrieben wird in der KI-App, das eigene Abo genügt. Mit „MCP-Clients dürfen im offenen Fenster mitarbeiten“ siehst du jede Änderung im Fenster.

### Seit 0.2.4: MCP über das Netzwerk

Unter Einstellungen › KI Assistent lässt sich der Zugang für eine KI auf einem anderen Rechner oder in einer virtuellen Maschine einschalten.
„Eintrag mit Schlüssel kopieren“ liefert die Angaben für den Client.

| Angabe | Wert |
|---|---|
| Adresse | `http://<Adresse dieses Rechners>:7425/mcp`, der Port ist einstellbar |
| Übertragung | Streamable HTTP; ältere Clients nehmen `http://<Adresse>:7425/sse` |
| Kopfzeile | `Authorization: Bearer <Schlüssel>` |

- Der Zugang ist abgeschaltet, bis du ihn einschaltest. Ohne Schlüssel und aus Webseiten heraus antwortet er nicht.
- PixelFlop muss geöffnet sein. Vor dem Öffnen, Speichern und Schließen von Dateien fragt es nach, das lässt sich abschalten.
- Dateipfade gelten auf dem Rechner, auf dem PixelFlop läuft. Bilder zum Ansehen schickt PixelFlop der KI direkt.
- Die Verbindung ist nicht verschlüsselt und nur für das eigene Netz gedacht. Fragt die Firewall nach, eingehende Verbindungen erlauben.

## Fehlt oder ungeprüft

- 3D: Zeichnungen sind als PDF und SVG mit anderen Anzeigeprogrammen angesehen, DXF durch Zurücklesen geprüft, noch nicht in vielen CAD-Programmen.
- 3D: Geschlossene Ringe aus Gelenken, etwa ein Viergelenk, nähert PixelFlop schrittweise an. Geht eine Stellung nicht auf, steht ein Hinweis am Gelenk.
- 3D: Beim Lesen von STEP werden Flächen zu feinen Netzen. Die Schritte, aus denen ein Teil in einem anderen Programm entstand, stehen nicht in der Datei. Mit dem Pinsel modellierte Stellen und eingelesene Netze schreibt PixelFlop als viele kleine Ebenen.
- HEIC und AVIF sind unter macOS geprüft. Unter Windows und Linux ist dieser Teil übersetzt, aber noch nicht auf echten Rechnern ausprobiert.
- 3D: IGES, BREP, FreeCAD, Leiterplatten und URDF sind mit selbst erstellten Dateien nach den öffentlichen Beschreibungen geprüft, noch nicht mit vielen echten Dateien.
- 3D: KiCad-Dateien enthalten keine Höhen der Bauteile. PixelFlop schätzt sie nach Art und Größe.
- 3D: URDF kennt keine geschlossenen Ketten. Gelenke, die einen Ring schließen, lässt PixelFlop weg und sagt es.
- 3D: STL und 3MF sind durch Zurücklesen geprüft, noch nicht mit einem echten Druck oder allen Druckprogrammen.

- 3D: Profile haben scharfe Kanten, die Rundungen gewalzter Träger fehlen.
- Neigung und Drehung sind noch nicht mit einem echten Stift geprüft, Gesten für Touchbildschirme nur mit nachgestellten Eingaben. Unter Linux liefert das System Neigung und Drehung nicht an PixelFlop.
- 3D: Verdicken und Verlängern gehen bis zu mäßigen Wandstärken. Ist eine Fläche enger gekrümmt als die Wand dick, meldet PixelFlop das, statt ein falsches Ergebnis zu zeigen.
- Das Übertragen der RAW-Entwicklung ist mit selbst erzeugten Dateien geprüft, noch nicht mit Aufnahmen vieler Kameras.
- PSD endet bei 30.000 Pixeln Kantenlänge, größere Bilder gehen als PSB.
- PDN-Dateien aus PixelFlop sind durch Zurücklesen geprüft, noch nicht mit dem Ursprungsprogramm.
- Programme zum Daraufziehen sind als Ablauf geprüft, noch nicht auf allen drei Systemen gestartet. Sie brauchen das installierte PixelFlop.
- Video ist unter macOS geprüft. Unter Windows und Linux ist dieser Teil übersetzt, aber noch nicht auf echten Rechnern ausprobiert.
- PDF/X ist nach der Norm geschrieben und durch Zurücklesen geprüft, noch nicht mit dem Prüfprogramm einer Druckerei. PDF mit Kennwort lässt sich nicht öffnen.
- 3D: Fräsbahnen, Druckdateien und Laserdateien sind in der Vorschau geprüft, noch nicht auf echten Maschinen.
- 3D: Berechnungen sind mit Formeln für Balken und Wärmeleitung verglichen. Dünne Wände und scharfe innere Ecken trifft das Raster nur grob, dann hilft eine feinere Einstellung.
- Fremde Vorgabedateien sind mit selbst erzeugten Dateien nach den öffentlichen Formatbeschreibungen geprüft, noch nicht mit vielen echten Sammlungen. Sehr alte Verlaufsdateien (GRD vor Version 5) gehen nicht.
- Einstellungsebenen und Ebenenstile in PSD sind nach der öffentlichen Formatbeschreibung geschrieben und durch Zurücklesen geprüft. Was sich nicht übertragen lässt, meldet PixelFlop.
- Das Monitorprofil ist unter Windows und Linux noch nicht an echten Geräten geprüft, mit Wayland gibt es keine Umrechnung. Stiftdruck auf dem Mac ist noch nicht mit einem echten Stift geprüft.
- OpenRaster, XCF, Krita und PDN sind nicht mit den Ursprungsprogrammen gegengeprüft.
- Die RAW-Entwicklung ist mit einer selbst erzeugten DNG-Datei geprüft, noch nicht mit Dateien verschiedener Kameras.
- Die Anbindung der Modelle ist mit einem nachgebauten Dienst geprüft, noch nicht mit echten Zugängen aller Anbieter.
- Drucken ist noch nicht mit einem echten Drucker geprüft.
- PSD und TIFF sind in RGB, CMYK, Lab und Graustufen mit der Bildanzeige von macOS gegengeprüft, bei RGB und Graustufen auch mit 32 Bit.

## Bekannte Grenzen je System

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
