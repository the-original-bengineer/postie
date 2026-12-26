//! The icon in the Dock while the app runs: one for a light Mac and one for a dark one. macOS only changes icons by itself that Apple's own tools have
//! made, so the app does it here. While it is closed macOS shows the one that `tools/mac/local.sh` found right when it built the app.
use std::cell::Cell;

use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSImage};
use objc2_foundation::{NSBundle, NSString, NSUserDefaults, ns_string};

use crate::settings;

/// Each with its name in the settings, and what the person calls it.
pub const ALL: [(&str, &str); 3] = [("auto", "Same as the Mac"), ("light", "Light"), ("dark", "Dark")];

thread_local! {
    /// Whether the dark one stands there now. Nothing before the first look.
    static NOW: Cell<Option<bool>> = const { Cell::new(None) };
}

/// The look of the Dock, which is the one of the Mac, also when the person wants this app itself light or dark.
fn is_dark_mac() -> bool {
    NSUserDefaults::standardUserDefaults().stringForKey(ns_string!("AppleInterfaceStyle")).is_some_and(|style| style.to_string() == "Dark")
}

/// Shows the icon that the person wants.
pub fn show() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let dark = match &*settings::with(|settings| settings.icon.clone()) {
        "light" => false,
        "dark" => true,
        _ => is_dark_mac(),
    };
    let bundle = NSBundle::mainBundle();
    let name = |dark: bool| if dark { "Dark" } else { "Light" };
    let was = NOW.get().or_else(|| {
        // The first time the one of the bundle stands there.
        let own = bundle.objectForInfoDictionaryKey(ns_string!("PostieIcon"))?.downcast::<NSString>().ok()?.to_string();
        Some(own == name(true))
    });
    NOW.set(Some(dark));
    if was == Some(dark) {
        return;
    }
    // A trial that runs without a bundle has none.
    let Some(path) = bundle.pathForResource_ofType(Some(&NSString::from_str(&format!("Icon{}", name(dark)))), Some(ns_string!("icns"))) else { return };
    let picture = NSImage::initWithContentsOfFile(NSImage::alloc(), &path);
    // SAFETY: the picture is whole, and `None` would bring back the one of the bundle.
    unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(picture.as_deref()) };
}
