# Ein Release veröffentlichen

1. In `CHANGELOG.md` die neue Version eintragen, `version` in `Cargo.toml` erhöhen, `cargo check` ausführen (aktualisiert `Cargo.lock`), committen und pushen.
2. Auf GitHub ein Release mit dem Tag `v<Version>` veröffentlichen, zum Beispiel `v0.2.0`. Der Text erscheint in der App als Neuerungen.
3. Der Workflow [`release.yml`](../.github/workflows/release.yml) baut die Pakete und hängt sie an:

| Datei | Für |
|---|---|
| `PixelFlop-<v>-macos-universal.dmg` | Apple Silicon und Intel, ab macOS 11 |
| `PixelFlop-<v>-windows-x64-setup.exe` | Windows 11 |
| `PixelFlop-<v>-linux-x86_64.AppImage` | Die meisten Distributionen |
| `pixelflop_<v>_amd64.deb` | Ubuntu, Debian und Verwandte |
| `SHA256SUMS` | Prüfsummen; kommt zuletzt, erst dann meldet die App das Update |

Passen Tag und Version nicht zusammen, bricht der Workflow ab. Über „Run workflow“ entstehen Testpakete ohne Release.
Fehlen einem Release die Pakete, dort seinen Tag eintragen: Der Lauf baut diese Version und hängt sie nachträglich an.
Vorabversionen (Pre-release) bietet die App nicht als Update an.

**Das Repository muss öffentlich sein**, sonst kann die App die Releases nicht abfragen.

## Signieren (freiwillig, empfohlen)

Ohne Zertifikate warnen macOS und Windows bei der ersten Installation. Unter macOS dann: Systemeinstellungen › Datenschutz &
Sicherheit › „Dennoch öffnen“.

- **macOS:** Apple Developer Program. Als Secrets hinterlegen: `MACOS_CERTIFICATE` (die `.p12` in Base64), `MACOS_CERTIFICATE_PASSWORD`,
  `MACOS_SIGN_IDENTITY`, `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD`.
- **Windows:** Der Workflow signiert die `.exe` noch nicht. Welcher Weg passt, hängt vom Zertifikat ab.
- **Updates:** Mit `minisign -G -W` ein Schlüsselpaar erzeugen. Den geheimen Schlüssel als Secret `MINISIGN_SECRET_KEY`, den öffentlichen
  (zweite Zeile der `.pub`) als Variable `PIXELFLOP_UPDATE_PUBKEY` hinterlegen. Danach nimmt die App nur noch damit signierte Updates an.

## Von Hand bauen

```sh
packaging/macos/build.sh     # auf einem Mac
packaging/linux/build.sh     # auf x86_64-Linux
```
