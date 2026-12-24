<img src="packaging/icons/128.png" width="96" alt="">

# PixelFlop

Bildbearbeitung mit Ebenen als eigenständiges Programm für macOS, Windows und Linux, geschrieben in Rust.
Menüs, Werkzeuge und Tastenkürzel liegen dort, wo man sie aus der Bildbearbeitung kennt.

![PixelFlop im Theme Dark](docs/bilder/dark.jpg)

- Ebenen, Masken, 16 Einstellungsebenen, Ebenenstile, Smartobjekte, Formen und Text
- 59 Werkzeuge und 123 Filter mit Vorschau im Bild, Anzeige „Einfach“ oder „Experte“
- RAW-Entwicklung, Panorama, HDR, Korrekturpinsel und Auswahl von Motiv, Himmel und Schärfe
- Öffnet PSD, PNG, JPEG, WebP, TIFF, SVG und mehr, speichert Projekte verlustfrei als `.pixelflop`
- RGB, CMYK, Lab und Graustufen, bis 32 Bit je Kanal, Farbprofile und Farbproof
- Aktionen aufzeichnen, abspielen und auf ganze Ordner anwenden, Skripte, Kommandozeile und MCP-Server
- Assistent mit lokalem oder Online-Modell nach Wahl (Ollama, LM Studio, OpenRouter, ChatGPT, Gemini, Claude)
- Fünf Themes: Dark, Light, Lite, Lite Dark und Modern
- Eigene Farben, Schrift und Maße für die Oberfläche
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
- [Release veröffentlichen](docs/RELEASE.md)
