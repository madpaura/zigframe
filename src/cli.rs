//! Command line entry points, also used for automated checks.
use crate::{audio, capture, media, record};
use std::path::PathBuf;
use std::time::Duration;

fn opt<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(|s| s.as_str())
}
fn has(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

/// Returns an exit code when the arguments asked for something other than the window.
pub fn run(args: &[String]) -> Option<i32> {
    let r = match args.first()?.as_str() {
        "devices" => devices(),
        "record" => record(&args[1..]),
        "--help" | "-h" | "help" => {
            println!("zipreel [project]                 open the app\nzipreel devices                   list screens, cameras, microphones and encoders\nzipreel record --seconds N [--out DIR] [--fps 30|60] [--region X,Y,W,H] [--mic] [--system] [--camera] [--cpu]");
            Ok(())
        }
        _ => return None,
    };
    Some(match r {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("zipreel: {e}");
            1
        }
    })
}

fn devices() -> media::Res<()> {
    let t = capture::targets();
    if t.system_picker {
        println!("screen: chosen in the desktop's own dialog");
    }
    for m in &t.monitors {
        println!("screen: {} {:?} gpu-output={:?}", m.name, m.area, m.output);
    }
    for w in &t.windows {
        println!("window: {} {:?}", w.title, w.area);
    }
    for c in capture::cameras() {
        println!("camera: {}", c.1);
    }
    let a = audio::devices();
    for m in a.mics {
        println!("mic: {}{}", m.name, if m.id == a.default_mic { " (default)" } else { "" });
    }
    println!("encoder: {}", media::Codec::cpu().label);
    for c in media::working_gpu_encoders() {
        println!("encoder: {} {}", c.label, c.device);
    }
    Ok(())
}

fn record(args: &[String]) -> media::Res<()> {
    let secs: f64 = opt(args, "--seconds").and_then(|s| s.parse().ok()).ok_or("--seconds is required")?;
    let t = capture::targets();
    let area = match opt(args, "--region") {
        Some(r) => {
            let v: Vec<i32> = r.split(',').filter_map(|x| x.parse().ok()).collect();
            let [x, y, w, h] = v[..] else { return Err("--region needs X,Y,W,H".into()) };
            capture::Area { x, y, w, h }
        }
        None => t.monitors.first().map(|m| m.area).unwrap_or_default(),
    };
    let codec = if has(args, "--cpu") { media::Codec::cpu() } else { media::working_gpu_encoders().into_iter().next().unwrap_or(media::Codec::cpu()) };
    let mic = has(args, "--mic").then(|| audio::Input::open(opt(args, "--mic-device").unwrap_or(""), false));
    let sys = has(args, "--system").then(|| audio::Input::open("", true));
    let cam = has(args, "--camera").then(|| capture::cameras().first().map(|c| record::Camera::open(&c.0, || {}))).flatten();
    let dir = opt(args, "--out").map(PathBuf::from).unwrap_or_else(|| record::new_dir(&std::env::temp_dir(), "Recording"));
    let setup = record::Setup { dir, area, monitors: t.monitors, fps: opt(args, "--fps").and_then(|s| s.parse().ok()).unwrap_or(60), cursor: true, codec, portal_token: None };
    let r = record::Recording::start(setup, mic.as_ref(), sys.as_ref(), cam.as_ref())?;
    println!("recording to {} with {}", r.dir.display(), r.codec.label);
    let pause = opt(args, "--pause-at").and_then(|s| s.parse::<f64>().ok());
    let mut paused = false;
    while r.clock.now() < secs && r.error.lock().unwrap().is_none() {
        std::thread::sleep(Duration::from_millis(5));
        if pause.is_some_and(|p| !paused && r.clock.now() >= p) {
            paused = true;
            r.clock.pause(true);
            std::thread::sleep(Duration::from_secs(1));
            r.clock.pause(false);
        }
    }
    let (stats, dir, err) = (r.stats.clone(), r.dir.clone(), r.error.lock().unwrap().clone());
    let m = r.stop(mic.as_ref(), sys.as_ref(), cam.as_ref(), None)?;
    for (n, i) in [("mic", &mic), ("system", &sys)] {
        if let Some(e) = i.as_ref().and_then(|i| i.error()) {
            println!("{n}: {e}");
        }
    }
    use std::sync::atomic::Ordering::Relaxed;
    let n = stats.captured.load(Relaxed);
    println!("{}", serde_json::to_string(&m).unwrap());
    println!("frames {n}, dropped {}, convert {:.2} ms/frame, folder {}", stats.dropped.load(Relaxed), stats.busy_us.load(Relaxed) as f64 / 1000.0 / n.max(1) as f64, dir.display());
    err.map_or(Ok(()), Err)
}
