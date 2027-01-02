# Changelog

Alle nennenswerten Änderungen an PixelFlop stehen hier, die neueste Version zuerst.
Der Aufbau folgt [Keep a Changelog](https://keepachangelog.com/de/1.1.0/), die Nummern folgen [Semantic Versioning](https://semver.org/lang/de/).

## [0.3.9] – 2027-01-02

### Neu
- **Zeitleiste im 3D-Bereich ganz neu bedienen:**
  - Die Zeitmarke lässt sich mit der Maus ziehen. Neue Schritte kommen an ihrer Stelle hinzu.
  - Mit Umschalt oder Befehlstaste mehrere Schritte wählen und gemeinsam verschieben, aussetzen, kopieren, kennzeichnen oder löschen.
  - Schritte in Ordner legen, die sich benennen, zuklappen und als Ganzes verschieben lassen.
  - Große Ansicht mit Nummern und Namen, einer Zeile je Bauteil und den Gelenken darunter.
  - Der Verlauf auch als Liste links unter dem Browser.
  - Ein gewählter Schritt leuchtet im Modell auf. Rechts stehen Name, Kennfarbe, Maße, Rechenzeit, worauf er aufbaut und was ihn braucht.
  - Mehr im Rechtsklick-Menü: Maße ändern, Verrundung in Fase umwandeln und umgekehrt, im Browser zeigen, Kopieren und Einfügen auch in ein anderes Modell.
  - „Alles neu berechnen“ nennt den Schritt, der am längsten braucht.
- **Rechtsklick auf die 3D-Werkzeuge,** in der Leiste und im Menü der Gruppe:
  - Startwert festlegen, etwa Radius, Tiefe oder Wandstärke, auch als Parameter oder Rechnung.
  - Vorgeben, ob ein neuer Körper eigenständig bleibt, sich verbindet oder ausschneidet.
  - Verwandte Werkzeuge direkt starten.
  - In die Leiste legen oder herausnehmen, nur als kleines Symbol zeigen, als Favorit anheften und die Taste ändern.
- **Eigene Tasten für 3D-Werkzeuge** auch in den Einstellungen unter „Tastenkürzel“.
- **Rechtsklick in der 3D-Ansicht, während ein Werkzeug läuft:** Fertig, Abbrechen, Auswahl leeren, Kantenzug und Gleiche wählen.
- **Rechtsklick auf eine Fläche** führt zu dem Schritt, aus dem sie stammt, und zu seiner Skizze. Im leeren Raum kommen Favoriten, Rückgängig und der Tausch von Sichtbarem und Ausgeblendetem hinzu.
- **Hilfe:** Anleitungen zur Zeitleiste und zum Einrichten der 3D-Werkzeuge.
- **MCP:** neues Werkzeug `arrange_steps`, das mehrere Schritte verschiebt, gruppiert, kennzeichnet, aussetzt, kopiert oder löscht. `describe_model` nennt Ordner, Kennfarbe und mit Einzelheiten die Grundlagen jedes Schritts.

### Geändert
- **Sicherer löschen und verschieben:** Brauchen spätere Schritte, was gelöscht werden soll, fragt PixelFlop nach und nennt sie. Ein Schritt lässt sich nicht mehr an eine Stelle ziehen, an der danach etwas scheitern würde.

### Behoben
- Das MCP-Werkzeug `set_building` hatte eine ungültige Beschreibung und wurde deshalb von manchen KI-Apps ausgelassen.

## [0.3.8] – 2027-01-02

### Neu
- **Rechtsklick-Menü für jedes Werkzeug im Bildbereich:** Pinsel, Radierer, Stempel und andere zeigen Größe, Härte, Deckkraft und Fluss als Schieberegler. Bei einer Auswahl stehen dort Kopieren, Ausschneiden, Einfügen und neue Ebenen durch Kopie oder Ausschneiden. Text, Formen, Verlauf, Zuschneiden und Transformieren haben eigene Menüs.
- **Einführung beim ersten Start:** Sprache, Theme und Anzeige wählen, die drei Bereiche kennenlernen und mit einem Beispiel beginnen. Unter „Hilfe“ lässt sie sich jederzeit wieder öffnen.
- **Eingebaute Hilfe mit Beispielen** unter Hilfe › „Hilfe und Beispiele“ und auf der Startseite: kurze Anleitungen mit Suche, passenden Befehlen und fünf fertigen Beispielen, vom Plakat mit Ebenen bis zum Haus.
- **Rendern auf der Grafikkarte:** deutlich schneller als bisher. Modelle mit realistischem Hintergrund rechnet weiterhin der Prozessor, ebenso Rechner ohne passende Grafikkarte.
- **Gerenderte Ansicht:** Licht, Schatten und Spiegelungen laufend direkt im 3D-Fenster. Das Bild wird feiner, solange die Ansicht stillsteht.
- **Rauschen glätten:** Gerenderte Bilder sind mit weniger Rechenzeit sauber, die Stärke lässt sich einstellen.
- **Gerendertes Bild in Ebenen übergeben:** Hintergrund, Schatten, Spiegelung, Farbe, Glanz und Tiefe getrennt, dazu eine gespeicherte Auswahl je Körper.
- **Strichzeichnung:** Umriss, Kanten und verdeckte Linien der Ansicht als Vektorebenen, etwa für Anleitungen.
- **Beschriftung am Modell:** Hinweise, Maße und Nummern bleiben beim Drehen an ihrer Stelle und kommen mit in gerenderte Bilder und Strichzeichnungen.
- **Oberflächen-Bibliothek:** 60 fertige Metalle, Hölzer, Steine, Stoffe, Leder, Lacke, Gläser und Baustoffe mit Vorschaubild, zum Anklicken oder Daraufziehen.
- **Dächer, Decken und Treppen:** Sattel-, Walm- und Pultdach mit Überstand und Giebelwänden, Decken und Bodenplatten, Treppen gerade, mit Podest oder gewendelt, mit Geländer und Öffnung in der Decke.
- **Mehrere Geschosse:** ein neues Geschoss auf die obersten Wände setzen, auf Wunsch mit denselben Wänden, einzeln zeigen und für jedes einen eigenen Grundriss zeichnen.
- **Einrichtung und Sanitär:** 25 Möbel, Küchen- und Badteile in jeder Größe. Ein Klick auf eine Wand stellt sie mit dem Rücken daran.
- **Raumliste:** alle Räume mit Namen, Fläche, Umfang und Höhe, auch als CSV. Die Namen stehen im Grundriss.
- **MCP:** neue Werkzeuge für Strichzeichnung, Beschriftung und Gebäude, dazu Ebenen und Glätten beim Rendern sowie fertige Oberflächen.

### Behoben
- Der gestrichelte Rand einer Auswahl verschwand, solange man darin malte. Er bleibt jetzt sichtbar.

## [0.3.7] – 2026-12-30

### Neu
- **Werte beim Zeichnen in Ruhe eintippen:** Eine aufgezogene Linie oder Form bleibt nach dem Loslassen mit offenen Feldern stehen. Tab, Umschalt+Tab oder ein Klick wechselt das Feld, Eingabetaste oder ein Klick daneben übernimmt, Esc verwirft. Dieselben Felder stehen auch rechts in der Box.
- **Maße rechts in der Box ändern:** Länge und Winkel der gewählten Linie, Durchmesser und Radius von Kreisen und Bögen, auch für mehrere Elemente auf einmal.
- **Kreise, Vielecke und Rechtecke aus der Mitte an mehreren Stellen:** im Werkzeug nacheinander Punkte oder freie Stellen anklicken, dann rechts oder in der Ansicht eine Größe für alle angeben. Ein zweiter Klick nimmt eine Stelle wieder heraus. Abschalten lässt sich das mit „Mehrere Stellen anklicken“. Die Kreise bleiben eine Gruppe und ändern sich später gemeinsam, bis man sie aus der Gruppe löst.
- **Ecken in der Skizze gemeinsam verrunden oder abschrägen:** erst die Ecken wählen, dann das Maß festlegen, mit Vorschau.
- **Mehrere Stellen bei den 3D-Werkzeugen:** Nach jedem Klick auf eine Kante, Fläche oder Stelle steht das Maß sofort zum Tippen bereit, rechts und in der Ansicht. Gewinde gehen jetzt auf mehrere runde Flächen zugleich.
- **Rechtsklick-Menü in der Skizze** mit Verschieben, Kopieren, Vervielfältigen, Bemaßen, Versetzen, passenden Bedingungen, Löschen und dem letzten Werkzeug.
- **Verschieben in der Skizze** mit Pfeilen, Ring zum Drehen und Feldern in der Ansicht.
- **Mehr gestrichelte Hilfslinien:** Ausrichten an zuvor berührten Punkten und an Linienmitten, Verlängerung und Lot schräger Linien, auch für den ersten Punkt und beim Ziehen und Verschieben.
- **Formen an einer Seite größer ziehen:** Wer in der Skizze eine einzelne Seite, Ecke oder Rundung zieht, ändert dort die Größe, der Rest bleibt stehen. Sind alle Seiten gewählt, wandert die ganze Form. Mit „Bemaßen“ gesetzte Maße gelten weiter.
- **Gerüst aus Kanten:** macht aus jeder Kante eines Körpers einen runden Stab, auf Wunsch aus allen Kanten des Netzes. Auch über MCP.
- **Körper verformen:** biegen, verdrehen, verjüngen und strecken entlang einer Richtung, auf Wunsch nur in einem Bereich, mit Griff in der Ansicht. Auch über MCP.
- **Zeichnungen mit einem Klick ausmalen und umranden:** Das Füllwerkzeug schließt Lücken in den Linien, zieht die Farbe auf Wunsch ein Stück unter die Linien und kann einen Rand zeichnen.

### Geändert
- **Kästchen und Hauptknöpfe folgen dem Thema:** in den Einstellungen, in den Boxen der Skizze und des 3D-Bereichs, in Bildbearbeitung, Fotos und Dialogen. Eingeschaltetes ist in der Akzentfarbe gefüllt.

### Behoben
- In der perspektivischen Ansicht ließen sich lange Kanten in ihrer Mitte oft nicht anklicken, stattdessen wurde die Fläche gewählt.

## [0.3.6] – 2026-12-29

### Neu
- **Ansicht neben dem Bild verschieben:** Auf die Arbeitsfläche neben dem Bild drücken, halten und ziehen, ohne das Werkzeug zu wechseln. Auswahlen, Formen und Pinselstriche dürfen weiter knapp neben dem Bild beginnen. Verlauf, Zeichenstift, Freistellen, Slice und Zeichenfläche arbeiten auch dort wie bisher. Ein einfacher Klick neben das Bild hebt weiterhin die Auswahl auf.
- **Knopf „Vorlage für 3D“** rechts in der Optionsleiste: legt das Bild als Zeichenvorlage in den 3D-Bereich. In schmalen Fenstern bleibt das Symbol. Der Eintrag im Menü „Datei“ ist geblieben und steht jetzt auch in der einfachen Anzeige.
- **3D-Modelle als GLB und USD:** GLB für Webseiten und Spiele, USDZ und USDA für Render-Programme und die Vorschau auf Telefonen. Namen, Farben, Glanz und Durchsicht kommen mit, Texturen wie die Holzmaserung nicht. GLB lässt sich auch öffnen, außer wenn es mit Draco oder Meshopt gepackt ist.
- **Doppelte Fotos finden:** durchsucht alle Ordner der linken Spalte samt Unterordnern, wahlweise nach genau gleichen Dateien, dem gleichen Bild in anderer Größe oder anderem Format oder auch ähnlichen Aufnahmen. Was weg soll, wird vorgemerkt und wandert erst nach Rückfrage in den Papierkorb. Von jeder Gruppe bleibt mindestens ein Foto.
- **„Kamera/Karte übernehmen“ in „Fotos“** holt Fotos von Kamera oder Speicherkarte, mit Ordnern nach Aufnahmedatum, auf Wunsch mit neuen Namen, Videos und einer zweiten Sicherung an einem anderen Ort. Jede Kopie wird geprüft, vorhandene Dateien werden nie überschrieben, schon übernommene ausgelassen. Auf der Karte bleibt alles, wie es ist.
- **Bearbeitungsspuren auf Metall:** Gedreht, Sonnenschliff, Perlschliff und Streifenschliff als Texturen im 3D-Bereich, in der Ansicht und beim Rendern. Drehrillen und Strahlen laufen von selbst um die Achse des Körpers, die Kachelgröße bestimmt, wie fein sie sind.
- **FITS-Bilder aus der Astronomie öffnen,** in Graustufen oder Farbe, auch mit Kommazahlen. Schwache Nebel sind dank einer automatischen Streckung gleich zu sehen. Das Bild hat 32 Bit und lässt sich mit Tonwertkorrektur und Kurven weiter anpassen. Verkleinert gespeicherte FITS-Dateien (Kachelkompression) gehen nicht.
- **Startseite:** unten rechts Links zu GitHub und zu „Issues“ sowie ein kleiner Hinweis, wie sich das Projekt unterstützen lässt. „Fehler melden und Ideen“ steht auch im Menü „Hilfe“.

### Geändert
- **Lange Menüs rollen,** wenn das Fenster zu niedrig für sie ist. Das gilt für die Menüleiste im Fenster, alle Untermenüs und die langen Rechtsklick-Menüs.
- **Menü „Datei“** ist aufgeräumt: „Weitere Exporte“, „Bilder einfügen“ und „Automatisieren“ fassen zusammen, was vorher einzeln untereinander stand.
- **Werkzeugleiste im Bildbereich** mit farbigen, 2 px größeren Symbolen, passend zum 3D-Bereich. Unter Einstellungen › Werkzeugleiste lassen sie sich wieder grau stellen.
- **Holz im 3D-Bereich** sieht natürlich aus: Längsseiten mit Fladern, Fasern und Poren, Stirnseiten mit Jahresringen. Die Maserung folgt der längsten Seite des Körpers und läuft ohne Naht um Kanten und Rundungen, in der Ansicht und beim Rendern. Die Kachelgröße bestimmt, wie grob die Maserung ist.
- Die Einstellungsseite „KI“ heißt jetzt „KI Assistent“.
- **Zuletzt verwendet** auf der Startseite zeigt eine Liste mit Vorschaubild, Ordner und Alter. Wie viele Dateien dort stehen, von keiner bis zehn, bestimmen die Einstellungen.

### Behoben
- KI-Apps bekommen über MCP beim Speichern jetzt die kurze Endung `.pfp` genannt statt der alten.

## [0.3.5] – 2026-12-29

### Neu: Volles Rechtsklick-Menü für Körper
- **Dasselbe Menü im Modell und im Browser,** mit farbigen Symbolen, Tastenkürzeln und Trennlinien. Auch die Menüs für Skizzen, Flächen, Kanten, Bauteile und die Schritte der Zeitleiste sehen jetzt so aus.
- **Aussehen:** Werkstoff, Erscheinungsbild von matt bis Glas, Deckkraft und Kennfarbe. Die Kennfarbe steht als farbiger Streifen im Browser.
- **Zwischenablage:** Körper ausschneiden, kopieren und einfügen, auch in ein anderes Modell. Im selben Modell bleibt die Kopie mit dem Original verbunden, in einem anderen kommt sie als feste Form an.
- **Ansicht:** Isolieren (Cmd+I oder Strg+I), Ein- und Ausblenden (V), Auf Auswahl zoomen und Kantenlinien ausblenden. Gesperrte Körper lassen sich im Modell nicht mehr versehentlich anklicken oder löschen.
- **Verlauf:** „Im Verlauf suchen“ markiert die Schritte, aus denen ein Körper entstanden ist. „Verlauf entfernen“ macht daraus eine feste Form, „Samt Schritten entfernen“ löscht beides.
- **Ausgeben:** Als Netz speichern, An Druckprogramm übergeben und ein gemeinsamer Dialog für STEP, STL, 3MF, OBJ und PLY.
- **Kollisionsgeometrie** für die Ausgabe als Roboter-Modell: genaues Netz, umhüllende Form, Quader, Zylinder, Kugel oder keine.

### Neu: Hilfe zum Verbinden der eigenen KI-App
- **Einstellungen › KI und Hilfe › KI-App verbinden (MCP):** App auswählen, Schritte lesen, fertigen Befehl oder Eintrag kopieren. So arbeitet die KI-App mit PixelFlop, auch mit dem eigenen Abo und ohne API-Schlüssel.

### Geändert
- **Einstellungen › Menüs** ist gegliedert wie die Menüs selbst: Überschriften zum Auf- und Zuklappen, Untermenüs eingerückt. Das Kästchen einer Überschrift schaltet alles darunter, die Suche zeigt Treffer mit ihrer Gruppe.
- **Einstellungen › Werkzeugleiste** zeigt farbige Symbole und Gruppen mit Namen. Auf Wunsch bekommt auch die Werkzeugleiste selbst farbige Symbole.
- **Ursprungsebenen im 3D-Bereich** sind 50 mm groß, statt mit dem Modell zu wachsen. Nur bei winzigen Modellen sind sie kleiner und bei sehr großen größer. Sie lassen sich auch vor einem Körper gut anklicken.
- **Kürzere Dateiendungen:** Bilder heißen jetzt `.pfp`, 3D-Modelle `.pf3d`. Bisherige Dateien öffnen sich weiter und behalten beim Speichern ihren Namen.
- Gehört eine Datei mit dieser Endung zu einem anderen Programm, sagt PixelFlop das verständlich.

## [0.3.4] – 2026-12-28

### Neu: Maussteuerung nach Wunsch
- **Einstellungen › Steuerung:** Jede Maustaste lässt sich frei belegen, für Bild, Fotos, 3D-Modell und Zeichnungsblatt getrennt. Zur Wahl stehen Drehen, Verschieben, Zoomen und Auswahlrahmen, auch mit Umschalt, Alt, Cmd oder Strg und Leertaste. Eine Aufgabe kann mehrere Belegungen haben.
- Neu belegt wird mit einem Klick auf das Plus und der gewünschten Taste im Feld. Gehörte die Taste schon einer anderen Aufgabe, steht das dabei.
- **Fünf Vorlagen,** darunter „Mittlere Taste dreht“, „Rechte Taste dreht“ und eine für das Trackpad. Der Standard bleibt wie bisher und lässt sich jederzeit wiederherstellen.
- **Mausrad:** zoomen oder verschieben, je Bereich wählbar. Dazu Zoomrichtung, Zoomtempo und Drehtempo.
- **Einfacher Klick** mit rechter, mittlerer und den Seitentasten: etwa „Alles zeigen“, „Befehle suchen“ oder „Rückgängig“.
- Die Hinweise in der Fußleiste und im Fenster „Rendern“ nennen immer die eingestellte Belegung.

### Neu: Einstellungen mit Seitenleiste und Suche
- Links stehen die Bereiche in Gruppen, rechts die Einstellungen in klappbaren Abschnitten. Kürzel, Menüs und Werkzeugleiste sind jetzt ebenfalls hier zu finden.
- **Suche** mit Cmd+F oder Strg+F: findet Einstellungen und Befehle mit ihrem Kürzel und springt dorthin.
- Jeder Bereich lässt sich einzeln auf den Standard zurücksetzen.

### Neu: Vorher und nachher in „Fotos“
- **Drei Ansichten in der Fußleiste der Einzelansicht:** „Bearbeitet“, „Original“ und „Geteilt“. Die Taste B wechselt zwischen Original und Bearbeitet, T teilt das Bild.
- **Geteiltes Bild:** Eine Linie trennt Original und Bearbeitung und lässt sich nach links und rechts ziehen. Ein Doppelklick stellt sie in die Mitte. Zoom und Ausschnitt gelten für beide Seiten.

### Neu: Von „Fotos“ in die Bildbearbeitung und zurück
- **Der Knopf „Im Bildeditor bearbeiten“** übergibt ein Foto samt Entwicklung an die Bildbearbeitung. „Speichern und zurück zu Fotos“ legt das Ergebnis neben das Original und zeigt es sofort.
- **Das Original bleibt unverändert.** Die geänderte Fassung heißt wie das Original mit dem Anhang `_changed_copy`, etwa `IMG_1234_changed_copy.jpg`. Sterne, Farbe und Stichwörter gehen mit, in Sammlungen kommt sie ebenfalls.
- Ihre Ebenen liegen in einer PixelFlop-Datei daneben. Wer die Fassung erneut öffnet, arbeitet damit weiter.
- Original und Fassung erscheinen als Stapel. Ein Klick auf das Zeichen klappt ihn auf. Beim Umbenennen und Verschieben bleiben sie zusammen.

### Neu: Bereiche in der Fotoentwicklung
- **Verlauf, Kreis und Pinsel** wirken nur auf einen Teil des Fotos, etwa für einen dunkleren Himmel oder ein helleres Gesicht. Man zieht oder malt sie direkt auf das Foto. Jeder Bereich hat eigene Regler für Weißabgleich, Licht, Farbe, Schärfe und Rauschen.
- Griffe auf dem Foto verschieben, drehen und vergrößern einen Bereich. Der Pinsel hat Größe, weiche Kante und Deckkraft und kann radieren, auch mit Alt.
- „Rand an Kanten anpassen“ legt den Rand an das Motiv, „Umkehren“ wirkt überall außerhalb. Die Taste M zeigt den Bereich rot, das Auge schaltet ihn aus.
- **Für viele Fotos:** Bereiche gehen beim Kopieren und Einfügen mit, auf Wunsch nur sie allein und zusätzlich zu vorhandenen. Sind mehrere Fotos markiert, gilt jede Änderung an einem Bereich für alle. Auch Vorgaben merken sich Bereiche.
- Gerechnet wird bei Kameradateien aus den Rohdaten. Die Originale bleiben unverändert, Ausgabe und Bildbearbeitung übernehmen die Bereiche.
- MCP und Assistent können Bereiche ebenfalls setzen.

### Neu: Rendern mit eigener Kamera und eigenem Licht
- **Kamera:** Brennweite von 14 bis 300 mm und Schärfentiefe. Ein Klick in die Vorschau legt fest, wo es scharf ist. Kameras lassen sich im Modell merken und wieder abrufen.
- **Eigene Leuchten:** Flächenlicht, Punktlicht und Strahler mit Farbe, Stärke, Größe, Richtung, Höhe und Abstand. Ein Klick in die Vorschau richtet eine Leuchte aus.
- **Eigenes Umgebungsbild:** ein Rundumbild als HDR, EXR, JPG oder PNG. Es beleuchtet das Modell, spiegelt sich darin und ist auf Wunsch dahinter zu sehen. Auch die fertigen Umgebungen lassen sich drehen und abdunkeln.
- **Film:** Das Objekt dreht sich vor stehendem Hintergrund, oder es steht fest und die Kamera kreist einmal herum, etwa um den Tisch. Dazu Kamerafahrt entlang der gemerkten Kameras und Bewegungsstudie, alles gerendert mit Licht und Schatten. Stationen der Kamerafahrt legt man im Reiter „Film“ an, „Fahrt vorschlagen“ macht aus dem Blick eine fertige Fahrt. Ein Schieber zeigt vorab jede Stelle des Films. Ausgabe als GIF, WebP, PNG oder Video.
- **Blick in der Vorschau einstellen:** ziehen und zoomen mit derselben Mausbelegung wie im Modell.
- Während des Renderns zeigt die Fußleiste den Fortschritt und einen Knopf zum Abbrechen. Vorher steht dort, wie lange es etwa dauert.
- Licht und Kamera bleiben im Modell gespeichert.
- Assistent, MCP und Skripte können das ebenfalls.

### Neu: Realistischer Hintergrund beim Rendern
- **Unter „Umgebung“ gibt es die Auswahl „Hintergrund“:** Wiese, Betonboden, Holzbretter, Tisch im Raum und Marmorplatte. Das Modell steht darauf, wirft seinen Schatten und spiegelt sich, wo der Boden glänzt. In der Wiese stehen einzelne Halme vor dem Modell.
- Hintergrund und Licht sind getrennt wählbar. Maßstab, Drehung und Unschärfe der Ferne lassen sich einstellen.
- **Eigenes Foto:** Es steht hinter dem Modell, der Boden fängt nur den Schatten auf.
- Gilt für Bild und Film. PixelFlop berechnet die Hintergründe selbst, es liegen keine Bilder bei, das Paket wird dadurch nicht größer.

### Neu: Schraubenverbindungen
- **„Schraubenverbindungen“ im Reiter „Bauteile“** findet Löcher, die in mehreren Teilen übereinander liegen, und schlägt Schraube, Scheiben und Mutter in passender Größe und Länge vor. Senkungen, Sechskanttaschen und Gewindelöcher werden berücksichtigt.
- Angehakte Vorschläge kommen mit einem Klick ins Modell. Stößt ein Kopf an oder greift das Gewinde zu kurz, steht es dabei.
- Schrauben, Muttern und andere Normteile haben das Feld „Abstand zur Fläche“.

### Neu: Gelenk durchfahren
- **„Gelenk durchfahren“** bewegt ein Gelenk über seinen ganzen Bereich und meldet, wo sich Teile zuerst berühren oder den Mindestabstand unterschreiten. Ein Klick auf die Meldung fährt dorthin und markiert die Stelle.
- Der freie Bereich lässt sich als Grenzen des Gelenks übernehmen.

### Neu: Auswahl, Farbe und Zeichnen in der Bildbearbeitung
- **Auswahlpinsel (Taste W):** malt eine Auswahl direkt auf, mit weicher Kante und sichtbarer Farbfläche. Alt nimmt weg.
- **Klarheit, Dunst entfernen, Lichter und Tiefen und Körnung als Einstellungsebene:** jederzeit änderbar und mit Maske, bisher nur als Filter.
- **Kurvenstift:** Klicks setzen Punkte, die Linie rundet sich von selbst. Alt oder ein Doppelklick macht eine Ecke.
- **Pipette mit Lupe:** zeigt die Bildpunkte vergrößert. „Vom Bildschirm“ nimmt eine Farbe auch außerhalb des Fensters auf.
- Assistent, MCP und Skripte können Schraubenverbindungen, Gelenkfahrt und Hintergründe ebenfalls.

### Geändert
- Das Fenster „Rendern“ hat die Reiter Bild, Kamera, Licht, Umgebung und Film.
- Die Fotoentwicklung rechnet schneller, vor allem bei großen Bildern mit vielen Reglern.
- Gerenderte Bilder rauschen auf leicht glänzenden Flächen weniger.
- **KI-Assistent:** Versuche, die er selbst verbessert hat, erscheinen grau mit dem Zeichen ↻ statt rot. Änderungen an Schritten und Bauteilen nimmt er in mehr Schreibweisen an.

### Behoben
- **KI-Assistent: „Die Antwort war nicht lesbar“.** Meldet ein Dienst mitten in der Antwort eine Störung, steht jetzt der wahre Grund im Chat. Bei vorübergehenden Störungen versucht es der Assistent bis zu dreimal erneut.
- Kann ein Modell keine Bilder ansehen, arbeitet der Assistent ohne Bild weiter, statt abzubrechen.

## [0.3.3] – 2026-12-27

### Neu: Maße direkt in der Skizze
- **An jeder Linie, jedem Kreis und jeder Ecke steht beim Skizzieren das Maß.** Beim Zeichnen lässt es sich eintippen, danach genügt ein Klick auf die Zahl. So wird aus einem Quadrat mit einer Zahl ein Rechteck.
- Diese Maße dienen nur dem Bearbeiten. Zeichnungsblätter und Ausgaben zeigen sie nicht, dafür bleibt das Werkzeug „Bemaßen“. Mit „Als Bemaßung übernehmen“ wird aus einem solchen Maß eine richtige Bemaßung.
- Die Zahlen sind grün, etwas größer und zeigen ihre Einheit, auch beim Zeichnen und Eintippen. Eingegeben wird weiter nur die Zahl. Festgelegte Maße sind fett.
- Der Schalter „Maße an den Linien“ blendet sie aus.

### Neu: Werkzeugleiste selbst anordnen
- **Werkzeuge im 3D-Bereich lassen sich mit der Maus verschieben:** in der Leiste umstellen, aus dem Aufklappmenü in die Leiste ziehen oder im Menü nach oben. Wer ein Werkzeug über einen Reiter zieht, legt es dort ab, auch in einer anderen Gruppe.
- Nach unten aus der Leiste gezogen, verschwindet ein Werkzeug von dort. Im Menü seiner Gruppe bleibt es immer erreichbar.
- Die Anordnung bleibt nach einem Neustart erhalten. Ein Rechtsklick auf ein Werkzeug oder einen Gruppennamen stellt eine Gruppe oder die ganze Leiste zurück.

### Neu: Skizze aus einem Schnitt
- **„Skizze aus Schnitt“** zeichnet den Umriss eines Körpers oder Netzes an einer Ebene nach, mit Linien, Bögen und Kreisen statt vieler Ecken. Die Stelle wählt man mit dem Schieber der Schnittansicht oder über eine Ebene.
- Die Genauigkeit ist einstellbar, das glättet auch raue Scans. In einer offenen Skizze heißt das Werkzeug „Schnitt übernehmen“.
- Assistent, MCP und Skripte können das ebenfalls.

### Neu: Direkt im Zeichenpanel
- **Körper drehen:** „Verschiebung“ zeigt neben den Pfeilen drei Ringe. Ziehen dreht um X, Y oder Z und rastet bei Vielfachen von 15° ein, mit Strg oder Cmd geht es stufenlos. Die Winkel stehen auch als Felder bereit.
- **Extrusion mit zwei Seiten** hat einen zweiten, roten Pfeil für „Seite 2“. Flächen aus Linien ziehen ebenso zu beiden Seiten.

### Geändert
- **Maus im 3D-Bereich:** Links ziehen dreht, rechts ziehen verschiebt, das Mausrad zoomt nur noch. In Skizzen zeichnet die linke Taste, dort dreht Alt und Ziehen.
- **Auswahlrahmen in der 3D-Ansicht:** Cmd (Mac) oder Strg gedrückt halten und mit links ziehen. Nach rechts zählt nur, was ganz im Rahmen liegt, nach links alles, was er berührt. Liegt kein ganzer Körper darin, wählt er die sichtbaren Flächen oder Kanten. Mit Umschalt kommt die Auswahl dazu. Auch Schritte wie „Verrunden“ nehmen Kanten so auf.
- **Oberes Menü im 3D-Bereich** enthält nur noch Datei, Bearbeiten und Hilfe. Alles andere liegt in den Reitern der Werkzeugleiste. Theme, Sprache und Umfang der Oberfläche stehen im Reiter „Ansicht“.
- **Aufklappmenüs der Werkzeugleiste** sind nur noch so breit wie ihr Inhalt.
- **Einheiten stehen an mehr Stellen:** Bemaßungen mit Toleranz, Freiform, Stückliste, Gewindereihen, Fräser, Lasten und Wärme, dazu Breite und Höhe bei „Neu“ und „Bildgröße“.
- Beim Skizzieren und auf Zeichnungsblättern bleiben die übrigen Reiter erreichbar.
- Boxen am rechten Rand weichen einander aus, sobald eine aufklappt.
- „Durchsicht“ wirkt auch bei Körpern, die „Metallisch“ eingestellt sind.

### Behoben
- Die Leiste mit den Ansichten bleibt immer in der Mitte, auch wenn der Browser verschoben wird.
- Das Symbol für „Keil“ zeigt keine gestrichelte Linie mehr.
- Beim Ausgeben mehrseitiger Dokumente als PDF konnte PixelFlop in seltenen Fällen stehen bleiben, vor allem mit Druckfarben oder Ebenenstilen.

## [0.3.2] – 2026-12-27

### Neu: HEIC und AVIF
- **HEIC und AVIF öffnen**, auch im Fotobereich, mit Aufnahmedaten, Farbprofil und richtiger Drehung. Auf dem Mac speichert PixelFlop auch als HEIC.
- PixelFlop bringt dafür keine lizenzpflichtigen Teile mit. Auf dem Mac liest das Betriebssystem die Dateien, unter Windows die HEIF- und HEVC-Erweiterungen aus dem Microsoft Store, unter Linux das Programm `heif-dec`. Fehlt etwas, sagt PixelFlop, was zu installieren ist.

### Neu: Mehrere Fotos gemeinsam bearbeiten
- **Fotos markieren und einstellen:** Die Regler wirken auf alle markierten Fotos. Entweder bekommen alle denselben Wert, oder jedes Foto ändert sich ausgehend von seinem eigenen.
- **Entwicklung kopieren und einfügen**, vollständig oder nur ausgewählte Einstellungen, auch über Tasten und Rechtsklick.

### Neu: Oberfläche im 3D-Bereich
- **Werkzeugleiste mit Reitern:** Die wichtigsten Werkzeuge liegen offen und starten mit einem Klick. Ein Klick auf den Gruppennamen zeigt alle, ein Doppelklick auf einen Reiter klappt die Leiste ein.
- **Schwebende Boxen:** Browser, Eigenschaften und Parameter lassen sich frei verschieben und merken sich ihren Platz. Unten im Fenster klappen sie nach oben auf.
- **Werkstoffe sind in der Zeichenansicht zu erkennen:** Metall glänzt, Kunststoff schimmert, Polycarbonat und Glas sind durchsichtig. Neu sind Glas, Mauerwerk, Beton und Leiterplatte.

### Neu: Gebäude
- **Wände** aus den Linien einer Skizze, mit Dicke und Höhe. Ecken und Anschlüsse verbinden sich von selbst.
- **Türen, Fenster und Durchbrüche** auf eine Wand klicken, mit Rahmen, Flügeln, Brüstung und Öffnungswinkel.
- **Grundriss** als Zeichnungsblatt mit Türbögen, Raumflächen und Außenmaßen, als PDF, DXF oder SVG.

### Neu: Nachbauen und Austausch
- **IGES, BREP und FreeCAD-Dateien** lesen, dazu PLY und OFF.
- **Punktwolken und Scans** (PLY, PCD, XYZ, PTS, ASC): PixelFlop baut daraus einen geschlossenen Körper und erkennt Ebenen, Zylinder und Kugeln. Feinheit und Glättung bleiben änderbar.
- **Leiterplatten** aus KiCad und IDF einlesen, mit Bohrungen und Bauteilen.
- **Ausgabe für Roboter-Simulation** als URDF mit Bauteilen, Gelenken, Grenzen, Gewicht und Trägheit.
- Assistent, MCP und Skripte können all das ebenfalls.

### Geändert
- Der Startbildschirm zeigt keine Menüleiste mehr. Sie erscheint, sobald ein Bereich gewählt ist.
- Große Gewichte und Rauminhalte stehen in kg, t und m³.

### Behoben
- „Durchsichtigkeit“ wirkt stufenlos statt wie ein Schalter.
- „Metallisch“ ist in der Zeichenansicht zu sehen.
- „Glätten bis“ bei „Netz verbessern“ zeigt die richtige Einheit mm statt Grad.

## [0.3.1] – 2026-12-26

### Neu: Bewegung und Video
- **Schlüsselbilder** für Lage, Deckkraft, Stile, Text und Einstellungen, mit sieben Verläufen von gleichmäßig bis Aufprallen. Das Schlüsselbild entsteht von selbst, sobald eine Ebene sich ändert.
- **Videoebenen:** Filme einfügen, kürzen, teilen, beschleunigen und mit allen Ebenen kombinieren.
- **Tonspuren** mit Lautstärke, Ein- und Ausblenden, sichtbar als Welle in der Zeitleiste.
- **Zwiebelhaut** für Zeichentrick, die Bilder davor und danach scheinen durch.
- **Ausgabe** als MP4, MOV, AVI, bewegtes WebP, PNG und GIF oder als einzelne Bilder.
- PixelFlop bringt keine lizenzpflichtigen Videoteile mit. MP4 und MOV liest und schreibt das Betriebssystem, unter Linux das Paket `ffmpeg`. AVI geht überall.

### Neu: Layout und Druck
- **Mehrere Seiten** in einem Dokument, einzeln oder als Doppelseiten, mit Rändern, Beschnitt und Seitenzahlen.
- **Textrahmen verketten:** Der Text läuft im nächsten Rahmen weiter, auf Wunsch auf neuen Seiten.
- **Tabellen** mit Kopfzeile, Farben, Linien und verbundenen Zellen, auch aus einer Tabellenkalkulation eingefügt.
- **PDF öffnen** und Seiten auswählen, als einzelne Bilder oder als ein Dokument.
- **PDF für die Druckerei:** PDF/X-1a und PDF/X-4 mit Beschnitt, Marken und Farbkeil. Text und Formen bleiben Vektoren. Dazu Hefte zum Falzen und mehrere Nutzen je Bogen.
- **Vorlagen** für Bücher, Broschüren, Faltblätter, Postkarten, Visitenkarten und Etiketten.
- **QR- und Strichcodes:** QR, Code 128, Code 39, EAN-13, EAN-8 und UPC-A. Die Prüfziffer kontrolliert PixelFlop.

### Neu: Fertigen im 3D-Bereich
- **Fräsen:** Planfräsen, Schruppen, Taschen, Konturen mit Haltestegen, Bohren und Schlichten, mit Werkzeugtabelle. Die Vorschau zeigt den Abtrag und färbt, wo zu tief gefräst würde oder Material stehen bleibt. Ausgabe als G-Code für GRBL, LinuxCNC, ISO-Steuerungen und Marlin.
- **Schichten für den 3D-Druck:** eigene Vorschau je Schicht mit Druckzeit und Filament, fünf Füllungen, Stützen, Rand und Vasenmodus. Die Druckdatei passt zu Marlin, Klipper und RepRap.
- **Laser und Schneidplotter:** Schnittbreite ausgleichen, innen vor außen schneiden, Biegelinien ritzen, Bilder gravieren. Ausgabe als G-Code, HPGL, SVG oder DXF.

### Neu: Berechnen im 3D-Bereich
- **Belastung:** Spannung, Verformung und Sicherheit unter Kräften, Druck, Drehmoment und Eigengewicht, farbig am Modell.
- **Wärme** mit Heizung und Kühlung, auf Wunsch samt Wärmedehnung.
- **Eigenfrequenzen** mit bewegter Vorschau.
- **Material sparen:** PixelFlop sucht eine leichtere Form, die dieselbe Last trägt, und legt sie als neuen Körper an.
- Vier neue Werkzeuge für Assistent, MCP und Skripte.

### Geändert
- „Auswahl“ steht im 3D-Bereich jetzt unter „Bearbeiten“, damit die Menüleiste auch auf kleineren Bildschirmen passt.

## [0.3.0] – 2026-12-26

### Neu: Fotos verwalten, der dritte Bereich
- **Ordner mit Vorschau**, Sternen, Farben, Ablehnen, Stichwörtern, Suche und Filter. Die Originale bleiben unverändert, alle Angaben liegen in kleinen Dateien daneben (`.xmp`).
- **RAW-Entwicklung übertragen:** Einstellungen kopieren und auf viele Fotos anwenden, als Vorgabe sichern, jederzeit zurücknehmen.
- **Vergleichen:** mehrere Aufnahmen nebeneinander, Serien und Belichtungsreihen erkennt PixelFlop selbst und schlägt die schärfste vor.
- **Umbenennen in Serie** nach Muster, RAW und JPEG derselben Aufnahme behalten denselben Namen. Dazu **Sammlungen** und **Diaschau**.
- **Ausgabe** mit Vorgaben für Web und Druck: Größe, Schärfe, Dateigröße und **Wasserzeichen** aus Text oder Bild.
- Kommandozeile mit `pixelflop photos` und `pixelflop output`, vier neue Werkzeuge für Assistent, MCP und Skripte.

### Neu: Flächen und freie Formen im 3D-Bereich
- **Freie Form:** aus Quader, Kugel, Zylinder, Ring oder Blatt weiche Formen ziehen. Ecken, Kanten und Flächen bewegen, skalieren und drehen, dazu herausziehen, einrücken, teilen, verbinden, schließen, scharfe Kanten und Spiegeln.
- **Modellieren** wie mit Ton: Auftragen, Aufblasen, Glätten, Ebnen, Kneifen, Rille und Greifen. Das Netz wird nur unter dem Pinsel feiner.
- **Flächen ohne Dicke:** Linien ziehen, drehen, führen und verbinden, Ränder füllen, Flächen von Körpern kopieren.
- **Vernähen, verlängern, verdicken und stutzen.** Schließen sich die Flächen rundum, entsteht ein Körper.
- **STEP mit exakten Flächen:** Freie Formen, Übergänge und geführte Körper bleiben echte Flächen statt vieler Dreiecke, offene Flächen bleiben offen.
- Rückgängig nimmt beim freien Formen und Modellieren jeden Handgriff einzeln zurück.

### Geändert
- Der Umschalter für die Bereiche steht jetzt oben rechts, in der Reihenfolge Bild, Fotos, 3D. Der Startbildschirm folgt derselben Reihenfolge.
- Offene Flächen zeigen in der Ansicht beide Seiten.
- STL und 3MF lassen offene Flächen weg. Bleibt nichts übrig, sagt PixelFlop, was zu tun ist.

## [0.2.9] – 2026-12-25

### Neu: Große Bilder und Geschwindigkeit
- **Sehr große Bilder:** bis 100.000 Pixel Kantenlänge und eine Milliarde Pixel. PixelFlop berechnet für die Anzeige nur die sichtbaren und veränderten Teile. Reicht der Arbeitsspeicher nicht, weicht es auf die Festplatte aus.
- **Filter und Pinsel auf der Grafikkarte:** Bewegungs-, Dreh-, Zoom-, Form- und Pfadunschärfe, Objektivunschärfe, Matter machen, Ölfarbe und große runde Pinsel. Ohne passende Grafikkarte rechnet weiter der Prozessor.
- **Protokoll:** Die Schritte liegen gepackt im Speicher und brauchen viel weniger Platz. Bei Projekten sind sie auch nach dem Schließen und erneuten Öffnen noch da.
- Neue Einstellungsseite **Speicher** für Arbeitsspeicher, Auslagerungsordner und Protokoll.

### Neu: Pinsel und Bedienung
- **Stift:** Neigung formt die Spitze, die Drehung des Stifts dreht sie mit (macOS und Windows).
- **Stabilisierung:** Der Pinsel läuft dem Zeiger wie an einer Schnur nach, auf Wunsch holt er am Ende auf.
- **Farbdynamik je Strich** statt je Tupfer.
- **Gesten:** Ansicht mit zwei Fingern drehen, auf dem Mac-Trackpad mit zwei Fingern doppelt tippen für ganzes Bild oder 100 %. Auf Touchbildschirmen verschieben, zoomen und drehen zwei Finger, kurzes Tippen mit zwei oder drei Fingern nimmt zurück oder wiederholt.
- **Wörterbücher** für 21 Sprachen im Programm laden, mit Angabe der Lizenz.

### Neu: Metallbau im 3D-Bereich
- **Blechteile** aus einem Profil oder Linienzug, Laschen mit Biegung und Freischnitt, Biegen an einer Linie.
- **Abwicklung** mit Biegelinien und Biegetabelle als DXF oder SVG.
- **Rahmen aus Profilen:** Rohre, Winkel, Träger, Flach- und Rundstäbe, Aluprofile oder ein eigener Querschnitt, mit Gehrung oder stumpf gestoßen. Die **Zuschnittliste** verteilt die Stücke auf Stangen.
- **Rohr- und Kabelwege** durch Punkte oder entlang einer Skizze, **Schweißnähte** dort, wo Körper aneinanderstoßen.
- **Auf Platten verteilen:** flache Teile platzsparend anordnen und als DXF oder SVG ausgeben.
- Drei neue Werkzeuge für Assistent, MCP und Skripte.

### Geändert
- PSD-Dateien enden wie vom Format vorgesehen bei 30.000 Pixeln Kantenlänge, größere Bilder gehen als PSB.
- DXF-Dateien mit Linienzügen der alten Bauart werden gelesen.
- Geschlossene Hohlräume in Körpern bleiben beim Rechnen erhalten.

## [0.2.8] – 2026-12-25

### Neu: Technische Zeichnungen im 3D-Bereich
- **Zeichnungsblatt** mit Vorder-, Drauf- und Seitenansicht und Schrägbild, Maßstab und Anordnung kommen von selbst. Weitere Ansichten lassen sich ableiten, verschieben und einzeln einstellen, verdeckte Kanten erscheinen gestrichelt.
- **Schnitte** entlang einer Linie, auch mit Stufen oder nur zur Hälfte, und vergrößerte **Einzelheiten**.
- **Bemaßung:** Längen, Durchmesser, Halbmesser und Winkel mit einem Werkzeug, mit Toleranzen und Passungen. „Automatisch bemaßen“ setzt Außenmaße, Bohrungen und Mittellinien.
- **Zeichen** für Oberflächen, Schweißnähte, Form- und Lagetoleranzen, Bezüge, dazu Hinweistexte.
- **Schriftfeld, Stückliste und Positionsnummern**, eigene Vorlagen für Blätter, Papier von A5 bis A0 und US-Größen, europäische und amerikanische Anordnung.
- **Ausgabe als PDF, DXF und SVG.** Im PDF bleiben Linien scharf und Texte durchsuchbar.
- Die Zeichnung folgt dem Modell: Ändert sich ein Teil, ändern sich Ansichten und Maße mit.
- Vier neue Werkzeuge für Assistent, MCP und Skripte. Auf der Kommandozeile macht `pixelflop convert teil.pixelflop3d --to teil.pdf` eine bemaßte Zeichnung.

### Neu: Erweiterungen
- **Eigene Befehle und 3D-Bausteine** in einer Datei mit der Endung `.pfext`, selbst geschrieben oder von anderen. Verwalten, prüfen, ein- und ausschalten im Menü.
- Erweiterungen kommen nicht ins Internet und nicht an andere Programme. Dateien öffnen und speichern sie nur nach Rückfrage.
- 3D-Bausteine sind ein Schritt in der Zeitleiste mit eigenen Angaben. Wie man sie schreibt, steht in [docs/ERWEITERUNGEN.md](docs/ERWEITERUNGEN.md).

### Neu: Bildbearbeitung
- **PSD, PSB und TIFF** behalten Einstellungsebenen, Füllebenen, Muster und Ebenenstile, beim Lesen und beim Schreiben. Bisher standen sie nur im zusammengerechneten Bild.
- **Farbprofil des Monitors:** PixelFlop übernimmt es unter Windows und Linux mit X11 vom System, unter macOS rechnet das System selbst um. In den Einstellungen lässt sich ein anderes wählen.

### Neu auf dem Mac
- Dateien öffnen sich per Doppelklick im Finder, über „Öffnen mit“ und durch Ziehen auf das Symbol im Dock.
- Die Menüs stehen in der Menüleiste von macOS, auf Wunsch zusätzlich im Fenster.
- Stiftdruck wird ausgewertet.

### Geändert
- Projekte mit Zeichnungen oder eigenen Bausteinen brauchen zum Öffnen mindestens diese Version. Ältere Projekte öffnen sich wie bisher.

## [0.2.7] – 2026-12-25

### Neu: Bildbearbeitung
- **Zeitleiste für bewegte Bilder:** Einzelbilder anlegen, verschieben, mit Übergängen füllen und abspielen. GIF, WebP und PNG mit Bewegung öffnen sich als Bildfolge und lassen sich wieder so ausgeben.
- **Ansicht drehen und spiegeln**, ohne das Bild zu ändern. Mehrere Fenster nebeneinander, auch für dasselbe Bild, auf Wunsch mit gekoppelter Ansicht.
- **Farbfehlsichtigkeit** prüfen: rotblind, grünblind, blaublind und farbenblind.
- **Mustervorschau:** Das Bild wiederholt sich beim Malen nach allen Seiten.
- **Messen:** bis zu zehn Farbaufnehmer, Messprotokoll mit Maßstab und Ausgabe als Tabelle, Gruppen beim Zählen.
- **Bitmap und indizierte Farben** mit bearbeitbarer Farbtabelle. **Überfüllung** für den Druck in CMYK.
- **Datei-Informationen:** Titel, Urheber, Stichwörter, Copyright und Aufnahmedaten lesen und schreiben. Kamera, Zeitpunkt und Ort lassen sich entfernen.
- **Viele Bilder auf einmal:** Bildprozessor, Kontaktabzug und Einpassen auf eine Höchstgröße.
- **Variablen und Datensätze:** Texte, Bilder und Sichtbarkeit aus einer Tabelle füllen und als Serie ausgeben.
- **Aktionen** mit bedingten Schritten. Aus einer Aktion wird ein kleines Programm, auf das man Bilder zieht.
- **Neue Filter:** Beleuchtung mit Punktlicht, Strahler und Sonne, neu beleuchten, Baum, verzierter Rahmen, Passepartout und Büttenrand.
- **Kunstprotokollpinsel** malt einen früheren Stand mit gemalten Strichen nach.
- **EXR** mit mehreren Teilen lesen und schreiben, **PDN** schreiben.
- Neues Bild aus der Zwischenablage, Datei als Smartobjekt öffnen.

### Neu: 3D-Zeichnen
- **Baugruppen:** Körper zu Bauteilen mit eigenem Ursprung zusammenfassen. Kopien folgen dem Vorbild, verknüpfte Dateien laden sich nach jeder Änderung neu.
- **Gelenke:** starr, drehend, schiebend, zylindrisch und als Kugel, mit Grenzen. Ein Gelenk kann ein anderes antreiben, etwa bei Zahnrädern.
- **Bewegungsstudie** mit Kontakten, die auf Wunsch anhält, wenn Teile anstoßen. Ausgabe als bewegtes Bild oder als einzelne PNG.
- **Explosionsansicht** und **Stückliste** mit Anzahl, Werkstoff und Gewicht.
- **Varianten:** mehrere Ausführungen eines Teils in einer Tabelle, alle auf einmal exportieren.
- **Oberflächen:** Glanz, Metall, Durchsicht, acht Texturen oder ein eigenes Bild, einzelne Flächen einfärben.
- **Rendern** mit Licht, weichen Schatten, Spiegelungen und vier Umgebungen.
- **Ansichten merken** und vier Ansichten nebeneinander.
- **Auswählen:** gleiche Kanten und Flächen, ganzer Kantenzug, Auswahl unter einem Namen festhalten.
- **Prüfen:** Krümmung, Zebrastreifen, Schwerpunkt im Bild und Zugänglichkeit für Werkzeuge.
- **Vergleich** mit einem anderen Stand oder einer Datei und **Verlauf** mit früheren Ständen in der Projektdatei.
- Sieben neue Werkzeuge für Assistent, MCP und Skripte: Bauteile, Gelenke, Stückliste, Varianten, Rendern und Animation.

### Geändert
- Der 3D-Bereich hat eigene Menüs für Baugruppe und Auswahl.
- Projekte mit den neuen Funktionen brauchen zum Öffnen mindestens diese Version. Ältere Projekte öffnen sich wie bisher.

## [0.2.6] – 2026-12-25

### Neu: 3D-Zeichnen
- **STEP lesen und schreiben:** Körper mit ebenen und runden Flächen, Namen und Farben für andere CAD-Programme, in der App, auf der Kommandozeile und für Assistenten.
- **Darstellung auf der Grafikkarte:** Auch Modelle mit über einer Million Dreiecken lassen sich flüssig drehen. Ohne passende Grafikkarte zeichnet wie bisher der Prozessor.
- **Flächen bearbeiten:** löschen, teilen, ersetzen, zu einer Kuppel wölben. Text und Profile lassen sich auf ebene und runde Flächen prägen.
- **Verrunden** mit unterschiedlichem Radius an Anfang und Ende und innerhalb von Mustern. **Ecken abschneiden.**
- **Aushöhlen** klappt auch, wenn eine Rundung kleiner ist als die Wand.
- **Muster** entlang eines Wegs und auf den Punkten einer Skizze. **Wabengitter** mit Waben, Quadraten, Kreisen oder Dreiecken.
- **Maschinenteile:** Zahnrad, Hohlrad und Zahnstange, Riemenscheibe für neun Zahnriemen, Keilwelle mit passender Nabe.
- **Kunststoffteile:** Schraubdom mit Rippen, Falz für Deckel und Gehäuse, Schnapphaken mit Aussparung im Gegenstück.
- **Laserteile:** Fingerzinken, Zapfen und Schlitze, Fräsecken.
- **Zellen** zwischen sich schneidenden Körpern einzeln füllen, **Hüllkörper** eng anliegend, als Quader oder Zylinder.
- **Netz verbessern:** Krümel entfernen, Dreiecke verringern, Ebenen, Zylinder und Kugeln wiedererkennen.
- **Hilfsgeometrie:** Ebene durch drei Punkte, tangential oder am Weg, Achse durch zwei Punkte oder aus zwei Ebenen, Konstruktionspunkte. Dafür lassen sich Ecken, Kanten und Skizzenpunkte anklicken.
- **Gewindereihen nach Norm** zur Auswahl: metrisch, UNC, UNF und Rohrgewinde.

### Geändert
- Die Befehle für Bauteile und für Muster haben im 3D-Bereich eigene Menüs.
- 3D-Projekte mit den neuen Schritten brauchen zum Öffnen mindestens diese Version. Ältere Projekte öffnen sich wie bisher.

## [0.2.5] – 2026-12-25

### Neu: Bildbearbeitung
- **Paneele frei anordnen:** Reiter in andere Gruppen, an den linken oder rechten Rand oder frei ins Fenster ziehen, einklappen und schließen. Das Menü „Fenster“ zeigt alle Paneele.
- **Arbeitsbereiche:** vier fertige Anordnungen (Standard, Malen, Fotografie, Grafik und Text), eigene lassen sich sichern.
- **Neue Paneele:** Info, Kopierquelle, Stile, Muster, Verläufe und Werkzeugvorgaben.
- **Kopierquelle:** fünf Plätze für Kopierstempel und Reparaturpinsel, die Kopie lässt sich drehen und skalieren.
- **Vorgaben mit Gruppen und Suche** für Pinsel, Formen, Verläufe, Stile, Muster, Farbfelder und eingestellte Werkzeuge. Sichern und Laden als `.pfset`.
- **Vorgabedateien anderer Programme laden:** ABR, GRD, PAT, ASL, CSH, ACO, ASE, ACT, GPL, GBR, GIH, VBR und GGR. Farbfelder lassen sich als ASE, ACO und GPL sichern.
- **Smartobjekte:** Inhalt als eigenes Bild bearbeiten, ersetzen und exportieren. Mehrere Ebenen bleiben darin erhalten.
- **Verknüpfte Smartobjekte** folgen einer Datei und laden sie nach jeder Änderung neu. „Als Paket sichern“ legt das Bild mit allen verknüpften Dateien in einen Ordner.
- **Stapelmodi:** elf Rechenarten über viele Ebenen, etwa Median gegen Passanten und Mittelwert gegen Rauschen. „Dateien als Ebenen laden“ bereitet das vor.
- **Rahmen:** Werkzeug für rechteckige und runde Rahmen, die ein eingesetztes Bild ausfüllt oder ganz zeigt. Auch Text und Formen werden zum Rahmen.
- **Ebenen suchen** und nach Art, Name oder Farbmarkierung filtern.
- **Oberfläche anpassen:** eigene Tastenkürzel, ausgeblendete Menüpunkte und eine eigene Werkzeugleiste.
- Bildmuster als Füllung von Ebenen und Formen und als Überlagerung.

### Neu: 3D-Zeichnen
- **Skizzen:** Bogen direkt aus dem Linienwerkzeug, Bogen tangential, Kreis an zwei oder drei Linien, Langloch als Bogen, Vieleck über die Seite, Kontrollpunktkurve, Kegelschnitt und Übergangskurve. Weiche Kurven haben Griffe.
- **Stutzen durch Ziehen** über mehrere Linien, Ausrichtungslinien und Fangvorschläge beim Zeichnen.
- **Muster, Verschieben, Drehen und Skalieren** in Skizzen.
- **Maße** mit Toleranzen oder nur zur Anzeige in Klammern. Parameter lassen sich ändern, während eine Skizze oder ein Schritt offen ist.
- **Dünne Wand** aus offenen Profilen, **Rippe und Steg**.
- **Teilen mit Passstiften** für Teile, die größer sind als das Druckbett.
- **Teilebibliothek:** Schrauben, Muttern, Unterlegscheiben, Einpressmuttern und Lager mit passender Bohrung.
- **Druck:** Ausrichtung vorschlagen und das Teil an ein installiertes Druckprogramm übergeben.

### Geändert
- Eigene Pinsel und Formen liegen jetzt in der Vorgabensammlung, vorhandene übernimmt PixelFlop beim ersten Start.
- Projekte aus 0.2.5 brauchen zum Öffnen mindestens diese Version. Ältere Projekte öffnen sich wie bisher.

### Behoben
- Bei Vektormasken und Pfaden fehlte in der Vorschau die letzte Linie geschlossener Formen.
- Die Abläufe auf GitHub für Test und Release sind wieder die von PixelFlop.

## [0.2.4] – 2026-12-24

### Neu
- **3D-Zeichnen:** Der Startbildschirm fragt, ob du ein Bild bearbeiten oder ein 3D-Teil zeichnen möchtest. Oben links lässt sich jederzeit wechseln.
  - Skizzen auf Ebenen und Flächen zeichnen, mit Maßen und Bedingungen festlegen und extrudieren, drehen, führen oder verbinden.
  - Grundkörper, Bohrungen, Gewinde, Verrunden, Fase, Aushöhlen, Formschräge, Kombinieren, Teilen und Muster.
  - Zeitleiste mit allen Schritten und Parameter mit Formeln: Eine geänderte Zahl baut das Teil neu auf.
  - Messen, Schnitt, Überschneidungen und eine Druckprüfung für Bauraum, Überhänge, Wandstärke und Gewicht.
  - Speichern als STL, 3MF, OBJ und PLY, Lesen von STL, 3MF, OBJ, SVG und DXF, eigenes Format `.pixelflop3d`.
  - Die Zeitleiste spielt den Aufbau auf Knopfdruck wie einen Film ab, von der ersten Skizze bis zum letzten Schritt.
  - Farbige Werkzeugsymbole und schwebende, einklappbare Boxen für Browser, Eigenschaften und Parameter über der Zeichenfläche.
  - Bilder als Relief oder Vorlage in den 3D-Bereich, Ansichten zurück in die Bildbearbeitung.
  - Assistent, MCP-Server, Skripte und Kommandozeile können Teile bauen, prüfen und umwandeln.
- **MCP über das Netzwerk:** Eine KI auf einem anderen Rechner oder in einer virtuellen Maschine kann im offenen Fenster mitarbeiten. Einschalten unter Einstellungen › KI, mit wählbarem Port, eigenem Schlüssel und Nachfrage vor Dateizugriffen.
- **Text auf Pfad und in Formen:** Mit dem Textwerkzeug auf einen Pfad klicken oder den Befehl im Menü „Text“ wählen.
- **Zeichen und Absatz:** Grundlinie, Breite, Höhe, hoch- und tiefgestellt, Unterschneidung, OpenType-Merkmale, Einzüge und Abstände je Absatz.
- **Formate:** Zeichen- und Absatzformate anlegen und anpassen, alle Texte mit dem Format folgen.
- **Glyphen**, **Suchen und Ersetzen** über alle Textebenen und **Rechtschreibprüfung** mit Hunspell-Wörterbüchern.
- **Fehlende Schriften** meldet PixelFlop beim Öffnen und ersetzt sie auf Wunsch.
- **Formen:** Paneel mit 36 fertigen Formen, eigene Formen sichern, Auswahl in Form umwandeln.
- Punkttext in Absatztext umwandeln und zurück, Ebenen als CSS oder SVG kopieren.

### Behoben
- MCP-Aufrufe liefen nicht weiter, solange das Fenster ausgeblendet oder verdeckt war.
- Automatischer Testlauf auf GitHub: Unter Windows scheiterte die Prüfung der Übersetzungen an anderen Zeilenenden.
- Release-Ablauf: Windows- und Linux-Pakete hängen am Release, auch wenn GitHub noch keinen freien Mac hat. Das DMG kommt dann nach.

## [0.2.3] – 2026-12-24

### Neu
- **Assistent:** Ein Sprachmodell bearbeitet das offene Bild mit denselben Werkzeugen wie du, jeder Schritt lässt sich rückgängig machen. Zur Wahl stehen Claude, Gemini, ChatGPT, OpenRouter, lokale Modelle über Ollama oder LM Studio und eigene Server. Vor dem Öffnen, Speichern und Schließen von Dateien fragt das Programm nach.
- **Kommandozeile im Programm:** Im Assistenten laufen Befehle mit vorangestelltem `/` sofort und ohne Modell. Der Befehl `pixelflop` lässt sich aus den Einstellungen für das Terminal einrichten.
- **MCP im offenen Fenster:** Andere Programme können über den MCP-Server auf Wunsch im geöffneten Bild mitarbeiten.
- **Skripte:** eigene Abläufe schreiben, sichern und ausführen, im Programm und mit `pixelflop run`.
- **Bild erzeugen:** Bilder aus einer Beschreibung, Auswahl füllen und Bild ändern über den verbundenen Dienst.
- **Anzeige „Einfach“ und „Experte“:** „Einfach“ zeigt nur die wichtigsten Werkzeuge, Menüs und Paneele. Umschalten in den Einstellungen oder unter Ansicht.
- **RAW-Entwicklung:** Kameradateien und DNG öffnen und mit Weißabgleich, Licht, Klarheit, Schärfe, Rauschen und Objektivwerten entwickeln. Der Dialog geht auch bei normalen Ebenen.
- **Auswahl:** Himmel, Fokusbereich, Haare und Fransen verfeinern. „Motiv auswählen“ trifft feine Kanten besser.
- **Verformen:** inhaltsbasiert skalieren, Formgitter, perspektivisch verkrümmen und Fluchtpunkt. Stempel und Reparaturpinsel können der Fläche aus „Fluchtpunkt“ folgen.
- **Mehrere Aufnahmen:** Ebenen automatisch ausrichten und überblenden, Panorama aus Bildern, HDR aus einer Belichtungsreihe.
- **Korrekturpinsel:** malt eine Korrektur als Einstellungsebene ins Bild, die Werte bleiben änderbar.
- **Filtergalerie:** mehrere Filter stapeln, umsortieren und gemeinsam in der Vorschau sehen.
- **Bild- und Kanalberechnungen:** Ebenen, Kanäle und andere geöffnete Bilder miteinander verrechnen.
- **Weitwinkelkorrektur**, dazu bei der Objektivkorrektur Farbsäume, Mittelpunkt der Vignette, Perspektive und Drehung.
- **Scans:** mehrere Fotos auf einem Scan einzeln freistellen und gerade ausrichten.

## [0.2.2] – 2026-12-24

### Neu
- **Sprachen:** Französisch und Spanisch, wählbar unter Einstellungen und Ansicht › Sprache. Die Übersetzungen liegen als JSON-Dateien in `crates/pixelflop/i18n`.
- **Design:** eigene Farben für Akzent, Oberfläche, Schrift und die Fläche um das Bild, dazu Kontrast, Schriftart, Schriftgröße, Ecken, Abstände und Trennlinien. Eigene Designs lassen sich unter einem Namen sichern. Hell und dunkel können dem System folgen.
- **Filter:** 72 weitere, zusammen 121, etwa Kunst-, Mal-, Zeichen- und Strukturierungsfilter.
- **Verflüssigen:** Werkzeug zum Schieben, Drehen, Zusammenziehen und Aufblasen.
- **Symmetrie beim Malen:** senkrecht, waagerecht, beide Achsen, radial und Mandala.
- **Ebenen:** Ebenenkompositionen, Maske aus Transparenz, Kanten säubern, leere und ausgeblendete Ebenen löschen, Reihenfolge umkehren, ein- und ausblenden, einzelne Ebene als PNG.
- **Auswahl:** Motiv auswählen, Vergrößern, Ähnliches, aus Helligkeit, Auswahl transformieren, Ebenen nach Art oder Verknüpfung auswählen.
- **Bearbeiten:** an Originalposition, in und außerhalb der Auswahl einfügen, letzten Schritt verblassen, erneut transformieren.
- **Bild und Datei:** Gleiche Farbe, Kanäle in Bilder aufteilen, Alles einblenden, zurück zur letzten Version, Kopie speichern, andere schließen.
- **Text:** eigenes Menü mit Groß- und Kleinschreibung, Blindtext, Umwandlung in Form und Arbeitspfad.
- **Ansicht:** Hilfslinienlayout, Hilfslinien aus Ebene, Ebene einpassen, Druckgröße, Wechsel zwischen Bildern.
- **Protokoll:** Schnappschüsse, die auch bleiben, wenn das Protokoll ältere Schritte vergisst.

### Geändert
- Die Einstellungen sind in „Allgemein“ und „Design“ aufgeteilt.
- Selten gebrauchte Befehle im Menü „Ebene“ stehen in Untermenüs, damit es auf kleine Bildschirme passt.

### Behoben
- Automatischer Testlauf auf GitHub: Die Aufgaben für macOS bekamen dort oft keinen Rechner und galten dann als gescheitert. Sie laufen jetzt nur noch auf Wunsch über einen eigenen Ablauf. Windows und Linux laufen weiter bei jeder Änderung.
- Automatischer Testlauf unter Linux: Das Testprogramm der Oberfläche stürzte ab, während mehrere Tests gleichzeitig liefen. Die Tests laufen nun nacheinander und auf Ubuntu 24.04 statt 26.04. Ein Fehlschlag nennt seinen Grund direkt am Lauf.
- Ein Test zur Wiederherstellung nach einem Absturz konnte je nach Reihenfolge scheitern.

## [0.2.1] – 2026-12-24

### Neu
- **Farbe:** Lab, Graustufen, Duplex, Mehrkanal, 32 Bit je Kanal und Volltonfarben.
- **Werkzeuge:** Objektauswahl, Zeichenflächen, Slices, perspektivisches Freistellen, Ausbessern, inhaltsbasiertes Verschieben, Mischpinsel, Hintergrund-Radiergummi, Musterstempel, Notiz und Zählung.
- **Pinsel:** Struktur, dualer Pinsel, Farbeinstellungen, nasse Kanten und eigene Pinselspitzen.
- **Ebenen und Vektoren:** Vektormasken, Verknüpfen, Verkrümmen, Formen miteinander verrechnen, mehrere gespeicherte Pfade.
- **Text:** mehrere Formate je Textebene, Schrift von rechts nach links.
- **Formate:** OpenRaster, XCF und Krita lesen und schreiben, PDN lesen, PSB und TIFF mit Ebenen schreiben, PDF ausgeben.
- **Automatisierung:** Pinselstriche in Aktionen, Kommandozeile, MCP-Server und Drucken mit Vorschau.
- **Grafikkarte:** Die Ebenen werden für die Anzeige auf der Grafikkarte zusammengerechnet, abschaltbar in den Einstellungen. Ohne geeignete Grafikkarte rechnet der Prozessor.

### Geändert
- „Lite Dark“ verwendet dieselben Grautöne wie „Dark“.
- Sind mehrere Ebenen markiert, heißt der Menüpunkt „Ebenen zusammenführen“, bei einer Gruppe „Gruppe zusammenführen“. „Nach unten zusammenführen“ steht nur noch da, wenn das auch geschieht.

### Behoben
- Der automatische Testlauf auf GitHub wartet auf langsamen Rechnern länger. Das behob die Fehlschläge noch nicht, siehe 0.2.2.
- Umrechnungen in sehr große Farbräume wie ProPhoto RGB waren ungenau.

## [0.2.0] – 2026-12-24

### Neu
- **16 Bit je Kanal:** Umschalten unter Bild › Modus. Ebenen, Korrekturen, Filter, Pinsel und Dateien rechnen durchgehend mit 16 Bit.
- **CMYK:** echte CMYK-Dokumente mit eigenem Schwarzkanal, Druckauszüge im Paneel „Kanäle“ und CMYK-Felder im Farbwähler. Reines Schwarz wird nur mit Schwarz gedruckt.
- **Farbprofile (ICC):** eingebettete Profile lesen und schreiben, Profil zuweisen, in ein Profil umwandeln, installierte Profile verwenden und eigene aus einer Datei laden.
- **Farbproof:** Druckbild am Bildschirm simulieren und Farben markieren, die das Zielprofil nicht erreicht (Ansicht-Menü).
- **Aktionen:** Arbeitsschritte aufzeichnen, einzeln abschalten, abspielen und als Datei weitergeben. Drei Aktionen liegen bei.
- **Stapelverarbeitung:** eine Aktion auf alle Bilder eines Ordners anwenden. Originale und vorhandene Dateien bleiben unverändert.
- PSD, TIFF und PNG mit 16 Bit, PSD, TIFF und JPEG in CMYK, jeweils mit Farbprofil.
- „Neues Bild“ fragt Farbmodus, Bittiefe und Profil ab, der Export bietet 16 Bit, Umwandlung in sRGB und Einbetten des Profils.
- Die Statusleiste zeigt Farbmodus, Bittiefe und Profil.
- Theme „Lite Dark“: die ruhige, flache Gestaltung von „Lite“ in dunklen Grautönen.

### Geändert
- Theme „Dark“ ist deutlich grauer statt fast schwarz.
- Themes stehen im Menü nur noch mit ihrem Namen, ohne den Vorsatz „Theme“.
- Projekte mit 16 Bit, CMYK oder eigenem Farbprofil lassen sich erst ab 0.2.0 öffnen. Alle anderen Projekte bleiben auch für 0.1.0 lesbar.

### Behoben
- macOS: Im Dock erscheint das PixelFlop-Symbol statt eines fremden Standardsymbols.
- Farbwähler: Die Farbtonleiste zeigt wieder alle Farbtöne. In 0.1.0 war sie durchgehend rot.

## [0.1.0] – 2026-12-24

Erste Version als eigenständiges Desktop-Programm in Rust. Der vollständige Umfang steht in [docs/FUNKTIONSUMFANG.md](docs/FUNKTIONSUMFANG.md).

### Neu
- Bildkern mit Ebenen, Gruppen, Masken, Mischmodi, Ebenenstilen, Einstellungsebenen, Smartobjekten, Text und Formen.
- Werkzeuge, Menüs und Tastenkürzel in vertrauter Anordnung, Oberfläche auf Deutsch und Englisch.
- Themes „Dark“, „Light“, „Lite“ und „Modern“.
- Eigenes Projektformat `.pixelflop`, das alle Ebenen bearbeitbar speichert.
- Öffnen und Speichern von PSD sowie Export in gängige Bildformate.
- Update-Hinweis bei neuen GitHub-Releases mit Installation und Neustart aus der App.
- Installationspakete für macOS (`.dmg`), Windows (`.exe`) und Linux (AppImage, `.deb`), gebaut über GitHub Actions.
