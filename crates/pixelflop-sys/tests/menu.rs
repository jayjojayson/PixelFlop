//! Baut eine echte Menüleiste und drückt Tasten darauf.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType};
    use objc2_foundation::{NSPoint, NSString};
    use pixelflop_sys::{Home, Item, Keys};

    let mtm = MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    let key = |key| Some(Keys { key, command: true, shift: false, alt: false, ctrl: false });
    let one = |name: &str, k, id, on, mark| Item::Entry { name: name.into(), on, mark, key: key(k), id };
    let deep = Item::Menu { name: "Mehr".into(), on: true, items: vec![one("Tief", 'g', 5, true, true)] };
    let edit = Item::Menu { name: "Bearbeiten".into(), on: true, items: vec![one("Rückgängig", 'z', 3, true, false), Item::Line, one("Aus", 'x', 4, false, false), deep] };
    let home = Home { about: ("Über".into(), 0), prefs: ("Einstellungen".into(), 1), hide: "a".into(), others: "b".into(), all: "c".into(), quit: ("Beenden".into(), 2) };
    pixelflop_sys::set_menu(&home, &[edit]);

    let bar = app.mainMenu().unwrap();
    assert_eq!(bar.numberOfItems(), 2);
    let m = bar.itemAtIndex(1).unwrap().submenu().unwrap();
    assert_eq!((m.title().to_string().as_str(), m.numberOfItems()), ("Bearbeiten", 4));
    let (a, b) = (m.itemAtIndex(0).unwrap(), m.itemAtIndex(2).unwrap());
    assert!(a.isEnabled() && a.keyEquivalent().to_string() == "z" && !b.isEnabled());
    let press = |c: &str| {
        let c = NSString::from_str(c);
        let e = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType::KeyDown, NSPoint::new(0.0, 0.0), NSEventModifierFlags::Command, 0.0, 0, None, &c, &c, false, 0,
        );
        bar.performKeyEquivalent(&e.unwrap())
    };
    // ⌘Z bleibt dem Fenster, ⌘Q gehört dem Menü.
    assert!(!press("z") && !press("g") && pixelflop_sys::picks().is_empty());
    assert!(press("q"));
    assert_eq!(pixelflop_sys::picks(), [2]);
    // Ein Klick meldet seine Nummer.
    m.performActionForItemAtIndex(0);
    assert_eq!(pixelflop_sys::picks(), [3]);
    println!("Menüleiste in Ordnung");
}
