//! Main-thread AppKit application menus. The menu outlives windows, just like
//! the link and tray; reopening replaces only its repaint callback. The
//! traffic lights are placed by fastframe-titlebar. The Messages theme's
//! translucent sidebar is AppKit's own sidebar material, behind the window.

use std::cell::RefCell;
use std::sync::{Arc, LazyLock, Mutex};

use objc2_app_kit::{NSApplication, NSText};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem as Native, Submenu};

use crate::backend::Waker;
use crate::model::{Action, Dialog, Page};

thread_local! {
    static MENU: RefCell<Option<Menu>> = const { RefCell::new(None) };
}
static EVENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static EDIT_EVENTS: LazyLock<Arc<Mutex<Vec<egui::Event>>>> =
    LazyLock::new(|| Arc::new(Mutex::new(Vec::new())));
// A waker, not a context: the context dies with its window, and a static would
// keep that window's atlas, galleys and loaders alive until the next one opens.
static WAKER: Mutex<Option<Waker>> = Mutex::new(None);

/// Menu edits must reach the input before egui processes focus and selection.
struct MenuInput(Arc<Mutex<Vec<egui::Event>>>);

impl egui::plugin::Plugin for MenuInput {
    fn debug_name(&self) -> &'static str {
        "zapfast-macos-menu"
    }

    fn input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        input
            .events
            .extend(self.0.lock().unwrap_or_else(|p| p.into_inner()).drain(..));
    }
}

fn item(id: &str, text: &str, shortcut: Option<&str>) -> MenuItem {
    MenuItem::with_id(
        id,
        text,
        true,
        shortcut.map(|key| key.parse().expect("menu shortcut")),
    )
}

fn build_menu() -> tray_icon::menu::Result<Menu> {
    let menu = Menu::new();
    let app = Submenu::new("Zeus", true);
    app.append_items(&[
        &item("about", "About Zeus", None),
        &Native::separator(),
        &item("settings", "Settings…", Some("Super+Comma")),
        &Native::separator(),
        &Native::services(None),
        &Native::separator(),
        &Native::hide(Some("Hide Zeus")),
        &Native::hide_others(None),
        &Native::show_all(None),
        &Native::separator(),
        &item("quit", "Quit Zeus", Some("Super+KeyQ")),
        &item("quit-completely", "Quit completely", None),
    ])?;
    let file = Submenu::new("File", true);
    file.append_items(&[
        &item("new", "New Chat…", Some("Super+KeyN")),
        &Native::separator(),
        &item("close", "Close Window", Some("Super+KeyW")),
    ])?;
    let edit = Submenu::new("Edit", true);
    // Winit's view is not an NSTextView: AppKit's copy:/undo: selectors
    // cannot edit egui text. Send the same events as its keyboard shortcuts.
    edit.append_items(&[
        &item("undo", "Undo", Some("Super+KeyZ")),
        &item("redo", "Redo", Some("Super+Shift+KeyZ")),
        &Native::separator(),
        &item("cut", "Cut", Some("Super+KeyX")),
        &item("copy", "Copy", Some("Super+KeyC")),
        &item("paste", "Paste", Some("Super+KeyV")),
        &item("select-all", "Select All", Some("Super+KeyA")),
        &Native::separator(),
        &item("search", "Find…", Some("Super+KeyF")),
    ])?;
    let view = Submenu::new("View", true);
    view.append_items(&[
        &item("sidebar", "Toggle Sidebar", Some("Super+KeyB")),
        &Native::separator(),
        &item("zoom-in", "Zoom In", Some("Super+Equal")),
        &item("zoom-out", "Zoom Out", Some("Super+Minus")),
        &item("zoom-reset", "Actual Size", Some("Super+Digit0")),
        &Native::separator(),
        &Native::fullscreen(None),
    ])?;
    let window = Submenu::new("Window", true);
    window.append_items(&[
        &Native::minimize(None),
        &Native::maximize(Some("Zoom")),
        &Native::separator(),
        &item("show-window", "Show Zeus", None),
    ])?;
    let help = Submenu::new("Help", true);
    help.append_items(&[
        &item("shortcuts", "Keyboard Shortcuts", Some("Super+Slash")),
        &item("help", "Zeus Help", None),
    ])?;
    menu.append_items(&[&app, &file, &edit, &view, &window, &help])?;
    window.set_as_windows_menu_for_nsapp();
    help.set_as_help_menu_for_nsapp();
    Ok(menu)
}

/// See [`crate::backdrop::keep_on_its_desktop`]. The window is found by its
/// title among this app's own, and each one is told once.
pub fn keep_on_its_desktop(title: &str) {
    use objc2_app_kit::NSWindowCollectionBehavior as Behavior;
    /// The window last told, by its number, so it is told once.
    static TOLD: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
    // Layout tests use headless contexts on test threads, without an NSApp.
    let Some(main) = objc2::MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(main);
    for window in app.windows().iter() {
        if window.title().to_string() != title {
            continue;
        }
        let number = window.windowNumber();
        if TOLD.swap(number, std::sync::atomic::Ordering::Relaxed) == number {
            return;
        }
        // Managed: on one Space, as a normal window is. FullScreenNone: never
        // in a full-screen Space, its own app's or another's. IgnoresCycle:
        // not a stop for Cmd+`, as before.
        window.setCollectionBehavior(
            Behavior::Managed | Behavior::FullScreenNone | Behavior::IgnoresCycle,
        );
        return;
    }
}

/// Returns a cached `NSPanel` subclass that refuses key and main status, so
/// the picture-in-picture window can be clicked and dragged without activating
/// Zeus or unhiding a main window hidden with Cmd+H.
fn pip_panel_class() -> Option<&'static objc2::runtime::AnyClass> {
    use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel};
    use objc2::sel;

    static CLASS: LazyLock<Option<&'static AnyClass>> = LazyLock::new(|| {
        if let Some(existing) = AnyClass::get(c"ZeusPipPanel") {
            return Some(existing);
        }
        let superclass = AnyClass::get(c"NSPanel")?;
        let mut builder = ClassBuilder::new(c"ZeusPipPanel", superclass)?;
        unsafe extern "C-unwind" fn refuse(_this: &AnyObject, _cmd: Sel) -> Bool {
            Bool::NO
        }
        // SAFETY: both selectors are zero-argument BOOL getters on NSPanel.
        unsafe {
            builder.add_method(
                sel!(canBecomeKeyWindow),
                refuse as unsafe extern "C-unwind" fn(&AnyObject, Sel) -> Bool,
            );
            builder.add_method(
                sel!(canBecomeMainWindow),
                refuse as unsafe extern "C-unwind" fn(&AnyObject, Sel) -> Bool,
            );
        }
        Some(builder.register())
    });
    *CLASS
}

/// See [`crate::backdrop::float_without_activating`]. The window is found by
/// its title among this app's own, and each one is configured once.
pub fn float_without_activating(title: &str) {
    use std::sync::atomic::{AtomicIsize, Ordering};

    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::NSWindowStyleMask;

    /// The window last configured, by its number, so it is configured once.
    static TOLD: AtomicIsize = AtomicIsize::new(0);
    // Layout tests use headless contexts on test threads, without an NSApp.
    let Some(main) = objc2::MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(main);
    for window in app.windows().iter() {
        if window.title().to_string() != title {
            continue;
        }
        let number = window.windowNumber();
        if number > 0 && TOLD.load(Ordering::Relaxed) == number {
            return;
        }
        if let Some(panel_class) = pip_panel_class() {
            // SAFETY: `window` is a live Objective-C NSWindow on the main thread.
            let obj: &AnyObject = unsafe { &*std::ptr::from_ref(&*window).cast() };
            let current = AnyObject::class(obj);
            // AppKit rejects `NonactivatingPanel` on plain NSWindow, so promote
            // winit's bare `WinitWindow` (no extra ivars) to `ZeusPipPanel` when
            // its instance size matches and it is not KVO-wrapped.
            if current.name() == c"WinitWindow"
                && current.instance_size() == panel_class.instance_size()
            {
                // SAFETY: `WinitWindow` is a zero-ivar NSWindow subclass with the
                // same instance size as `ZeusPipPanel` (`NSPanel` subclass), not
                // KVO-wrapped, mutated on the main thread.
                unsafe { AnyObject::set_class(obj, panel_class) };
            }
            if AnyObject::class(obj).name() == c"ZeusPipPanel" {
                window.setStyleMask(window.styleMask() | NSWindowStyleMask::NonactivatingPanel);
                // SAFETY: `window` is an `NSPanel` subclass on the main thread.
                unsafe {
                    let _: () = msg_send![&*window, setFloatingPanel: true];
                    let _: () = msg_send![&*window, setBecomesKeyOnlyIfNeeded: true];
                }
            }
        }
        // Keep the floating tile visible when the user switches apps or hides
        // Zeus with Cmd+H.
        window.setHidesOnDeactivate(false);
        window.setCanHide(false);
        if !window.isVisible() {
            // Opening with `with_active(false)` while the app is hidden skips
            // ordering the window on screen; bring it up without unhiding Zeus.
            window.orderFrontRegardless();
        }
        let number = window.windowNumber();
        if number > 0 {
            TOLD.store(number, Ordering::Relaxed);
        }
        return;
    }
}

/// Unhides the application if it was hidden (for example with Cmd+H), so a
/// subsequent `ViewportCommand::Focus` can raise the main window.
pub fn unhide() {
    let Some(main) = objc2::MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(main);
    if app.isHidden() {
        app.unhide(None);
    }
}

/// See [`crate::backdrop::round_window`]. The content view's layer gets the
/// corner radius and clips to it, which clips the Metal layer drawn in it
/// too, so this works whether or not the window was made transparent. The
/// radius is checked each frame, since the renderer may give the view a new
/// layer after the window first shows.
pub fn round_window(title: &str, radius: f32) {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    /// The window last made see-through around its corners, by its number.
    static CLEARED: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
    let Some(main) = objc2::MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(main);
    for window in app.windows().iter() {
        if window.title().to_string() != title {
            continue;
        }
        let Some(view) = window.contentView() else {
            return;
        };
        let radius = f64::from(radius);
        let mut changed = false;
        let number = window.windowNumber();
        if CLEARED.swap(number, std::sync::atomic::Ordering::Relaxed) != number {
            // The corners cut away show the desktop, not the window's grey.
            window.setOpaque(false);
            // SAFETY: NSColor's class getter and NSWindow's setter, on the
            // main thread.
            unsafe {
                let clear: *mut AnyObject = msg_send![class!(NSColor), clearColor];
                let _: () = msg_send![&*window, setBackgroundColor: clear];
            }
            changed = true;
        }
        view.setWantsLayer(true);
        // SAFETY: a layer-backed view's CALayer, read and set on the main
        // thread; cornerRadius is a CGFloat and masksToBounds a BOOL.
        unsafe {
            let layer: *mut AnyObject = msg_send![&*view, layer];
            if let Some(layer) = layer.as_ref() {
                let current: f64 = msg_send![layer, cornerRadius];
                if (current - radius).abs() > f64::EPSILON {
                    let _: () = msg_send![layer, setCornerRadius: radius];
                    let _: () = msg_send![layer, setMasksToBounds: true];
                    changed = true;
                }
            }
        }
        if changed {
            // The shadow follows the window's new outline.
            window.invalidateShadow();
        }
        return;
    }
}

pub fn attach(ctx: &egui::Context, waker: &Waker) {
    ctx.add_plugin(MenuInput(Arc::clone(&EDIT_EVENTS)));
    // Layout tests use headless contexts on test threads, without an NSApp.
    if objc2::MainThreadMarker::new().is_none() {
        return;
    }
    *WAKER.lock().unwrap_or_else(|p| p.into_inner()) = Some(waker.clone());
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        // The tray's menu shares muda's one handler; its ids are its own.
        if fastframe_tray::claim_menu_event(&event.id.0) {
            return;
        }
        if native_edit(&event.id.0) {
            return;
        }
        if let Some(edit) = edit_event(&event.id.0) {
            EDIT_EVENTS
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(edit);
        } else {
            EVENTS
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(event.id.0);
        }
        if let Some(waker) = &*WAKER.lock().unwrap_or_else(|p| p.into_inner()) {
            waker.wake();
        }
    }));
    MENU.with_borrow_mut(|menu| {
        if menu.is_none() {
            match build_menu() {
                Ok(created) => *menu = Some(created),
                Err(error) => log::warn!("could not create the application menu: {error}"),
            }
        }
        if let Some(menu) = menu {
            menu.init_for_nsapp();
        }
    });
    // Demo windows have no tray to activate the app. This also brings a newly
    // recreated window forward after a menu command while running headless.
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
}

/// A native file dialog runs a modal loop, so its text fields must receive
/// editing commands immediately instead of leaving them queued for egui.
fn native_edit(id: &str) -> bool {
    use objc2::sel;
    let selector = match id {
        "copy" => sel!(copy:),
        "cut" => sel!(cut:),
        "paste" => sel!(paste:),
        "undo" => sel!(undo:),
        "redo" => sel!(redo:),
        "select-all" => sel!(selectAll:),
        _ => return false,
    };
    let Some(main) = objc2::MainThreadMarker::new() else {
        return false;
    };
    let app = NSApplication::sharedApplication(main);
    let Some(responder) = app.keyWindow().and_then(|window| window.firstResponder()) else {
        return false;
    };
    // Only native text editors (including a file dialog's field editor) can
    // handle these selectors. GL views and AccessKit's dynamically subclassed
    // WinitView must use egui, regardless of their Objective-C class name.
    if responder.downcast_ref::<NSText>().is_none() {
        return false;
    }
    // SAFETY: standard AppKit editing selectors; nil target walks the native
    // responder chain, and these actions accept a nil sender.
    unsafe { app.sendAction_to_from(selector, None, None) }
}

fn edit_event(id: &str) -> Option<egui::Event> {
    match id {
        "copy" => return Some(egui::Event::Copy),
        "cut" => return Some(egui::Event::Cut),
        "paste" => {
            return Some(egui::Event::Paste(
                arboard::Clipboard::new()
                    .ok()
                    .and_then(|mut clipboard| clipboard.get_text().ok())
                    .unwrap_or_default(),
            ));
        }
        _ => {}
    }
    let (key, shift) = match id {
        "undo" => (egui::Key::Z, false),
        "redo" => (egui::Key::Z, true),
        "select-all" => (egui::Key::A, false),
        _ => return None,
    };
    Some(egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers {
            command: true,
            mac_cmd: true,
            shift,
            ..Default::default()
        },
    })
}

fn action(id: &str) -> Option<Action> {
    Some(match id {
        "about" => Action::ShowDialog(Dialog::About),
        "settings" => Action::Open(Page::Settings),
        "new" => Action::ShowDialog(Dialog::NewChat),
        "close" => Action::CloseWindow,
        "quit" => Action::Quit,
        "quit-completely" => Action::QuitCompletely,
        "search" => Action::FocusSearch,
        "sidebar" => Action::ToggleSidebar,
        "zoom-in" => Action::ZoomBy(0.1),
        "zoom-out" => Action::ZoomBy(-0.1),
        "zoom-reset" => Action::ResetZoom,
        "shortcuts" => Action::ShowDialog(Dialog::Shortcuts),
        "help" => Action::OpenUrl("https://zapfast.rocks/using-zapfast/".into()),
        "show-window" => Action::ShowWindow,
        _ => return None,
    })
}

pub fn drain(hidden: bool) -> Vec<Action> {
    if hidden {
        EDIT_EVENTS
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
    }
    let events = std::mem::take(&mut *EVENTS.lock().unwrap_or_else(|p| p.into_inner()));
    let mut actions = Vec::new();
    for id in events {
        if let Some(action) = action(&id) {
            if hidden
                && matches!(
                    action,
                    Action::ShowDialog(_) | Action::Open(_) | Action::FocusSearch
                )
            {
                actions.push(Action::ShowWindow);
            }
            actions.push(action);
        }
    }
    actions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_edits_reach_the_focused_text_field_before_the_pass() {
        let ctx = egui::Context::default();
        let events = Arc::new(Mutex::new(Vec::new()));
        ctx.add_plugin(MenuInput(Arc::clone(&events)));
        let id = egui::Id::new("menu-edit-fixture");
        let mut text = String::from("draft");
        let mut frame = |event: Option<egui::Event>| {
            events.lock().unwrap().extend(event);
            ctx.memory_mut(|memory| memory.request_focus(id));
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.add(egui::TextEdit::singleline(&mut text).id(id));
            });
            output.textures_delta.clear();
            output
        };
        let _ = frame(None);
        let _ = frame(edit_event("select-all"));
        let output = frame(edit_event("cut"));
        assert!(output.platform_output.commands.iter().any(|command| {
            matches!(command, egui::OutputCommand::CopyText(value) if value == "draft")
        }));
        let _ = frame(Some(egui::Event::Paste("replacement".into())));
        let _ = frame(edit_event("select-all"));
        let output = frame(edit_event("copy"));
        assert!(output.platform_output.commands.iter().any(|command| {
            matches!(command, egui::OutputCommand::CopyText(value) if value == "replacement")
        }));
        assert_eq!(text, "replacement");
        assert!(events.lock().unwrap().is_empty());
    }

    #[test]
    fn menu_uses_the_apps_close_quit_and_edit_paths() {
        assert!(matches!(action("close"), Some(Action::CloseWindow)));
        assert!(matches!(action("quit"), Some(Action::Quit)));
        assert!(matches!(
            action("quit-completely"),
            Some(Action::QuitCompletely)
        ));
        assert!(matches!(action("show-window"), Some(Action::ShowWindow)));
        assert!(matches!(edit_event("copy"), Some(egui::Event::Copy)));
        assert!(
            matches!(edit_event("redo"), Some(egui::Event::Key { key: egui::Key::Z, modifiers, .. }) if modifiers.command && modifiers.shift)
        );
        for shortcut in [
            "Super+KeyN",
            "Super+Comma",
            "Super+Equal",
            "Super+Digit0",
            "Super+Shift+KeyZ",
        ] {
            shortcut
                .parse::<tray_icon::menu::accelerator::Accelerator>()
                .unwrap();
        }
    }
}

thread_local! {
    /// The vibrancy behind the current window, while the theme asks for it,
    /// and whether it is drawn dark.
    static VIBRANCY: RefCell<Option<(objc2::rc::Retained<objc2_app_kit::NSVisualEffectView>, bool)>> =
        const { RefCell::new(None) };
}

/// Puts AppKit's sidebar material behind the window's content while `on`,
/// light or dark as `palette` is, or takes it away. The window is
/// transparent; whatever egui leaves translucent, the sidebar in the
/// Messages theme, shows the blurred desktop as Messages does. Cheap to call
/// every frame: it changes the view only when the palette does or the
/// window was made anew.
pub fn vibrancy(frame: &eframe::Frame, palette: &crate::theme::Palette, on: bool) {
    use objc2_app_kit::{
        NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
        NSAutoresizingMaskOptions, NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial,
        NSVisualEffectState, NSVisualEffectView, NSWindowOrderingMode,
    };
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return;
    };
    let Ok(handle) = frame.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    // SAFETY: eframe supplies a live NSView, and this runs on its main thread.
    let content = unsafe { &*handle.ns_view.as_ptr().cast::<NSView>() };
    // SAFETY: as above; the content view's parent is the window's frame view.
    let Some(frame_view) = (unsafe { content.superview() }) else {
        return;
    };
    VIBRANCY.with_borrow_mut(|slot| {
        // A closed window took its view with it.
        let current = slot.as_ref().is_some_and(|(view, _)| {
            // SAFETY: the view is ours and alive; read on the main thread.
            unsafe { view.superview() }.is_some_and(|parent| parent == frame_view)
        });
        if !current {
            *slot = None;
        }
        match (on, slot.is_some()) {
            (true, false) => {
                let view = NSVisualEffectView::initWithFrame(mtm.alloc(), frame_view.bounds());
                view.setMaterial(NSVisualEffectMaterial::Sidebar);
                view.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
                view.setState(NSVisualEffectState::FollowsWindowActiveState);
                view.setAutoresizingMask(
                    NSAutoresizingMaskOptions::ViewWidthSizable
                        | NSAutoresizingMaskOptions::ViewHeightSizable,
                );
                frame_view.addSubview_positioned_relativeTo(
                    &view,
                    NSWindowOrderingMode::Below,
                    Some(content),
                );
                // Flipped below to the palette's appearance.
                *slot = Some((view, !palette.dark));
            }
            (false, true) => {
                if let Some((view, _)) = slot.take() {
                    view.removeFromSuperview();
                }
            }
            _ => {}
        }
        // The material follows the palette rather than the system, which a
        // cached choice can lag behind for a frame.
        if let Some((view, dark)) = slot.as_mut()
            && *dark != palette.dark
        {
            // SAFETY: AppKit's constants, read on the main thread.
            let name = unsafe {
                if palette.dark {
                    NSAppearanceNameDarkAqua
                } else {
                    NSAppearanceNameAqua
                }
            };
            view.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
            *dark = palette.dark;
        }
    });
}

/// Hides or shows the window's traffic lights, for Settings > General >
/// Experimental > Frameless window (`ui::frame::traffic_lights_hidden`).
/// Cheap to call every frame: it asks AppKit only when the window or the
/// wish changes.
pub fn traffic_lights(frame: &eframe::Frame, hidden: bool) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::NSView;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    thread_local! {
        static APPLIED: std::cell::Cell<Option<(usize, bool)>> = const { std::cell::Cell::new(None) };
    }
    if objc2::MainThreadMarker::new().is_none() {
        return;
    }
    let Ok(handle) = frame.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    // SAFETY: eframe supplies a live NSView, and this runs on its main thread.
    let content = unsafe { &*handle.ns_view.as_ptr().cast::<NSView>() };
    // SAFETY: as above; a view not in a window answers null.
    let window: *mut AnyObject = unsafe { msg_send![content, window] };
    // SAFETY: a non-null window from AppKit, alive while its view is.
    let Some(window) = (unsafe { window.as_ref() }) else {
        return;
    };
    let key = (std::ptr::from_ref(window) as usize, hidden);
    if APPLIED.get() == Some(key) {
        return;
    }
    // Close, miniaturize and zoom: NSWindowButton's first three values.
    for kind in 0_usize..3 {
        // SAFETY: AppKit's getter on the main thread; null for a window
        // without that button.
        unsafe {
            let button: *mut AnyObject = msg_send![window, standardWindowButton: kind];
            if let Some(button) = button.as_ref() {
                let _: () = msg_send![button, setHidden: hidden];
            }
        }
    }
    APPLIED.set(Some(key));
}

/// Sets the application's Dock icon from an encoded image, or, with `None`,
/// gives it back to the bundle's own. Main thread only; returns whether it
/// was applied.
pub fn set_dock_icon(encoded: Option<&[u8]>) -> bool {
    use objc2::AnyThread;
    use objc2_app_kit::NSImage;
    use objc2_foundation::NSData;

    let Some(main) = objc2::MainThreadMarker::new() else {
        return false;
    };
    let app = NSApplication::sharedApplication(main);
    let Some(bytes) = encoded else {
        // SAFETY: main thread; nil restores the bundle's icon.
        unsafe { app.setApplicationIconImage(None) };
        return true;
    };
    let data = NSData::with_bytes(bytes);
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
        return false;
    };
    // SAFETY: main thread; the application retains the image.
    unsafe { app.setApplicationIconImage(Some(&image)) };
    true
}
