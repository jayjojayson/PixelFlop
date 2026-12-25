use crate::{FILES, Home, Item, Keys, PICKS, Pen, TAPPED, set_pen, wake};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, NSObject, NSObjectProtocol, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, Message, define_class, ffi, msg_send, sel};
use objc2_app_kit::{NSApplication, NSApplicationWillFinishLaunchingNotification, NSControlStateValueOff, NSControlStateValueOn, NSEvent, NSEventMask, NSEventModifierFlags, NSEventSubtype, NSEventType, NSMenu, NSMenuItem, NSScreen};
use objc2_foundation::{NSArray, NSNotification, NSNotificationCenter, NSString, NSURL, ns_string};
use std::cell::RefCell;
use std::ptr::NonNull;
use std::sync::atomic::Ordering::Relaxed;

define_class!(
    /// Nimmt gewählte Menüpunkte entgegen.
    // SAFETY: NSObject stellt keine Anforderungen an Unterklassen, eigenes Aufräumen gibt es nicht.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PixelFlopMenu"]
    struct Target;

    impl Target {
        #[unsafe(method(pick:))]
        fn pick(&self, item: &NSMenuItem) {
            if let (Ok(mut p), Ok(id)) = (PICKS.lock(), u32::try_from(item.tag())) {
                p.push(id);
            }
            wake();
        }
    }

    unsafe impl NSObjectProtocol for Target {}
);

define_class!(
    /// Leiste, die nur auf die Tasten des Menüs mit dem Programmnamen hört. Alle anderen Kürzel stehen bloß neben den
    /// Einträgen: Die Taste selbst geht an das Fenster, sonst fehlte sie in Textfeldern.
    // SAFETY: NSMenu darf abgeleitet werden, eigenes Aufräumen gibt es nicht.
    #[unsafe(super(NSMenu))]
    #[thread_kind = MainThreadOnly]
    #[name = "PixelFlopBar"]
    struct Bar;

    impl Bar {
        #[unsafe(method(performKeyEquivalent:))]
        fn key(&self, e: &NSEvent) -> bool {
            self.itemAtIndex(0).and_then(|i| i.submenu()).is_some_and(|m| m.performKeyEquivalent(e))
        }
    }
);

thread_local!(static TARGET: RefCell<Option<Retained<Target>>> = const { RefCell::new(None) });

fn target(mtm: MainThreadMarker) -> Retained<Target> {
    TARGET.with_borrow_mut(|t| {
        t.get_or_insert_with(|| {
            let new = Target::alloc(mtm).set_ivars(());
            // SAFETY: `init` von NSObject hat genau diese Form.
            unsafe { msg_send![super(new), init] }
        })
        .clone()
    })
}

extern "C-unwind" fn open_urls(_: &AnyObject, _: Sel, _: &NSApplication, urls: &NSArray<NSURL>) {
    let paths = urls.iter().filter(|u| u.isFileURL()).filter_map(|u| u.path()).map(|p| p.to_string().into());
    if let Ok(mut f) = FILES.lock() {
        f.extend(paths);
    }
    wake();
}

pub fn listen() {
    // Der Empfänger für Dateien gehört der Fensterbibliothek und kennt sie nicht. Deshalb bekommt er kurz vor dem Ende
    // des Starts die fehlende Methode dazu; danach käme die Datei des Doppelklicks zu spät.
    let ready = RcBlock::new(|_: NonNull<NSNotification>| {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let app = NSApplication::sharedApplication(mtm);
        let Some(d) = app.delegate() else { return };
        let o: &AnyObject = d.as_ref();
        let class: *const AnyClass = o.class();
        // SAFETY: Die Funktion hat die Form, die `application:openURLs:` verlangt: nichts zurück, zwei Objekte hinein.
        unsafe {
            type Open = extern "C-unwind" fn(&AnyObject, Sel, &NSApplication, &NSArray<NSURL>);
            let imp = std::mem::transmute::<Open, Imp>(open_urls);
            let _ = ffi::class_addMethod(class.cast_mut(), sel!(application:openURLs:), imp, c"v@:@@".as_ptr());
        }
        // Beim Setzen merkt sich das System, was der Empfänger kann.
        app.setDelegate(None);
        app.setDelegate(Some(&d));
    });
    // SAFETY: Ohne Warteschlange läuft der Block auf dem Faden, der die Nachricht schickt, also dem Hauptfaden.
    unsafe {
        let o = NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(Some(NSApplicationWillFinishLaunchingNotification), None, None, &ready);
        // Gilt bis zum Ende des Programms.
        std::mem::forget(o);
    }

    let pen = RcBlock::new(|e: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: Das System übergibt ein gültiges Ereignis.
        let ev = unsafe { e.as_ref() };
        let up = ev.r#type() == NSEventType::LeftMouseUp;
        if ev.r#type() == NSEventType::SmartMagnify {
            TAPPED.store(true, Relaxed);
            wake();
            return e.as_ptr();
        }
        // Neigung und Drehung gibt es nur bei Ereignissen eines Tabletts.
        let pen = (!up && ev.subtype() == NSEventSubtype::TabletPoint).then(|| {
            let t = ev.tilt();
            Pen { pressure: ev.pressure().clamp(0.0, 1.0), tilt: [t.x as f32, -t.y as f32], turn: ev.rotation().to_radians() }
        });
        set_pen(pen);
        e.as_ptr()
    });
    let mask = NSEventMask::LeftMouseDown | NSEventMask::LeftMouseDragged | NSEventMask::LeftMouseUp | NSEventMask::SmartMagnify;
    // SAFETY: Der Block gibt das Ereignis unverändert zurück.
    if let Some(m) = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &pen) } {
        std::mem::forget(m);
    }
}

fn entry(mtm: MainThreadMarker, name: &str, key: Option<Keys>, action: Sel, id: Option<u32>) -> Retained<NSMenuItem> {
    let k = key.map_or(String::new(), |k| k.key.to_string());
    // SAFETY: Die Auswahl gehört zu `Target` oder ist eine bekannte Aktion von NSApplication.
    let i = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(name), Some(action), &NSString::from_str(&k)) };
    if let Some(k) = key {
        let mut m = NSEventModifierFlags::empty();
        for (on, f) in [(k.command, NSEventModifierFlags::Command), (k.shift, NSEventModifierFlags::Shift), (k.alt, NSEventModifierFlags::Option), (k.ctrl, NSEventModifierFlags::Control)] {
            if on {
                m |= f;
            }
        }
        i.setKeyEquivalentModifierMask(m);
    }
    if let Some(id) = id {
        i.setTag(id as isize);
        let t = target(mtm);
        // SAFETY: `TARGET` hält das Ziel bis zum Ende des Programms.
        unsafe { i.setTarget(Some(&t)) };
    }
    i
}
fn menu(mtm: MainThreadMarker, name: &str, items: &[Item]) -> Retained<NSMenu> {
    let m = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(name));
    m.setAutoenablesItems(false);
    for i in items {
        match i {
            Item::Line => m.addItem(&NSMenuItem::separatorItem(mtm)),
            Item::Menu { name, on, items } => {
                let e = NSMenuItem::new(mtm);
                e.setTitle(&NSString::from_str(name));
                e.setEnabled(*on);
                e.setSubmenu(Some(&menu(mtm, name, items)));
                m.addItem(&e);
            }
            Item::Entry { name, on, mark, key, id } => {
                let e = entry(mtm, name, *key, sel!(pick:), Some(*id));
                e.setEnabled(*on);
                e.setState(if *mark { NSControlStateValueOn } else { NSControlStateValueOff });
                m.addItem(&e);
            }
        }
    }
    m
}

pub fn set_menu(home: &Home, menus: &[Item]) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: `init` von NSMenu hat genau diese Form.
    let bar: Retained<Bar> = unsafe { msg_send![super(Bar::alloc(mtm).set_ivars(())), init] };
    let add = |m: &NSMenu, title: &NSString| {
        let e = NSMenuItem::new(mtm);
        e.setTitle(title);
        e.setSubmenu(Some(m));
        bar.addItem(&e);
    };
    // Dieses Menü behält seine Tasten: ⌘Q und ⌘H gehören dem System.
    let first = NSMenu::new(mtm);
    first.setAutoenablesItems(false);
    let line = || first.addItem(&NSMenuItem::separatorItem(mtm));
    let cmd = |key, alt| Some(Keys { key, command: true, shift: false, alt, ctrl: false });
    first.addItem(&entry(mtm, &home.about.0, None, sel!(pick:), Some(home.about.1)));
    line();
    first.addItem(&entry(mtm, &home.prefs.0, cmd(',', false), sel!(pick:), Some(home.prefs.1)));
    line();
    first.addItem(&entry(mtm, &home.hide, cmd('h', false), sel!(hide:), None));
    first.addItem(&entry(mtm, &home.others, cmd('h', true), sel!(hideOtherApplications:), None));
    first.addItem(&entry(mtm, &home.all, None, sel!(unhideAllApplications:), None));
    line();
    first.addItem(&entry(mtm, &home.quit.0, cmd('q', false), sel!(pick:), Some(home.quit.1)));
    add(&first, ns_string!("PixelFlop"));
    for i in menus {
        if let Item::Menu { name, items, .. } = i {
            add(&menu(mtm, name, items), &NSString::from_str(name));
        }
    }
    app.setMainMenu(Some(&bar));
}

pub fn screen_profile() -> Option<Vec<u8>> {
    let mtm = MainThreadMarker::new()?;
    let w = NSApplication::sharedApplication(mtm).mainWindow().and_then(|w| w.screen());
    let s = w.or_else(|| NSScreen::mainScreen(mtm))?;
    Some(s.colorSpace()?.ICCProfileData()?.retain().to_vec())
}
