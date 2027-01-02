//! Prüft, dass jeder Text der Oberfläche in allen Sprachen vorliegt.
//!
//! `PIXELFLOP_I18N=<Datei>` schreibt fehlende Texte als JSON-Liste, bevor der Test scheitert.

use pixelflop::lang::{self, Lang, loc, msg, set_lang, t};
use pixelflop_core::{adjust::Adjustment, blend::BlendMode, color, filters, io, paint, tile, warp::Bend};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Mutex;

/// Die Sprache gilt für das ganze Programm, deshalb laufen die Tests hier nacheinander.
static ONE: Mutex<()> = Mutex::new(());

type Texts = BTreeMap<String, BTreeSet<String>>;

/// Liest ein Zeichenkettenliteral ab `i` und gibt Inhalt und Ende zurück.
fn literal(s: &[char], mut i: usize) -> Option<(String, usize)> {
    while s.get(i)?.is_whitespace() {
        i += 1;
    }
    if s[i] != '"' {
        return None;
    }
    i += 1;
    let mut o = String::new();
    while s[i] != '"' {
        if s[i] == '\\' {
            i += 1;
            match s[i] {
                'n' => o.push('\n'),
                'u' => {
                    let end = (i..s.len()).find(|j| s[*j] == '}')?;
                    let hex: String = s[i + 2..end].iter().collect();
                    o.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                    i = end;
                }
                '\n' => {
                    while s[i + 1].is_whitespace() {
                        i += 1;
                    }
                }
                c => o.push(c),
            }
        } else {
            o.push(s[i]);
        }
        i += 1;
    }
    Some((o, i + 1))
}
fn scan(dir: &Path, add: &mut dyn FnMut(&str, &str)) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            scan(&p, add);
        } else if p.extension().is_some_and(|x| x == "rs") {
            let s: Vec<char> = std::fs::read_to_string(&p).unwrap().replace("\r\n", "\n").chars().collect();
            for i in 1..s.len().saturating_sub(2) {
                if s[i] != 't' || s[i + 1] != '(' || s[i - 1].is_alphanumeric() || matches!(s[i - 1], '_' | '.') {
                    continue;
                }
                let Some((a, j)) = literal(&s, i + 2) else { continue };
                if s[j] == ',' {
                    if let Some((b, _)) = literal(&s, j + 1) {
                        add(&a, &b);
                    }
                }
            }
        }
    }
}
fn texts() -> Texts {
    let mut m = Texts::new();
    let mut add = |d: &str, e: &str| _ = m.entry(e.into()).or_default().insert(d.into());
    scan(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut add);
    let both = |f: &dyn Fn() -> Vec<String>| {
        set_lang(Lang::De);
        let d = f();
        set_lang(Lang::En);
        d.into_iter().zip(f()).collect::<Vec<_>>()
    };
    use pixelflop::{cad::cmd::CadCmd, dock::Pane, more::Extra, tools::Tool};
    for (d, e) in both(&|| Pane::ALL.iter().map(|x| x.name().into()).collect()) {
        add(&d, &e);
    }
    pixelflop_core::smart::StackMode::ALL.iter().for_each(|x| add(x.name(true), x.name(false)));
    for (d, e) in both(&|| CadCmd::ALL.iter().flat_map(|x| [x.name().into(), x.tip().into()]).collect()) {
        add(&d, &e);
    }
    for (d, e) in both(&|| (0..color::Vision::ALL.len()).map(|i| Extra::Vision(i).name().into()).collect()) {
        add(&d, &e);
    }
    pixelflop_cad::frame::Profile::ALL.iter().for_each(|x| add(x.1, x.2));
    pixelflop_cad::model::MATERIALS.iter().for_each(|x| add(x.0, x.1));
    pixelflop_cad::asm::Way::ALL.iter().for_each(|x| add(x.name(true), x.name(false)));
    pixelflop_cad::skin::Grain::ALL.iter().for_each(|x| add(x.name(true), x.name(false)));
    pixelflop_cad::coats::COATS.iter().for_each(|x| add(x.de, x.en));
    pixelflop_cad::coats::Sort::ALL.iter().for_each(|x| add(x.name(true), x.name(false)));
    pixelflop_cad::furnish::Piece::ALL.iter().for_each(|x| add(x.name(true), x.name(false)));
    pixelflop_cad::furnish::Room::ALL.iter().for_each(|x| add(x.name(true), x.name(false)));
    pixelflop_cad::furnish::Stuff::ALL.iter().for_each(|x| add(x.name(true), x.name(false)));
    add(pixelflop_cad::skin::Grain::Image(0).name(true), pixelflop_cad::skin::Grain::Image(0).name(false));
    pixelflop_cad::scene::Place::ALL.iter().for_each(|x| add(x.name(true), x.name(false)));
    pixelflop_cad::trace::Env::ALL.iter().for_each(|x| add(x.name(true), x.name(false)));
    pixelflop_core::figures::all().iter().for_each(|x| add(x.de, x.en));
    pixelflop_cad::model::Kind::NAMES.iter().for_each(|x| add(x.1, x.2));
    pixelflop_cad::sheet::page::WORDS.iter().for_each(|x| add(x.0, x.1));
    pixelflop_cad::model::MATERIALS.iter().for_each(|x| add(x.0, x.1));
    pixelflop_cad::Error::all().iter().for_each(|x| add(&x.message(true), &x.message(false)));
    for (d, e) in both(&|| Tool::ALL.iter().flat_map(|x| [x.name().into(), x.tip().into()]).chain(Extra::ALL.iter().map(|x| x.name().into())).collect()) {
        add(&d, &e);
    }
    for f in filters::FILTERS {
        add(f.de, f.en);
        f.params.iter().for_each(|p| add(p.de, p.en));
    }
    filters::Group::ALL.iter().for_each(|x| add(x.name(true), x.name(false)));
    BlendMode::ALL.iter().for_each(|x| add(x.name_de(), x.name_en()));
    Adjustment::catalog().iter().for_each(|x| add(x.name(true), x.name(false)));
    color::Mode::ALL.iter().for_each(|x| add(x.title(true), x.title(false)));
    color::Intent::ALL.iter().for_each(|x| add(x.name(true), x.name(false)));
    pixelflop_core::output::Preset::builtin(true).iter().zip(pixelflop_core::output::Preset::builtin(false)).for_each(|(a, b)| add(&a.name, &b.name));
    Bend::ALL.iter().for_each(|x| add(x.name(true), x.name(false)));
    paint::presets().iter().for_each(|x| add(x.0, x.1));
    tile::patterns().iter().for_each(|x| add(x.0, x.1));
    io::Note::ALL.iter().for_each(|x| add(x.text(true), x.text(false)));
    io::NO_HEIF.iter().chain([&io::FOREIGN]).for_each(|x| add(x.0, x.1));
    io::PLACES.iter().for_each(|x| add(x.0, x.1));
    use io::Error as E;
    for e in [E::Io(std::io::Error::other("{}")), E::NewerVersion, E::Damaged("{}"), E::Unsupported("{}".into()), E::TooLarge] {
        add(&e.message(true), &e.message(false));
    }
    use pixelflop_update::Error as U;
    for e in [U::Offline("{}".into()), U::BadResponse, U::Checksum, U::Signature, U::Cancelled, U::Unsupported] {
        add(&e.message(true), &e.message(false));
    }
    m
}

#[test]
fn every_text_is_translated() {
    let _one = ONE.lock();
    let all = texts();
    assert!(all.len() > 1000);
    let count = |s: &str, p: &str| s.matches(p).count();
    let (mut missing, mut bad) = (BTreeMap::new(), vec![]);
    for l in [Lang::Fr, Lang::Es] {
        let m = lang::table(l).unwrap();
        for (en, de) in &all {
            match m.get(en) {
                None => _ = missing.insert(en.clone(), de.clone()),
                Some(v) => {
                    if v.is_empty() || count(v, "{}") != count(en, "{}") || v.ends_with('…') != en.ends_with('…') || v.starts_with(' ') != en.starts_with(' ') || v.ends_with(' ') != en.ends_with(' ') {
                        bad.push(format!("{l:?}: {en} → {v}"));
                    }
                }
            }
        }
        for k in m.keys() {
            let ok = all.contains_key(k) || match k.split_once('|') {
                Some((e, d)) => all.get(e).is_some_and(|x| x.contains(d)),
                None => false,
            };
            if !ok {
                bad.push(format!("{l:?}: {k} wird nirgends gebraucht"));
            }
        }
    }
    if let Some(f) = std::env::var_os("PIXELFLOP_I18N") {
        std::fs::write(f, serde_json::to_vec_pretty(&missing).unwrap()).unwrap();
    }
    assert!(missing.is_empty(), "{} Texte fehlen, etwa {:?}", missing.len(), missing.keys().take(5).collect::<Vec<_>>());
    assert!(bad.is_empty(), "{bad:#?}");

    // Einsetzen und Vorrang der genaueren Schlüssel.
    set_lang(Lang::Fr);
    assert_ne!(t("Datei", "File"), "File");
    assert_eq!(loc("gibt es nicht"), "gibt es nicht");
    let m = msg(io::Error::Damaged("Kopf").message(false));
    assert!(!m.contains("header") && !m.contains("{}") && !m.contains("damaged"), "{m}");
    set_lang(Lang::De);
}

/// Öffnet Menüs und Dialoge in beiden Sprachen; mit `PIXELFLOP_SHOTS=<Ordner>` entstehen Bildschirmfotos.
#[test]
fn french_and_spanish_interface() {
    use eframe::egui::{Key, vec2};
    use egui_kittest::{Harness, kittest::Queryable};
    use pixelflop::{app::App, commands::Cmd, settings::Settings, tools::Tool};
    use pixelflop_core::document::{Document, Layer};
    let _one = ONE.lock();
    pixelflop::settings::use_home(std::env::temp_dir().join(format!("pixelflop-i18n-{}", std::process::id())));
    let shot = |h: &mut Harness<'static, App>, n: String| {
        h.run_steps(6);
        if let Some(d) = std::env::var_os("PIXELFLOP_SHOTS") {
            h.render().unwrap().save(Path::new(&d).join(format!("{n}.png"))).unwrap();
        }
    };
    for l in [Lang::Fr, Lang::Es] {
        let mut h = Harness::builder().with_size(vec2(1440.0, 900.0)).wgpu().build_eframe(move |cc| App::new(&cc.egui_ctx, Settings { lang: Some(l), check_updates: false, monitor: "-".into(), ..Default::default() }));
        let mut doc = Document::new(900, 600, 72.0, Some([250, 240, 225, 255]), "Photo");
        doc.insert_above_active(Layer::text("Texte", pixelflop_core::text::TextSpec { text: "Été · Año".into(), size: 90.0, matrix: [1.0, 0.0, 0.0, 1.0, 120.0, 260.0], ..Default::default() }));
        h.state_mut().add_doc(doc, "Photo".into(), None, "Neu");
        shot(&mut h, format!("{l:?}-start"));
        for (i, (de, en)) in [("Datei", "File"), ("Bild", "Image"), ("Ebene", "Layer"), ("Auswahl", "Select"), ("Filter", "Filter"), ("Ansicht", "View")].into_iter().enumerate() {
            h.get_all_by_label(t(de, en)).next().unwrap().click();
            shot(&mut h, format!("{l:?}-menu{i}"));
            h.key_press(Key::Escape);
            h.run_steps(3);
        }
        for (c, n) in [(Cmd::New, "neu"), (Cmd::Prefs, "prefs"), (Cmd::Styles, "stil"), (Cmd::Export, "export"), (Cmd::ImageSize, "groesse"), (Cmd::Print, "druck"), (Cmd::Shortcuts, "tasten")] {
            h.state_mut().run(c);
            shot(&mut h, format!("{l:?}-{n}"));
            assert!(h.state().dialog.is_some(), "{n}");
            if n == "prefs" {
                h.get_by_label(t("Design", "Design")).click();
                shot(&mut h, format!("{l:?}-design"));
            }
            h.key_press(Key::Escape);
            h.run_steps(3);
        }
        for (i, x) in [Tool::Brush, Tool::Text, Tool::MarqueeRect, Tool::Liquify].into_iter().enumerate() {
            h.state_mut().set_tool(x);
            shot(&mut h, format!("{l:?}-werkzeug{i}"));
        }
        // Die Beispiele benennen ihre Maße in der eingestellten Sprache.
        h.state_mut().open_intro();
        shot(&mut h, format!("{l:?}-einfuehrung"));
        h.key_press(Key::Escape);
        h.run_steps(3);
        for (i, x) in pixelflop::samples::Sample::ALL.into_iter().enumerate() {
            h.state_mut().sample(x);
            assert!(h.state().toasts.is_empty(), "{l:?} {x:?}");
            if let Some(d) = h.state().m() {
                assert!(d.design.errors.iter().all(Option::is_none), "{l:?} {x:?}: {:?}", d.design.errors);
            }
            let at = pixelflop::guide::topics().iter().position(|t| t.sample == Some(x));
            h.state_mut().open_guide(at);
            shot(&mut h, format!("{l:?}-beispiel{i}"));
        }
    }
    set_lang(Lang::De);
}
