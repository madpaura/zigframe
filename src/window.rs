//! Opens a window. Linux and Macs draw it with OpenGL. On Windows that needs the graphics maker's driver, which a
//! virtual machine does not have, so Windows draws it with Direct3D: on the graphics card, or in software without one.
use eframe::{AppCreator, NativeOptions, Renderer};
use egui::ViewportBuilder;

pub type Res<T> = Result<T, String>;

static SOFTWARE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The processor draws the window, so it is drawn anew less often and leaves time for the recording.
pub fn software() -> bool {
    SOFTWARE.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(not(windows))]
pub fn open<'a>(name: &str, vp: ViewportBuilder, app: impl Fn() -> AppCreator<'a>) -> Res<()> {
    eframe::run_native(name, NativeOptions { viewport: vp, renderer: Renderer::Glow, ..Default::default() }, app()).map_err(|e| format!("cannot open a window: {e}"))
}

#[cfg(windows)]
pub use direct::open;

#[cfg(windows)]
mod direct {
    use super::*;
    use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use wgpu::{Adapter, Backends, DeviceType, Dx12SwapchainKind};

    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Way {
        /// Any card, or Windows' own software drawing without one. The window may be see-through.
        Direct3D,
        /// The same into a plain window.
        Plain,
        /// Software drawing into a plain window, for a card whose driver does not work.
        Software,
        OpenGl,
    }
    const WAYS: [(Way, &str); 4] = [(Way::Direct3D, "direct3d"), (Way::Plain, "plain"), (Way::Software, "software"), (Way::OpenGl, "opengl")];

    const VERSION: &str = env!("CARGO_PKG_VERSION");

    /// Holds the way that works here. While a way is tried the name has a question mark, so that when the driver
    /// takes the app down with it, the next start begins with the way after it. A new version starts afresh.
    fn note() -> Option<PathBuf> {
        Some(crate::names::config()?.join("window"))
    }
    fn write(s: &str) {
        if let Some(f) = note() {
            let _ = std::fs::create_dir_all(f.parent().unwrap());
            let _ = std::fs::write(f, format!("{VERSION} {s}"));
        }
    }
    /// The first way to try, from what the note says.
    fn first(note: &str) -> usize {
        let Some((VERSION, note)) = note.trim().split_once(' ') else { return 0 };
        let (name, crashed) = note.strip_suffix('?').map_or((note, false), |n| (n, true));
        WAYS.iter().position(|w| w.1 == name).map_or(0, |i| (i + crashed as usize) % WAYS.len())
    }

    fn pick(all: &[Adapter], on: Option<&wgpu::Surface<'_>>, way: &str, software: bool) -> Result<Adapter, String> {
        let rank = |a: &Adapter| match a.get_info().device_type {
            // A window is little work: the card that is part of the processor saves the battery.
            DeviceType::IntegratedGpu => 0,
            DeviceType::DiscreteGpu => 1,
            DeviceType::Cpu => 3,
            _ => 2,
        };
        let fits = |a: &&Adapter| on.is_none_or(|s| a.is_surface_supported(s)) && (!software || rank(a) == 3);
        let best = all.iter().filter(fits).min_by_key(|a| rank(a)).cloned().ok_or("Direct3D 12 is missing")?;
        SOFTWARE.store(rank(&best) == 3, Relaxed);
        crate::log::line(&format!("window: {way} on {}", best.get_info().name));
        Ok(best)
    }

    fn options(way: Way, vp: ViewportBuilder) -> NativeOptions {
        let mut o = NativeOptions { viewport: vp, renderer: Renderer::Wgpu, ..Default::default() };
        if way == Way::OpenGl {
            o.renderer = Renderer::Glow;
            return o;
        }
        let mut new = WgpuSetupCreateNew::without_display_handle();
        new.instance_descriptor.backends = Backends::DX12;
        new.instance_descriptor.flags = wgpu::InstanceFlags::empty();
        // Only this kind can be see-through, which the recording bar needs for its round corners.
        new.instance_descriptor.backend_options.dx12.presentation_system = if way == Way::Direct3D { Dx12SwapchainKind::DxgiFromVisual } else { Dx12SwapchainKind::DxgiFromHwnd };
        new.native_adapter_selector = Some(Arc::new(move |all, on| pick(all, on, WAYS.iter().find(|w| w.0 == way).map_or("", |w| w.1), way == Way::Software)));
        o.wgpu_options = WgpuConfiguration { wgpu_setup: WgpuSetup::CreateNew(new), ..Default::default() };
        o
    }

    /// Counts the starts in a row in which a way took the app down.
    const AGAIN: &str = "ZIGFRAME_WINDOW_AGAIN";
    /// Some driver faults end the app instead of coming back as an error. Until the window is up, such an end
    /// starts the app once more, and the note makes it take the next way.
    fn start_again(frames: Arc<AtomicU32>) {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |p| {
            before(p);
            if frames.load(Relaxed) > 3 {
                return;
            }
            let n = std::env::var(AGAIN).ok().and_then(|n| n.parse().ok()).unwrap_or(0) + 1;
            if n < WAYS.len() {
                if let Ok(me) = std::env::current_exe() {
                    let _ = std::process::Command::new(me).args(std::env::args_os().skip(1)).env(AGAIN, n.to_string()).spawn();
                }
            } else {
                rfd::MessageDialog::new().set_title("Zigframe").set_description(format!("cannot open a window.\n\n{p}")).set_level(rfd::MessageLevel::Error).show();
            }
            std::process::exit(1);
        }));
    }

    pub fn open<'a>(name: &str, vp: ViewportBuilder, app: impl Fn() -> AppCreator<'a>) -> Res<()> {
        // Set by hand when somebody has to find out what works.
        let forced = std::env::var("ZIGFRAME_WINDOW").ok().and_then(|v| WAYS.iter().position(|w| w.1 == v));
        let start = forced.unwrap_or_else(|| first(&note().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default()));
        let mut bad = vec![];
        let frames = Arc::new(AtomicU32::new(0));
        if forced.is_none() {
            start_again(frames.clone());
        }
        for i in 0..if forced.is_some() { 1 } else { WAYS.len() } {
            let (way, label) = WAYS[(start + i) % WAYS.len()];
            frames.store(0, Relaxed);
            if forced.is_none() {
                write(&format!("{label}?"));
            }
            let (make, seen) = (app(), frames.clone());
            let made: AppCreator<'a> = Box::new(move |cc| {
                // A few frames on the screen show that it works.
                cc.egui_ctx.on_end_pass("window", Arc::new(move |ctx| match seen.fetch_add(1, Relaxed) {
                    0..3 => ctx.request_repaint(),
                    3 if forced.is_none() => write(label),
                    _ => {}
                }));
                make(cc)
            });
            match eframe::run_native(name, options(way, vp.clone()), made) {
                Ok(()) => return Ok(()),
                // It was open and in use, so another window would only start from the beginning.
                Err(e) if frames.load(Relaxed) > 3 => return Err(format!("the window stopped: {e}")),
                Err(e) => bad.push(format!("{label}: {e}")),
            }
        }
        if let (None, Some(f)) = (forced, note()) {
            let _ = std::fs::remove_file(f);
        }
        Err(format!("cannot open a window.\n\n{}", bad.join("\n")))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn a_way_that_crashed_is_left_out() {
            assert_eq!(["direct3d", "direct3d?", "software?", "opengl", "opengl?", "?"].map(|n| first(&format!("{VERSION} {n}"))), [0, 1, 3, 3, 0, 0]);
            assert_eq!(["", "software", "0.1.0 opengl"].map(first), [0; 3]);
        }
    }
}
