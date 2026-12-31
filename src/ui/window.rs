use crate::clip::Clip;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained};
use objc2_app_kit::*;
use objc2_foundation::{NSBundle, NSPoint, NSRect, NSSize, NSString};

pub fn tr(english: &str) -> Retained<NSString> {
    let key = NSString::from_str(english);
    NSBundle::mainBundle().localizedStringForKey_value_table(&key, Some(&key), None)
}

/// Only localize the fallback for a binary item. Clipboard text is never a lookup key.
pub fn content_label(clip: &Clip, text: Option<&str>) -> Retained<NSString> {
    if let Some(text) = text {
        return NSString::from_str(text);
    }
    let kind = if clip.image().is_some() {
        tr("Image")
    } else if let Some(format) = clip.items.first().and_then(|item| item.0.first()) {
        NSString::from_str(&format.kind)
    } else {
        tr("Data")
    };
    NSString::from_str(&format!(
        "{kind} · {} {}",
        clip.byte_len().div_ceil(1024),
        tr("KB")
    ))
}

pub fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

pub fn screen(mtm: MainThreadMarker) -> NSRect {
    NSScreen::mainScreen(mtm).map_or_else(|| rect(0., 0., 800., 600.), |s| s.visibleFrame())
}

pub fn label(mtm: MainThreadMarker, title: &str, size: f64) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&tr(title), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize(size)));
    label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    label
}

pub fn symbol(name: &str) -> Option<Retained<NSImage>> {
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), None)
}

define_class!(
    // SAFETY: No instance data or custom destruction. AppKit owns event dispatch.
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    struct KeeperPanel;

    impl KeeperPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool { true }
    }
);

pub fn panel(mtm: MainThreadMarker, shadow: bool) -> Retained<NSPanel> {
    let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
    // SAFETY: NSPanel designated initializer, called on the main thread.
    let panel: Retained<KeeperPanel> = unsafe {
        msg_send![KeeperPanel::alloc(mtm), initWithContentRect: rect(0.,0.,300.,300.),
            styleMask: style, backing: NSBackingStoreType::Buffered, defer: false]
    };
    let panel = panel.into_super();
    // SAFETY: Rust owns the panel and releases it when the controller is dropped.
    unsafe { panel.setReleasedWhenClosed(false) };
    panel.setRestorable(false);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(shadow);
    panel.setHidesOnDeactivate(false);
    panel.setFloatingPanel(true);
    panel.setBecomesKeyOnlyIfNeeded(false);
    panel.setLevel(NSPopUpMenuWindowLevel);
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    panel.setAnimationBehavior(NSWindowAnimationBehavior::None);
    panel
}

pub fn background(
    window: &NSWindow,
    material: NSVisualEffectMaterial,
    radius: f64,
) -> Retained<NSVisualEffectView> {
    let view = NSVisualEffectView::initWithFrame(
        NSVisualEffectView::alloc(window.mtm()),
        rect(0., 0., 300., 300.),
    );
    view.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    view.setMaterial(material);
    view.setState(NSVisualEffectState::Active);
    view.setWantsLayer(true);
    if let Some(layer) = view.layer() {
        let layer: &objc2_quartz_core::CALayer = &layer;
        layer.setCornerRadius(radius);
        layer.setMasksToBounds(true);
    }
    window.setContentView(Some(&view));
    view
}
