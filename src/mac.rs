//! What a Mac expects of an app besides its windows: files opened from the Finder, and helper windows without a Dock icon.
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{AnyThread, MainThreadMarker, define_class, msg_send, sel};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSApplicationDidFinishLaunchingNotification, NSApplicationWillFinishLaunchingNotification};
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager, NSNotification, NSNotificationCenter};
use std::path::PathBuf;
use std::sync::Mutex;

static FILES: Mutex<(Vec<PathBuf>, Option<egui::Context>)> = Mutex::new((vec![], None));

/// Files the user opened with Zigframe since the last call.
pub fn opened() -> Vec<PathBuf> {
    std::mem::take(&mut FILES.lock().unwrap().0)
}
/// The window to wake when files arrive.
pub fn wake(ctx: &egui::Context) {
    FILES.lock().unwrap().1 = Some(ctx.clone());
}

const fn code(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

define_class!(
    // SAFETY: NSObject asks nothing of its subclasses, and there is no Drop.
    #[unsafe(super(NSObject))]
    struct Opener;

    impl Opener {
        #[unsafe(method(open:reply:))]
        fn open(&self, e: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            let l: Option<Retained<NSAppleEventDescriptor>> = unsafe { msg_send![e, paramDescriptorForKeyword: code(b"----")] };
            let Some(l) = l else { return };
            let files = (1..=l.numberOfItems()).filter_map(|i| Some(PathBuf::from(l.descriptorAtIndex(i)?.fileURLValue()?.path()?.to_string())));
            let mut f = FILES.lock().unwrap();
            f.0.extend(files);
            if let Some(c) = &f.1 {
                c.request_repaint();
            }
        }
    }
);

/// Call before the window opens. `helper`: a small window beside the app, which gets no Dock icon of its own.
pub fn start(helper: bool) {
    let c = NSNotificationCenter::defaultCenter();
    if helper {
        let f = block2::RcBlock::new(|_: std::ptr::NonNull<NSNotification>| {
            if let Some(m) = MainThreadMarker::new() {
                let app = NSApplication::sharedApplication(m);
                app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
                app.activate();
            }
        });
        std::mem::forget(unsafe { c.addObserverForName_object_queue_usingBlock(Some(NSApplicationDidFinishLaunchingNotification), None, None, &f) });
        return;
    }
    // AppKit puts its own handler in place while it starts, so ours has to come right after that.
    let f = block2::RcBlock::new(|_: std::ptr::NonNull<NSNotification>| {
        let o: Retained<Opener> = unsafe { msg_send![Opener::alloc(), init] };
        let m = NSAppleEventManager::sharedAppleEventManager();
        let _: () = unsafe { msg_send![&*m, setEventHandler: &*o, andSelector: sel!(open:reply:), forEventClass: code(b"aevt"), andEventID: code(b"odoc")] };
        // It is needed as long as the app runs.
        std::mem::forget(o);
    });
    std::mem::forget(unsafe { c.addObserverForName_object_queue_usingBlock(Some(NSApplicationWillFinishLaunchingNotification), None, None, &f) });
}
