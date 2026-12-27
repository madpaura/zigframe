//! Command line entry points, also used for automated checks.
use crate::{audio, capture, export, media, project::*, record, wave};
use crate::media::Format;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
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
        "new" => new(&args[1..]),
        "export" => export(&args[1..]),
        "zoom-clicks" => zoom_clicks(&args[1..]),
        "bench-render" => bench_render(&args[1..]),
        "bench-play" => bench_play(&args[1..]),
        "follow-blurs" => (|| {
            let file = PathBuf::from(args.get(1).ok_or("usage: zigframe follow-blurs PROJECT")?);
            let mut p = Project::load(&file)?;
            for i in 0..p.overlays.len() {
                if matches!(p.overlays[i].kind, Kind::Blur { .. }) {
                    let (path, lost) = crate::track::follow(&p, p.overlays[i].id, &|_| ())?;
                    println!("{} stops{}", path.len(), lost.map_or(String::new(), |t| format!(", lost at {t:.1} s")));
                    p.overlays[i].path = path;
                }
            }
            p.save(&file)
        })(),
        "dry" => match &args[1..] {
            [i, o] => crate::sounds::dry(Path::new(i), Path::new(o)),
            _ => Err("usage: zigframe dry IN.wav OUT.wav".into()),
        },
        "captions" => captions(&args[1..]),
        "listen" => listen(&args[1..]),
        "bench-gpu" => bench_gpu(&args[1..]),
        "still" => still(&args[1..]),
        #[cfg(unix)]
        c @ ("toggle" | "pause" | "draw") => send_remote(c),
        #[cfg(windows)]
        "toggle" | "pause" | "draw" => Err("on Windows, use Ctrl+Alt+R, Ctrl+Alt+P and Ctrl+Alt+A".into()),
        #[cfg(target_os = "linux")]
        "install" => install(),
        "--version" | "-V" => {
            println!("zigframe {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "--help" | "-h" | "help" => {
            println!("zigframe [project or video]        open the app\nzigframe toggle | pause | draw     start or stop, pause, or draw on the picture in the running app (Linux and Mac; bind these to a desktop shortcut)\nzigframe install                   add Zigframe to your app menu (Linux)\nzigframe devices                   list screens, cameras, microphones and encoders\nzigframe record --seconds N [--out DIR] [--fps 30|60] [--region X,Y,W,H] [--mic] [--system] [--camera | --cameras N] [--keys] [--cpu]\nzigframe new PROJECT FILE|RECORDING...   start a project from files\nzigframe export PROJECT OUT.mp4 [--height 1080] [--fps N] [--quality 0-100] [--effort 0-2] [--max-mb N] [--format h264|hevc|av1] [--from S] [--to S] [--srt] [--cpu]\nzigframe zoom-clicks PROJECT [SCALE]     zoom in wherever the mouse was clicked\nzigframe captions PROJECT OUT.srt [--lang en] [--translate]   write down the words and save subtitles\nzigframe follow-blurs PROJECT   keep every blur on what it covers\nzigframe still PROJECT SECONDS OUT.png");
            Ok(())
        }
        _ => return None,
    };
    Some(match r {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("zigframe: {e}");
            1
        }
    })
}

/// Puts this file on the PATH and into the app menu, for this user only.
#[cfg(target_os = "linux")]
fn install() -> media::Res<()> {
    use std::os::unix::fs::PermissionsExt;
    let e = |e: std::io::Error| format!("could not install: {e}");
    let bin = dirs::executable_dir().ok_or("no home folder")?;
    let data = dirs::data_dir().ok_or("no home folder")?;
    let to = bin.join("zigframe");
    let me = std::env::current_exe().map_err(e)?;
    std::fs::create_dir_all(&bin).map_err(e)?;
    if me != to {
        // Write beside it and rename, so an open copy of the app is not disturbed.
        let tmp = bin.join(".zigframe.new");
        std::fs::copy(&me, &tmp).map_err(e)?;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).map_err(e)?;
        std::fs::rename(&tmp, &to).map_err(e)?;
    }
    let entry = include_str!("../packaging/zigframe.desktop").replace("Exec=zigframe", &format!("Exec=\"{}\"", to.display()));
    for (path, body) in [("applications/zigframe.desktop", entry.as_bytes()), ("mime/packages/zigframe.xml", include_bytes!("../packaging/zigframe-mime.xml"))] {
        let f = data.join(path);
        std::fs::create_dir_all(f.parent().unwrap()).map_err(e)?;
        std::fs::write(f, body).map_err(e)?;
    }
    let icons: [(u32, &[u8]); 8] = [(16, include_bytes!("../assets/icons/16.png")), (24, include_bytes!("../assets/icons/24.png")), (32, include_bytes!("../assets/icons/32.png")), (48, include_bytes!("../assets/icons/48.png")), (64, include_bytes!("../assets/icons/64.png")), (128, include_bytes!("../assets/icons/128.png")), (256, include_bytes!("../assets/icon.png")), (512, include_bytes!("../assets/icons/512.png"))];
    for (n, body) in icons {
        let d = data.join(format!("icons/hicolor/{n}x{n}/apps"));
        std::fs::create_dir_all(&d).map_err(e)?;
        std::fs::write(d.join("zigframe.png"), body).map_err(e)?;
    }
    // The app was called Zipreel up to 0.6. Its menu entry goes; its command leads here, for shortcuts that use it.
    for f in ["applications/zipreel.desktop", "mime/packages/zipreel.xml"] {
        let _ = std::fs::remove_file(data.join(f));
    }
    let old = bin.join("zipreel");
    if old.exists() && std::fs::remove_file(&old).is_ok() {
        let _ = std::os::unix::fs::symlink(&to, &old);
    }
    for (cmd, dir) in [("update-mime-database", "mime"), ("update-desktop-database", "applications")] {
        let _ = std::process::Command::new(cmd).arg(data.join(dir)).output();
    }
    println!("Installed. Zigframe is now in your app menu.");
    Ok(())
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
        println!("encoder: {} {} {}", c.label, c.name, c.device);
    }
    crate::card::start();
    println!("effects: {}", match crate::card::state() {
        crate::card::State::On(n) => n,
        crate::card::State::No(e) => format!("processor ({e})"),
        _ => "processor".into(),
    });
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
    let codec = if has(args, "--cpu") { media::Codec::cpu() } else { media::Codec::best(&media::working_gpu_encoders(), Format::H264).unwrap_or(media::Codec::cpu()) };
    let mic = has(args, "--mic").then(|| audio::Input::open(opt(args, "--mic-device").unwrap_or(""), false));
    let sys = has(args, "--system").then(|| audio::Input::open("", true));
    let n = opt(args, "--cameras").and_then(|n| n.parse().ok()).unwrap_or(has(args, "--camera") as usize);
    let cams: Vec<_> = capture::cameras().iter().take(n).map(|c| std::sync::Arc::new(record::Camera::open(&c.0, || {}))).collect();
    let dir = opt(args, "--out").map(PathBuf::from).unwrap_or_else(|| record::new_dir(&std::env::temp_dir(), "Recording"));
    let setup = record::Setup { dir, area, monitors: t.monitors, keys: has(args, "--keys"), fps: opt(args, "--fps").and_then(|s| s.parse().ok()).unwrap_or(60), cursor: true, codec, portal_token: None };
    let r = record::Recording::start(setup, mic.as_ref(), sys.as_ref(), &cams)?;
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
    let m = r.stop(mic.as_ref(), sys.as_ref(), &cams, None)?;
    for (n, i) in [("mic", &mic), ("system", &sys)] {
        if let Some(e) = i.as_ref().and_then(|i| i.error()) {
            println!("{n}: {e}");
        }
    }
    use std::sync::atomic::Ordering::Relaxed;
    let n = stats.captured.load(Relaxed);
    println!("{}", serde_json::to_string(&m).unwrap());
    println!("frames {n}, dropped {}, convert {:.2} ms/frame, folder {}", stats.dropped.load(Relaxed), stats.busy_us.load(Relaxed) as f64 / 1000.0 / n.max(1) as f64, dir.display());
    println!("{}", stats.report.lock().unwrap());
    err.map_or(Ok(()), Err)
}

fn new(args: &[String]) -> media::Res<()> {
    let [file, inputs @ ..] = args else { return Err("usage: zigframe new PROJECT FILE...".into()) };
    let file = std::path::absolute(file).map_err(|e| e.to_string())?;
    let mut p = Project::new(&file.file_stem().unwrap_or_default().to_string_lossy());
    for i in inputs {
        let i = std::path::absolute(i).map_err(|e| e.to_string())?;
        let id = if i.join("recording.json").exists() {
            let m = record::load_manifest(&i)?;
            let id = p.add_recording(&i, &m);
            let md = p.media.last_mut().unwrap();
            if let Some(mic) = &md.mic {
                let clean = i.join("mic.clean.wav");
                wave::denoise(mic, &clean)?;
                md.mic_clean = Some(clean);
            }
            id
        } else {
            p.import(&i, &file.with_extension("media"), &mut |_| true)?
        };
        let (len, sound) = p.media(id).map(|m| (m.duration, m.video.is_none())).unwrap_or_default();
        if sound {
            let kind = Kind::Audio { media: id, src_in: 0.0, volume: 0.35, fade_in: 0.5, fade_out: 2.0, duck: true };
            let id = p.id();
            p.overlays.push(Overlay::new(id, 0.0, len, kind));
        } else {
            p.add_clip(id, usize::MAX);
        }
    }
    p.save(&file)
}

fn export(args: &[String]) -> media::Res<()> {
    let [file, out, ..] = args else { return Err("usage: zigframe export PROJECT OUT.mp4".into()) };
    let p = Project::load(PathBuf::from(file).as_path())?;
    let num = |n: &str, d: usize| opt(args, n).and_then(|s| s.parse().ok()).unwrap_or(d);
    let format = match opt(args, "--format") {
        None | Some("h264") => Format::H264,
        Some("hevc") => Format::Hevc,
        Some("av1") => Format::Av1,
        Some(f) => return Err(format!("unknown format {f}: choose h264, hevc or av1")),
    };
    let codec = Some(()).filter(|_| !has(args, "--cpu")).and_then(|_| media::Codec::best(&media::working_gpu_encoders(), format)).unwrap_or(media::Codec::cpu_for(format));
    let part = match (opt(args, "--from"), opt(args, "--to")) {
        (None, None) => None,
        (a, b) => Some([a.and_then(|s| s.parse().ok()).unwrap_or(0.0), b.and_then(|s| s.parse().ok()).unwrap_or(p.main_len())]),
    };
    let s = export::Settings { path: out.into(), size: p.aspect.size(num("--height", 1080)), fps: num("--fps", p.fps as usize) as u32, quality: num("--quality", 80).min(100) as u8, effort: num("--effort", 1).min(2) as u8, limit: opt(args, "--max-mb").and_then(|s| s.parse().ok()), codec, part, srt: has(args, "--srt") };
    if !has(args, "--cpu") {
        crate::card::start();
    }
    let prog = std::sync::Arc::<export::Progress>::default();
    let t = export::run(&p, &s, &prog)?;
    let tried = *prog.tried.lock().unwrap();
    println!("{:.1} s of video in {t:.1} s ({:.1}x) with {}, effects on {}", s.span(&p).1, s.span(&p).1 / t, if prog.gave_up.load(Relaxed) { "CPU, after the graphics card's encoder failed" } else { &s.codec.label }, crate::gpu::get().filter(|_| tried.is_none_or(|(a, b)| a <= b * 1.03)).map_or("the processor".into(), |g| g.name.clone()));
    if let Some((a, b)) = tried {
        println!("tried both at the start: graphics card {a:.1} ms a frame, processor {b:.1} ms a frame");
    }
    Ok(())
}

fn zoom_clicks(args: &[String]) -> media::Res<()> {
    let file = PathBuf::from(args.first().ok_or("usage: zigframe zoom-clicks PROJECT [SCALE]")?);
    let mut p = Project::load(&file)?;
    let n = p.zoom_on_clicks(0..p.clips.len(), args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1.8));
    println!("{n} zooms added");
    p.save(&file)
}

/// Time to draw frames, without encoding them.
fn bench_render(args: &[String]) -> media::Res<()> {
    let p = Project::load(PathBuf::from(args.first().ok_or("project?")?).as_path())?;
    let (w, h) = p.aspect.size(args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1080));
    let mut r = crate::render::Renderer::new(true);
    let n = (p.main_len() * p.fps as f64) as usize;
    let mut v: Vec<f64> = (0..n)
        .map(|i| {
            let t = std::time::Instant::now();
            std::hint::black_box(r.frame(&p, i as f64 / p.fps as f64, w, h));
            t.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    v.sort_by(f64::total_cmp);
    println!("{n} frames at {w}x{h}: average {:.2} ms, middle {:.2} ms, slowest 1% {:.2} ms", v.iter().sum::<f64>() / n.max(1) as f64, v[n / 2], v[n * 99 / 100]);
    Ok(())
}

fn captions(args: &[String]) -> media::Res<()> {
    let [file, out, ..] = args else { return Err("usage: zigframe captions PROJECT OUT.srt [--lang en] [--translate]".into()) };
    let file = PathBuf::from(file);
    let mut p = Project::load(&file)?;
    // Music has no words worth writing down.
    let used: Vec<_> = p.clips.iter().map(|c| c.media).collect();
    for m in p.media.iter_mut().filter(|m| m.words.is_none() && (m.mic.is_some() || used.contains(&m.id))) {
        let Some(sound) = m.mic_clean.as_ref().or(m.mic.as_ref()).or(m.system.as_ref()) else { continue };
        let ask = crate::speech::Ask { sound, lang: opt(args, "--lang").unwrap_or("auto"), translate: has(args, "--translate"), model: opt(args, "--model").map(PathBuf::from) };
        m.words = Some(crate::speech::listen(&ask, &Default::default(), &|_| ())?.into());
    }
    p.captions.show = true;
    p.save(&file)?;
    let n = crate::captions::lines(&p, 74).len();
    std::fs::write(out, crate::captions::srt(&p, None)).map_err(|e| format!("cannot save the subtitles: {e}"))?;
    println!("{n} captions");
    Ok(())
}

/// How alike and how fast the graphics card and the processor draw a project.
fn bench_gpu(args: &[String]) -> media::Res<()> {
    use crate::render::Renderer;
    let [file, rest @ ..] = args else { return Err("usage: zigframe bench-gpu PROJECT [HEIGHT] [OUT]".into()) };
    let p = Project::load(Path::new(file))?;
    let h: usize = rest.first().and_then(|v| v.parse().ok()).unwrap_or(1080);
    let w = (h as f64 * p.aspect.ratio()) as usize & !1;
    let g = crate::gpu::open(crate::gpu::list().first().ok_or("no graphics card found")?)?;
    let name = g.name.clone();
    let (mut a, mut b) = (Renderer::on(None), Renderer::on(Some(g.clone())));
    let (mut worst, len) = ((99.0, 0.0), p.main_len());
    for i in 0..24 {
        let t = len * (i as f64 + 0.5) / 24.0;
        let (x, y) = (a.frame(&p, t, w, h), b.frame(&p, t, w, h));
        let near = x.likeness(&y);
        if near < worst.0 {
            worst = (near, t);
            if let Some(out) = rest.get(1) {
                for (f, n) in [(&x, "cpu"), (&y, "gpu")] {
                    let _ = image::save_buffer(format!("{out}-{n}.png"), &f.to_rgba(), f.w as u32, f.h as u32, image::ColorType::Rgba8);
                }
            }
        }
    }
    let run = |r: &mut Renderer| {
        let clock = std::time::Instant::now();
        let mut wait = std::collections::VecDeque::new();
        for i in 0..60 {
            wait.push_back(r.start(&p, i as f64 / p.fps as f64, w, h));
            if wait.len() > 2 {
                std::hint::black_box(wait.pop_front().unwrap().take());
            }
        }
        wait.into_iter().for_each(|s| drop(s.take()));
        clock.elapsed().as_secs_f64() * 1000.0 / 60.0
    };
    let (x, y) = (run(&mut a), run(&mut b));
    println!("{name}: least alike {:.1} dB at {:.2} s, {}; processor {x:.2} ms, graphics card {y:.2} ms a frame", worst.0, worst.1, if g.ok() { "no errors" } else { "FAILED" });
    Ok(())
}

/// Prints the words spoken in a 48 kHz stereo sound file.
fn listen(args: &[String]) -> media::Res<()> {
    let f = PathBuf::from(args.first().ok_or("usage: zigframe listen SOUND.wav [--lang en] [--translate] [--model FILE]")?);
    let t = std::time::Instant::now();
    // Projects keep their sound in one format; a file from elsewhere can have any.
    let own = std::env::temp_dir().join(format!("zigframe-listen-{}.wav", std::process::id()));
    media::extract_audio(&f, &own, &mut |_| true)?;
    let ask = crate::speech::Ask { sound: &own, lang: opt(args, "--lang").unwrap_or("auto"), translate: has(args, "--translate"), model: opt(args, "--model").map(PathBuf::from) };
    let r = crate::speech::listen(&ask, &Default::default(), &|_| ());
    let _ = std::fs::remove_file(&own);
    let r = r?;
    for w in &r.words {
        println!("{:7.2} {:7.2} {}", w.a, w.b, w.text);
    }
    eprintln!("{} words, language {}, {:.1} s", r.words.len(), r.lang, t.elapsed().as_secs_f64());
    Ok(())
}

fn still(args: &[String]) -> media::Res<()> {
    let [file, t, out, ..] = args else { return Err("usage: zigframe still PROJECT SECONDS OUT.png".into()) };
    let p = Project::load(PathBuf::from(file).as_path())?;
    export::still(&p, t.parse().map_err(|_| "bad time")?, p.aspect.size(1080), PathBuf::from(out).as_path())
}

#[cfg(unix)]
fn remote_path() -> PathBuf {
    dirs::runtime_dir().unwrap_or_else(std::env::temp_dir).join("zigframe.sock")
}
#[cfg(unix)]
fn send_remote(what: &str) -> media::Res<()> {
    use std::io::Write;
    std::os::unix::net::UnixStream::connect(remote_path()).and_then(|mut s| s.write_all(what.as_bytes())).map_err(|_| "Zigframe is not running".into())
}
/// Lets a desktop shortcut control the running window.
#[cfg(unix)]
pub fn serve_remote(f: impl Fn(crate::ui::Remote) + Send + 'static) {
    use std::io::Read;
    let p = remote_path();
    if std::os::unix::net::UnixStream::connect(&p).is_ok() {
        return; // another window already listens
    }
    let _ = std::fs::remove_file(&p);
    let Ok(l) = std::os::unix::net::UnixListener::bind(&p) else { return };
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let mut b = String::new();
            let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
            let _ = s.read_to_string(&mut b);
            match b.as_str() {
                "toggle" => f(crate::ui::Remote::Toggle),
                "draw" => f(crate::ui::Remote::Draw),
                "pause" => f(crate::ui::Remote::Pause),
                _ => {}
            }
        }
    });
}

/// Plays a project without a window and reports how smooth it was.
fn bench_play(args: &[String]) -> media::Res<()> {
    let p = Project::load(PathBuf::from(args.first().ok_or("project?")?).as_path())?;
    let secs: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(4.0);
    let pl = crate::player::Player::new(std::sync::Arc::new(p), egui::Context::default());
    pl.set_size((960, 540));
    pl.play(true);
    let (t0, mut n, mut worst) = (std::time::Instant::now(), 0, 0f64);
    let mut last = t0;
    while t0.elapsed().as_secs_f64() < secs {
        if pl.take_frame().is_some() {
            if n > 0 {
                worst = worst.max(last.elapsed().as_secs_f64());
            }
            n += 1;
            last = std::time::Instant::now();
        }
        std::thread::sleep(Duration::from_millis(1));
        if std::env::var_os("ZR_TRACE").is_some() && n % 15 == 0 {
            eprintln!("{:.2} {:.2}", t0.elapsed().as_secs_f64(), pl.time());
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    println!("{n} frames in {secs} s, position {:.2}, longest gap {:.0} ms", pl.time(), worst * 1000.0);
    Ok(())
}
