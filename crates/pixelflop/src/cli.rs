//! Kommandozeile: Bilder umwandeln, Aktionen anwenden und Auskunft geben, ohne ein Fenster zu öffnen.

use crate::actions::Step;
use crate::commands::Cmd;
use crate::files::{encodes, file_name};
use crate::lang::{self, t};
use crate::remote::{Remote, Res, SaveOpts, headless};
use pixelflop_core::io::{self, flat};
use pixelflop_core::transform::Resample;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

const WORDS: [&str; 8] = ["convert", "info", "photos", "output", "actions", "run", "mcp", "help"];

/// Führt einen Befehl aus. `None` heißt: keine Kommandozeile gemeint, das Fenster soll aufgehen.
pub fn run(args: &[OsString]) -> Option<i32> {
    let first = args.first()?.to_string_lossy().into_owned();
    let wanted = match first.as_str() {
        "--version" | "-V" => "version",
        "--help" | "-h" => "help",
        // Eine Datei dieses Namens hat Vorrang.
        w if WORDS.contains(&w) && !Path::new(w).is_file() => w,
        _ => return None,
    };
    lang::set_lang(lang::Lang::system());
    let rest = &args[1..];
    let r = match wanted {
        "version" => {
            println!("PixelFlop {}", env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
        "help" => {
            println!("{}", help());
            Ok(0)
        }
        "mcp" => {
            // Ist das Fenster offen und der Zugang erlaubt, arbeitet der Client dort mit.
            if rest.iter().any(|a| a == "--headless") || !crate::bridge::pipe() {
                crate::mcp::serve();
            }
            Ok(0)
        }
        "run" => script(rest),
        "actions" => {
            for a in &headless().actions.list {
                println!("{}", a.name);
            }
            Ok(0)
        }
        "info" => info(rest),
        "photos" => photos(rest),
        "output" => output(rest),
        _ => convert(rest),
    };
    Some(r.unwrap_or_else(|e| {
        eprintln!("{e}");
        2
    }))
}

pub fn help() -> String {
    let de = "\
PixelFlop auf der Kommandozeile

  pixelflop [Dateien …]                     Dateien im Programm öffnen
  pixelflop info <Datei …> [--json]         Größe, Farben und Ebenen anzeigen
  pixelflop convert <Datei …> --to <Ziel>   Umwandeln und Aktionen anwenden
  pixelflop photos <Ordner> [Angaben]       Fotos mit Sternen, Aufnahmezeit und Serien auflisten
  pixelflop output <Datei …> [Angaben]      Kopien von Fotos mit einer Vorgabe für Web oder Druck
  pixelflop actions                         Namen der gespeicherten Aktionen
  pixelflop run <Skript> [Angaben …]        Skript ausführen (Datei oder gespeicherter Name)
  pixelflop mcp [--headless]                MCP-Server über Standardein- und -ausgabe
  pixelflop --version

Angaben für convert
  --to <Ordner oder Datei>   Bei einer einzelnen Quelle auch ein Dateiname
  --format <Endung>          Zielformat, wenn das Ziel ein Ordner ist, etwa jpg oder psd
  --action <Name oder Datei> Aktion ausführen, auch mehrfach möglich
  --size <Pixel>             Länge der längeren Seite
  --quality <1-100>          Güte für JPEG
  --depth <8|16|32>          Höchste Farbtiefe
  --srgb                     Farben nach sRGB umrechnen
  --overwrite                Vorhandene Dateien ersetzen
  --unique                   Vorhandene behalten, neue Dateien nummerieren
  --beside                   Statt --to: neben dem Original speichern

Angaben für photos
  --find <Text>              Name, Stichwort oder Kamera, auch \"iso>800\"
  --stars <0-5>              Mindestens so viele Sterne
  --deep                     Auch Unterordner
  --json                     Alle Angaben als JSON

Angaben für output
  --preset <Name>            Vorgabe; ohne Angabe die erste, falsche Namen zeigen alle
  --to <Ordner>              Ohne Angabe neben den Originalen
  --size <Pixel>             Länge der längeren Seite
  --watermark <Text>         Wasserzeichen
  --name <Muster>            Etwa {datum}_{nr}

Ordner als Quelle meinen alle Bilder darin.

3D-Modelle (pixelflop3d, step, stl, 3mf, obj) lassen sich ebenso umwandeln:
  pixelflop convert teil.pixelflop3d --to teil.stl

Formate zum Schreiben: ";
    let en = "\
PixelFlop on the command line

  pixelflop [files …]                       Open files in the app
  pixelflop info <file …> [--json]          Show size, colors and layers
  pixelflop convert <file …> --to <target>  Convert and apply actions
  pixelflop photos <folder> [options]       List photos with stars, capture time and series
  pixelflop output <file …> [options]       Copies of photos with a preset for web or print
  pixelflop actions                         Names of the saved actions
  pixelflop run <script> [values …]         Run a script (file or saved name)
  pixelflop mcp [--headless]                MCP server on standard input and output
  pixelflop --version

Options for convert
  --to <folder or file>      A file name is allowed for a single source
  --format <extension>       Target format if the target is a folder, e.g. jpg or psd
  --action <name or file>    Run an action, may be repeated
  --size <pixels>            Length of the longer side
  --quality <1-100>          JPEG quality
  --depth <8|16|32>          Highest bit depth
  --srgb                     Convert colors to sRGB
  --overwrite                Replace existing files
  --unique                   Keep existing files, number the new ones
  --beside                   Instead of --to: save next to the original

Options for photos
  --find <text>              Name, keyword or camera, also \"iso>800\"
  --stars <0-5>              At least this many stars
  --deep                     Include subfolders
  --json                     All details as JSON

Options for output
  --preset <name>            Preset; the first one if omitted, wrong names list all
  --to <folder>              Next to the originals if omitted
  --size <pixels>            Length of the longer side
  --watermark <text>         Watermark
  --name <pattern>           For example {date}_{nr}

Folders as a source mean all images in them.

3D models (pixelflop3d, step, stl, 3mf, obj) can be converted as well:
  pixelflop convert part.pixelflop3d --to part.stl

Formats for writing: ";
    format!("{}{}", t(de, en), encodes().join(", "))
}

fn script(args: &[OsString]) -> Res<i32> {
    let Some((file, rest)) = args.split_first() else { return Err(help()) };
    let p = PathBuf::from(file);
    // Ohne Pfad reicht der Name eines gespeicherten Skripts.
    let p = if p.is_file() { p } else { crate::script::list().into_iter().find(|s| *s.0 == *file.to_string_lossy()).map_or(p, |s| s.1) };
    let code = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let args = rest.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    crate::script::run_headless(&mut headless(), code, args).map(|()| 0)
}

/// Trennt Dateien von Angaben. `flags` stehen allein, alle anderen haben einen Wert.
fn split(args: &[OsString], known: &[&str], flags: &[&str]) -> Res<(Vec<PathBuf>, std::collections::HashMap<String, String>)> {
    let (mut files, mut opts) = (vec![], std::collections::HashMap::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let s = a.to_string_lossy().into_owned();
        if !s.starts_with("--") {
            files.push(PathBuf::from(a));
        } else if flags.contains(&s.as_str()) {
            opts.insert(s, String::new());
        } else if known.contains(&s.as_str()) {
            let v = it.next().ok_or_else(|| format!("{} {s}", t("Es fehlt ein Wert für", "Missing value for")))?;
            opts.insert(s, v.to_string_lossy().into_owned());
        } else {
            return Err(format!("{} {s}\n\n{}", t("Unbekannte Angabe:", "Unknown option:"), help()));
        }
    }
    Ok((files, opts))
}
fn photos(args: &[OsString]) -> Res<i32> {
    use pixelflop_core::shelf;
    let (dirs, o) = split(args, &["--find", "--stars"], &["--deep", "--json"])?;
    if dirs.is_empty() {
        return Err(help());
    }
    let f = shelf::Filter { text: o.get("--find").cloned().unwrap_or_default(), stars: o.get("--stars").and_then(|s| s.parse().ok()).unwrap_or(0), rejects: 1, ..Default::default() };
    let mut all = vec![];
    for d in dirs {
        let (v, g) = crate::photos::tools::find(&d, o.contains_key("--deep"), &f)?;
        for p in v {
            if o.contains_key("--json") {
                all.push(crate::photos::tools::about(&p));
                continue;
            }
            let m = p.marks();
            let [y, mo, d, h, mi, _] = shelf::date(p.when());
            let series = g.iter().position(|g| g.items.contains(&p.path)).map(|i| format!("  {} {}", t("Serie", "Series"), i + 1)).unwrap_or_default();
            println!("{:<5}  {y:04}-{mo:02}-{d:02} {h:02}:{mi:02}  {}{series}", "*".repeat(m.info.rating as usize), p.path.display());
        }
    }
    if o.contains_key("--json") {
        println!("{}", serde_json::to_string_pretty(&all).unwrap_or_default());
    }
    Ok(0)
}
fn output(args: &[OsString]) -> Res<i32> {
    use pixelflop_core::output::{Size, Watermark};
    let (files, o) = split(args, &["--preset", "--to", "--size", "--watermark", "--name"], &[])?;
    let files: Vec<PathBuf> = files.into_iter().flat_map(|f| if f.is_dir() { crate::actions::images(&f) } else { vec![f] }).collect();
    if files.is_empty() {
        return Err(help());
    }
    let mut p = crate::photos::tools::preset(&headless(), o.get("--preset").map(String::as_str))?;
    if let Some(s) = o.get("--size") {
        p.size = Size::Long(s.parse().ok().filter(|n| (16..=30_000).contains(n)).ok_or_else(|| format!("{} --size: {s}", t("Ungültiger Wert für", "Invalid value for")))?);
    }
    if let Some(w) = o.get("--watermark") {
        p.mark = Some(Watermark { text: w.clone(), ..p.mark.unwrap_or_default() });
    }
    let name = pixelflop_core::shelf::Pattern { text: o.get("--name").cloned().unwrap_or_else(|| "{name}".into()), ..Default::default() };
    let to = o.get("--to").map(PathBuf::from);
    let mut bad = 0;
    for (i, f) in files.iter().enumerate() {
        match crate::photos::write_one(f, &p, to.as_deref(), &name, name.start + i as u32) {
            Ok(n) => println!("{}", n.display()),
            Err(e) => {
                bad = 1;
                eprintln!("{e}");
            }
        }
    }
    Ok(bad)
}

fn info(args: &[OsString]) -> Res<i32> {
    let json = args.iter().any(|a| a == "--json");
    let files: Vec<PathBuf> = args.iter().filter(|a| *a != "--json").map(PathBuf::from).collect();
    if files.is_empty() {
        return Err(help());
    }
    let mut app = headless();
    let mut r = Remote::on(&mut app);
    let (mut code, mut all) = (0, vec![]);
    for f in &files {
        if crate::cad::tools::is_model(f) {
            match crate::cad::tools::open(r.app, f).and_then(|_| crate::cad::tools::describe(r.app, false)) {
                Ok(mut v) => {
                    r.app.cad_drop(r.app.cad.cur);
                    if json {
                        v["path"] = f.display().to_string().into();
                        for k in ["model", "unsaved_changes", "can_undo"] {
                            v.as_object_mut().map(|o| o.remove(k));
                        }
                        all.push(v);
                    } else {
                        model(f, &v);
                    }
                }
                Err(e) => {
                    eprintln!("{e}");
                    code = 1;
                }
            }
            continue;
        }
        let v = r.open(f).and_then(|(uid, notes)| {
            let mut v = r.info(uid)?;
            r.close(uid)?;
            v["path"] = f.display().to_string().into();
            v["notes"] = notes.into();
            for k in ["document", "unsaved_changes", "can_undo", "can_redo"] {
                v.as_object_mut().map(|o| o.remove(k));
            }
            Ok(v)
        });
        match v {
            Ok(v) if json => all.push(v),
            Ok(v) => {
                println!("{}: {} × {} px, {} dpi, {} {} bit, {}", f.display(), v["width"], v["height"], v["dpi"], v["mode"].as_str().unwrap_or_default(), v["depth"], v["profile"].as_str().unwrap_or_default());
                tree(&v["layers"], 1);
            }
            Err(e) => {
                eprintln!("{e}");
                code = 1;
            }
        }
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&all).unwrap_or_default());
    }
    Ok(code)
}
/// Größe, Körper und Parameter eines Modells.
fn model(f: &Path, v: &serde_json::Value) {
    let size = |v: &serde_json::Value| v.as_array().map_or("0".into(), |a| a.iter().map(ToString::to_string).collect::<Vec<_>>().join(" × "));
    println!("{}: {} mm", f.display(), size(&v["size"]));
    for b in v["bodies"].as_array().into_iter().flatten() {
        println!("  {} ({} mm, {} mm³, {} g)", b["name"].as_str().unwrap_or_default(), size(&b["size"]), b["volume"], b["grams"]);
    }
    for p in v["parameters"].as_array().into_iter().flatten() {
        println!("  {} = {}", p["name"].as_str().unwrap_or_default(), p["expression"].as_str().unwrap_or_default());
    }
}
fn tree(v: &serde_json::Value, deep: usize) {
    for l in v.as_array().into_iter().flatten() {
        let off = if l["visible"] == false { t(", ausgeblendet", ", hidden") } else { "" };
        println!("{}{} ({}, {} %{off})", "  ".repeat(deep), l["name"].as_str().unwrap_or_default(), l["type"].as_str().unwrap_or_default(), (l["opacity"].as_f64().unwrap_or(1.0) * 100.0).round());
        tree(&l["layers"], deep + 1);
    }
}

fn convert(args: &[OsString]) -> Res<i32> {
    let (mut files, mut actions): (Vec<PathBuf>, Vec<String>) = (vec![], vec![]);
    let (mut to, mut format, mut size) = (None, None, None);
    let mut o = SaveOpts { flat: flat::ExportOptions::default(), overwrite: false };
    let mut it = args.iter();
    let (mut literal, mut unique, mut beside) = (false, false, false);
    while let Some(a) = it.next() {
        let s = a.to_string_lossy();
        if literal || !s.starts_with("--") {
            files.push(a.into());
            continue;
        }
        let mut value = || it.next().ok_or_else(|| format!("{} {s}", t("Es fehlt ein Wert für", "Missing value for")));
        let number = |v: &OsString, max: u32| v.to_string_lossy().parse::<u32>().ok().filter(|v| (1..=max).contains(v)).ok_or_else(|| format!("{} {s}: {}", t("Ungültiger Wert für", "Invalid value for"), v.to_string_lossy()));
        match &*s {
            "--" => literal = true,
            "--to" => to = Some(PathBuf::from(value()?)),
            "--format" => format = Some(value()?.to_string_lossy().trim_start_matches('.').to_lowercase()),
            "--action" => actions.push(value()?.to_string_lossy().into_owned()),
            "--size" => size = Some(number(value()?, 100_000)?),
            "--quality" => o.flat.quality = number(value()?, 100)? as u8,
            "--depth" => {
                let v = value()?;
                o.flat.depth = number(v, 32).ok().filter(|d| [8, 16, 32].contains(d)).ok_or_else(|| format!("{} {s}", t("Ungültiger Wert für", "Invalid value for")))? as u8;
            }
            "--srgb" => o.flat.srgb = true,
            "--overwrite" => o.overwrite = true,
            "--unique" => unique = true,
            "--beside" => beside = true,
            _ => return Err(format!("{} {s}\n\n{}", t("Unbekannte Angabe:", "Unknown option:"), help())),
        }
    }
    let files: Vec<PathBuf> = files.into_iter().flat_map(|f| if f.is_dir() { crate::actions::images(&f) } else { vec![f] }).collect();
    // Neben dem Original steht das Ziel erst je Datei fest.
    let to = to.or(beside.then(PathBuf::new));
    let Some(to) = to.filter(|_| !files.is_empty()) else { return Err(help()) };
    if files.iter().any(|f| crate::cad::tools::is_model(f)) {
        if !files.iter().all(|f| crate::cad::tools::is_model(f)) {
            return Err(t("Bilder und 3D-Modelle bitte getrennt umwandeln.", "Please convert images and 3D models separately.").into());
        }
        return models(&files, &to, format, o.overwrite);
    }
    // Ein Ziel mit bekannter Endung, das kein Ordner ist, meint eine Datei.
    let single = files.len() == 1 && !to.is_dir() && encodes().contains(&io::extension(&to).as_str());
    let ext = match (&format, single) {
        (Some(f), _) => f.clone(),
        (None, true) => io::extension(&to),
        _ => return Err(t("Bitte mit --format ein Zielformat angeben.", "Please give a target format with --format.").into()),
    };
    if !encodes().contains(&ext.as_str()) {
        return Err(format!("{} {ext}", t("Dieses Format kann PixelFlop nicht schreiben:", "PixelFlop cannot write this format:")));
    }
    if !single && !beside {
        std::fs::create_dir_all(&to).map_err(|e| format!("{}: {e}", to.display()))?;
    }
    let mut app = headless();
    let mut r = Remote::on(&mut app);
    let mut steps: Vec<Step> = vec![];
    for a in &actions {
        steps.extend(r.action(a)?.steps());
    }
    if let Some(s) = size {
        steps.push(Step::ImageSize { w: s, h: s, dpi: 0.0, how: Resample::Lanczos, fit: true });
    }
    let mut bad = 0;
    for f in &files {
        let name = f.file_stem().unwrap_or_default().to_string_lossy();
        let dir = if beside { f.parent().map(Path::to_path_buf).unwrap_or_default() } else { to.clone() };
        let target = match (single, unique) {
            (true, _) => to.clone(),
            (_, true) => crate::actions::free_name(&dir, &name, &ext),
            _ => dir.join(format!("{name}.{ext}")),
        };
        let done = r.open(f).and_then(|(uid, mut notes)| {
            let mut steps = steps.clone();
            let dpi = r.doc(uid)?.dpi;
            for s in &mut steps {
                if let Step::ImageSize { dpi: d, .. } = s {
                    if *d == 0.0 {
                        *d = dpi;
                    }
                }
            }
            let end = r.run(uid, steps).and_then(|()| {
                let o = SaveOpts { flat: flat::ExportOptions { dpi: r.doc(uid)?.dpi, ..o.flat.clone() }, ..o };
                r.save(uid, &target, &o)
            });
            r.close(uid)?;
            notes.extend(end?);
            Ok(notes)
        });
        match done {
            Ok(notes) => {
                println!("{} → {}", file_name(f), target.display());
                notes.iter().for_each(|n| eprintln!("  {n}"));
            }
            Err(e) => {
                eprintln!("{e}");
                bad += 1;
            }
        }
    }
    Ok(i32::from(bad > 0))
}

/// Wandelt 3D-Modelle um, etwa in STL für den Druck.
fn models(files: &[PathBuf], to: &Path, format: Option<String>, overwrite: bool) -> Res<i32> {
    use crate::cad::tools;
    let known = tools::writes();
    let single = files.len() == 1 && !to.is_dir() && known.contains(&io::extension(to).as_str());
    let ext = match (format, single) {
        (Some(f), _) => f,
        (None, true) => io::extension(to),
        _ => return Err(t("Bitte mit --format ein Zielformat angeben.", "Please give a target format with --format.").into()),
    };
    if !single {
        std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    }
    let mut app = headless();
    let mut bad = 0;
    for f in files {
        let target = if single { to.to_path_buf() } else { to.join(format!("{}.{ext}", f.file_stem().unwrap_or_default().to_string_lossy())) };
        let done = if target.exists() && !overwrite {
            Err(format!("{} {}", t("Die Datei gibt es schon:", "The file already exists:"), target.display()))
        } else {
            tools::open(&mut app, f).and_then(|_| {
                if let Some(d) = app.mm().filter(|d| ext == "pdf" && d.design.model.sheets.is_empty()) {
                    crate::cad::paper::sheet_ready(d);
                }
                let b = app.m().map(|d| tools::encode(d, &ext, &[], None));
                app.cad_drop(app.cad.cur);
                b.ok_or_else(String::new)?
            })
        };
        match done.and_then(|b| io::write_atomic(&target, &b).map_err(|e| format!("{}: {}", target.display(), lang::msg(e.message(lang::de()))))) {
            Ok(()) => println!("{} → {}", file_name(f), target.display()),
            Err(e) => {
                eprintln!("{e}");
                bad += 1;
            }
        }
    }
    Ok(i32::from(bad > 0))
}

/// Befehle, die ohne weitere Angaben laufen.
pub fn commands() -> Vec<Cmd> {
    Cmd::all().into_iter().filter(|c| c.records() || matches!(c, Cmd::Undo | Cmd::Redo)).collect()
}
