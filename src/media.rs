//! Safe wrappers over the C media layer.
use rayon::prelude::*;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;
use std::sync::Once;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ZrInfo {
    width: c_int,
    height: c_int,
    fps: f64,
    duration: f64,
    has_audio: c_int,
    is_still: c_int,
    codec: [c_char; 32],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct ZrFrame {
    data: [*const u8; 3],
    stride: [c_int; 3],
    width: c_int,
    height: c_int,
    pts: f64,
    is_bgra: c_int,
}
#[repr(C)]
struct ZrEncOpts {
    width: c_int,
    height: c_int,
    fps: c_int,
    realtime: c_int,
    crf: c_int,
    effort: c_int,
    bitrate: i64,
    audio_bitrate: c_int,
    audio: c_int,
    codec: *const c_char,
    device: *const c_char,
}
#[repr(C)]
struct RawDec(c_void);
#[repr(C)]
struct RawEnc(c_void);

unsafe extern "C" {
    fn zr_init();
    fn zr_why(code: c_int, out: *mut c_char, n: c_int);
    fn zr_probe(path: *const c_char, info: *mut ZrInfo, err: *mut c_char, n: c_int) -> c_int;
    fn zr_dec_open(url: *const c_char, fmt: *const c_char, opts: *const c_char, threads: c_int, info: *mut ZrInfo, err: *mut c_char, n: c_int) -> *mut RawDec;
    fn zr_dec_next(d: *mut RawDec, f: *mut ZrFrame) -> c_int;
    fn zr_dec_at(d: *mut RawDec, t: f64, f: *mut ZrFrame) -> c_int;
    fn zr_dec_close(d: *mut RawDec);
    #[cfg(windows)]
    fn zr_desktop_open(output: c_int, fps: c_int, x: c_int, y: c_int, w: c_int, h: c_int, cursor: c_int, err: *mut c_char, n: c_int) -> *mut RawDec;
    #[cfg(windows)]
    fn zr_list_devices(fmt: *const c_char, out: *mut c_char, n: c_int) -> c_int;
    fn zr_enc_open(path: *const c_char, o: *const ZrEncOpts, err: *mut c_char, n: c_int) -> *mut RawEnc;
    fn zr_enc_video(e: *mut RawEnc, data: *const *const u8, stride: *const c_int, pts: i64) -> c_int;
    fn zr_enc_audio(e: *mut RawEnc, s: *const f32, frames: c_int) -> c_int;
    fn zr_enc_close(e: *mut RawEnc) -> c_int;
    fn zr_extract_audio(i: *const c_char, o: *const c_char, cb: Option<extern "C" fn(*mut c_void, f64) -> c_int>, ud: *mut c_void, err: *mut c_char, n: c_int) -> c_int;
    fn zr_bgra_to_yuv(src: *const u8, ss: c_int, rgb: c_int, dst: *const *mut u8, ds: *const c_int, w: c_int, y0: c_int, y1: c_int);
    fn zr_yuv_to_rgba(src: *const *const u8, ss: *const c_int, dst: *mut u8, ds: c_int, w: c_int, y0: c_int, y1: c_int);
}

pub type Res<T> = Result<T, String>;

fn init() {
    static O: Once = Once::new();
    O.call_once(|| unsafe { zr_init() });
}
fn cs(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap()
}
fn cpath(p: &Path) -> CString {
    // FFmpeg takes UTF-8 paths on every platform. "file:" stops names like "a:b.mp4" being read as URLs.
    cs(&format!("file:{}", p.to_string_lossy()))
}
struct ErrBuf([c_char; 256]);
impl ErrBuf {
    fn new() -> Self {
        Self([0; 256])
    }
    fn msg(&self) -> String {
        unsafe { CStr::from_ptr(self.0.as_ptr()) }.to_string_lossy().into_owned()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Info {
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub has_audio: bool,
    pub is_still: bool,
}
impl From<ZrInfo> for Info {
    fn from(i: ZrInfo) -> Self {
        Info { width: i.width as u32, height: i.height as u32, duration: i.duration, has_audio: i.has_audio != 0, is_still: i.is_still != 0 }
    }
}

pub fn probe(path: &Path) -> Res<Info> {
    init();
    let (mut i, mut e) = (ZrInfo::default(), ErrBuf::new());
    let r = unsafe { zr_probe(cpath(path).as_ptr(), &mut i, e.0.as_mut_ptr(), 256) };
    if r < 0 { Err(e.msg()) } else { Ok(i.into()) }
}

/// Planar 4:2:0 picture, BT.709 limited range. Width and height are even.
#[derive(Clone, Default)]
pub struct Yuv {
    pub w: usize,
    pub h: usize,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
}
impl Yuv {
    pub fn new(w: usize, h: usize) -> Self {
        let (w, h) = ((w & !1).max(2), (h & !1).max(2));
        Yuv { w, h, y: vec![16; w * h], u: vec![128; w * h / 4], v: vec![128; w * h / 4] }
    }
    pub fn view(&self) -> View<'_> {
        View { w: self.w, h: self.h, data: [&self.y, &self.u, &self.v], stride: [self.w, self.w / 2, self.w / 2], pts: 0.0 }
    }
    /// How alike two pictures are, in decibels: above 35 the eye sees no difference.
    pub fn likeness(&self, o: &Yuv) -> f64 {
        if (self.w, self.h) != (o.w, o.h) {
            return 0.0;
        }
        let off = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(a, b)| (*a as i64 - *b as i64).pow(2) as u64).sum::<u64>() as f64 / a.len() as f64;
        let e = off(&self.y, &o.y).max(off(&self.u, &o.u)).max(off(&self.v, &o.v));
        10.0 * (65025.0 / e.max(1e-4)).log10()
    }
    /// Convert a packed 32-bit screen image, using all cores.
    pub fn load_bgra(&mut self, src: &[u8], stride: usize, w: usize, h: usize, rgb_order: bool) {
        let (w, h) = ((w & !1).max(2), (h & !1).max(2));
        if (self.w, self.h) != (w, h) {
            *self = Yuv::new(w, h);
        }
        assert!(src.len() >= stride * (h - 1) + w * 4);
        let band = band_rows(h);
        let (sp, ds) = (src.as_ptr() as usize, [w as c_int, (w / 2) as c_int, (w / 2) as c_int]);
        self.y.par_chunks_mut(w * band).zip(self.u.par_chunks_mut(w / 2 * band / 2)).zip(self.v.par_chunks_mut(w / 2 * band / 2)).enumerate().for_each(|(i, ((y, u), v))| {
            let rows = y.len() / w;
            let dst = [y.as_mut_ptr(), u.as_mut_ptr(), v.as_mut_ptr()];
            unsafe { zr_bgra_to_yuv((sp as *const u8).add(i * band * stride), stride as c_int, rgb_order as c_int, dst.as_ptr(), ds.as_ptr(), w as c_int, 0, rows as c_int) }
        });
    }
    pub fn to_rgba(&self) -> Vec<u8> {
        let mut out = vec![0u8; self.w * self.h * 4];
        let (w, band) = (self.w, band_rows(self.h));
        out.par_chunks_mut(w * 4 * band).enumerate().for_each(|(i, o)| {
            let y0 = i * band;
            let src = [self.y[y0 * w..].as_ptr(), self.u[y0 / 2 * (w / 2)..].as_ptr(), self.v[y0 / 2 * (w / 2)..].as_ptr()];
            let ss = [w as c_int, (w / 2) as c_int, (w / 2) as c_int];
            unsafe { zr_yuv_to_rgba(src.as_ptr(), ss.as_ptr(), o.as_mut_ptr(), (w * 4) as c_int, w as c_int, 0, (o.len() / (w * 4)) as c_int) }
        });
        out
    }
}

/// Even row count per parallel band.
pub fn band_rows(h: usize) -> usize {
    let n = rayon::current_num_threads().clamp(1, 8) * 2;
    (h.div_ceil(n) + 1 & !1).max(16)
}

#[derive(Clone, Copy)]
pub struct View<'a> {
    pub w: usize,
    pub h: usize,
    pub data: [&'a [u8]; 3],
    pub stride: [usize; 3],
    pub pts: f64,
}
impl View<'_> {
    pub fn to_owned(&self) -> Yuv {
        let mut o = Yuv::new(self.w, self.h);
        let (w, h) = (o.w, o.h);
        for y in 0..h {
            o.y[y * w..][..w].copy_from_slice(&self.data[0][y * self.stride[0]..][..w]);
        }
        for (d, p) in [(&mut o.u, 1), (&mut o.v, 2)] {
            for y in 0..h / 2 {
                d[y * w / 2..][..w / 2].copy_from_slice(&self.data[p][y * self.stride[p]..][..w / 2]);
            }
        }
        o
    }
}
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Picture<'a> {
    Yuv(View<'a>),
    Bgra { w: usize, h: usize, data: &'a [u8], stride: usize },
}

pub struct Decoder(*mut RawDec);
unsafe impl Send for Decoder {}
impl Decoder {
    pub fn open(path: &Path) -> Res<(Self, Info)> {
        Self::raw(cpath(path), None, None, 0)
    }
    /// Camera or screen device, by FFmpeg input name.
    pub fn device(format: &str, url: &str, opts: &str) -> Res<(Self, Info)> {
        Self::raw(cs(url), Some(cs(format)), Some(cs(opts)), 1)
    }
    fn raw(url: CString, f: Option<CString>, o: Option<CString>, threads: c_int) -> Res<(Self, Info)> {
        init();
        let (mut i, mut e) = (ZrInfo::default(), ErrBuf::new());
        let p = |x: &Option<CString>| x.as_ref().map_or(std::ptr::null(), |s| s.as_ptr());
        let d = unsafe { zr_dec_open(url.as_ptr(), p(&f), p(&o), threads, &mut i, e.0.as_mut_ptr(), 256) };
        if d.is_null() { Err(e.msg()) } else { Ok((Decoder(d), i.into())) }
    }
    #[cfg(windows)]
    pub fn desktop(output: i32, fps: u32, r: [i32; 4], cursor: bool) -> Res<Self> {
        init();
        let mut e = ErrBuf::new();
        let d = unsafe { zr_desktop_open(output, fps as c_int, r[0], r[1], r[2], r[3], cursor as c_int, e.0.as_mut_ptr(), 256) };
        if d.is_null() { Err(e.msg()) } else { Ok(Decoder(d)) }
    }
    fn wrap<'a>(&'a self, f: ZrFrame) -> Picture<'a> {
        let (w, h) = (f.width as usize, f.height as usize);
        let s = f.stride.map(|x| x as usize);
        unsafe {
            if f.is_bgra != 0 {
                return Picture::Bgra { w, h, data: std::slice::from_raw_parts(f.data[0], s[0] * (h - 1) + w * 4), stride: s[0] };
            }
            let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
            let p = |i: usize, w: usize, h: usize| std::slice::from_raw_parts(f.data[i], s[i] * (h - 1) + w);
            Picture::Yuv(View { w, h, data: [p(0, w, h), p(1, cw, ch), p(2, cw, ch)], stride: s, pts: f.pts })
        }
    }
    pub fn next(&mut self) -> Res<Option<Picture<'_>>> {
        let mut f: ZrFrame = unsafe { std::mem::zeroed() };
        match unsafe { zr_dec_next(self.0, &mut f) } {
            1 => Ok(Some(self.wrap(f))),
            0 => Ok(None),
            r => {
                let mut e = ErrBuf::new();
                unsafe { zr_why(r, e.0.as_mut_ptr(), 256) };
                Err(format!("capture stopped ({})", e.msg()))
            }
        }
    }
    /// The frame on screen at `t` seconds. Sequential access is cheap; jumps seek.
    pub fn at(&mut self, t: f64) -> Option<View<'_>> {
        let mut f: ZrFrame = unsafe { std::mem::zeroed() };
        if unsafe { zr_dec_at(self.0, t, &mut f) } != 1 {
            return None;
        }
        match self.wrap(f) {
            Picture::Yuv(v) => Some(v),
            _ => None,
        }
    }
}
impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { zr_dec_close(self.0) }
    }
}

#[cfg(windows)]
pub fn list_devices(format: &str) -> Vec<(bool, String, String)> {
    init();
    let mut b = vec![0 as c_char; 16384];
    if unsafe { zr_list_devices(cs(format).as_ptr(), b.as_mut_ptr(), b.len() as c_int) } < 0 {
        return vec![];
    }
    let s = unsafe { CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned();
    s.lines().filter_map(|l| { let mut p = l.split('\t'); Some((p.next()? == "V", p.next()?.into(), p.next()?.into())) }).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize, Default)]
pub enum Format {
    #[default]
    H264,
    Hevc,
    Av1,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Codec {
    pub name: &'static str,
    pub device: String,
    pub label: &'static str,
}
impl Codec {
    pub fn cpu() -> Self {
        Self::cpu_for(Format::H264)
    }
    pub fn cpu_for(f: Format) -> Self {
        let (name, label) = match f {
            Format::H264 => ("libx264", "CPU (x264)"),
            Format::Hevc => ("libx265", "CPU (x265)"),
            Format::Av1 => ("libsvtav1", "CPU (SVT-AV1)"),
        };
        Codec { name, device: String::new(), label }
    }
    pub fn is_gpu(&self) -> bool {
        !self.name.starts_with("lib")
    }
    pub fn format(&self) -> Format {
        match self.name {
            n if n.contains("av1") => Format::Av1,
            n if n.contains("hevc") || n.contains("265") => Format::Hevc,
            _ => Format::H264,
        }
    }
    /// The first of `gpu` that writes this format.
    pub fn best(gpu: &[Codec], f: Format) -> Option<Codec> {
        gpu.iter().find(|c| c.format() == f).cloned()
    }
}

pub struct EncOpts<'a> {
    pub w: usize,
    pub h: usize,
    pub fps: u32,
    pub realtime: bool,
    pub crf: u32,
    pub effort: u8,
    /// Bits per second to aim for in place of a constant quality.
    pub bitrate: Option<u64>,
    pub audio: Option<u32>,
    pub codec: &'a Codec,
}
pub struct Encoder(*mut RawEnc);
unsafe impl Send for Encoder {}
impl Encoder {
    pub fn open(path: &Path, o: &EncOpts) -> Res<Self> {
        init();
        let (c, d, mut e) = (cs(o.codec.name), cs(&o.codec.device), ErrBuf::new());
        let r = ZrEncOpts { width: o.w as c_int, height: o.h as c_int, fps: o.fps as c_int, realtime: o.realtime as c_int, crf: o.crf as c_int, effort: o.effort as c_int, bitrate: o.bitrate.unwrap_or(0) as i64, audio_bitrate: o.audio.unwrap_or(0) as c_int, audio: o.audio.is_some() as c_int, codec: c.as_ptr(), device: d.as_ptr() };
        let p = unsafe { zr_enc_open(cpath(path).as_ptr(), &r, e.0.as_mut_ptr(), 256) };
        if p.is_null() { Err(e.msg()) } else { Ok(Encoder(p)) }
    }
    /// `pts` is milliseconds when recording, a frame number when exporting.
    pub fn video(&mut self, f: &Yuv, pts: i64) -> Res<()> {
        let d = [f.y.as_ptr(), f.u.as_ptr(), f.v.as_ptr()];
        let s = [f.w as c_int, (f.w / 2) as c_int, (f.w / 2) as c_int];
        if unsafe { zr_enc_video(self.0, d.as_ptr(), s.as_ptr(), pts) } < 0 { Err("video encoding failed (is the disk full?)".into()) } else { Ok(()) }
    }
    pub fn audio(&mut self, s: &[f32]) -> Res<()> {
        if unsafe { zr_enc_audio(self.0, s.as_ptr(), (s.len() / 2) as c_int) } < 0 { Err("audio encoding failed (is the disk full?)".into()) } else { Ok(()) }
    }
    pub fn finish(mut self) -> Res<()> {
        let p = std::mem::replace(&mut self.0, std::ptr::null_mut());
        if unsafe { zr_enc_close(p) } < 0 { Err("could not finish the file (is the disk full?)".into()) } else { Ok(()) }
    }
}
impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe { zr_enc_close(self.0) };
    }
}

pub fn extract_audio(input: &Path, wav: &Path, progress: &mut dyn FnMut(f64) -> bool) -> Res<()> {
    init();
    extern "C" fn cb(ud: *mut c_void, p: f64) -> c_int {
        let f = unsafe { &mut *(ud as *mut &mut dyn FnMut(f64) -> bool) };
        !f(p) as c_int
    }
    let (mut e, mut f) = (ErrBuf::new(), progress);
    let r = unsafe { zr_extract_audio(cpath(input).as_ptr(), cpath(wav).as_ptr(), Some(cb), &mut f as *mut _ as *mut c_void, e.0.as_mut_ptr(), 256) };
    if r < 0 { Err(e.msg()) } else { Ok(()) }
}

/// Every GPU encoder this system could have. H.264 comes first, because recording needs it.
pub fn candidates() -> Vec<Codec> {
    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut cards: Vec<String> = vec![];
    #[cfg(target_os = "linux")]
    {
        // The libva trampolines abort if the library is missing, so check first.
        let have = |n: &CStr| unsafe { !libc::dlopen(n.as_ptr(), libc::RTLD_LAZY).is_null() };
        if have(c"libva.so.2") && have(c"libva-drm.so.2") {
            cards = (128..132).map(|i| format!("/dev/dri/renderD{i}")).filter(|d| Path::new(d).exists()).collect();
        }
    }
    let mut v = vec![];
    if cfg!(target_os = "macos") {
        v.extend(["h264_videotoolbox", "hevc_videotoolbox"].map(|name| Codec { name, device: String::new(), label: "Apple media engine" }));
    }
    for n in [["h264_nvenc", "h264_amf", "h264_mf", "h264_vaapi"], ["hevc_nvenc", "hevc_amf", "hevc_mf", "hevc_vaapi"], ["av1_nvenc", "av1_amf", "av1_mf", "av1_vaapi"]] {
        if cfg!(target_os = "macos") {
            continue;
        }
        v.push(Codec { name: n[0], device: String::new(), label: "NVIDIA GPU" });
        if cfg!(windows) {
            v.push(Codec { name: n[1], device: String::new(), label: "AMD GPU" });
            v.push(Codec { name: n[2], device: String::new(), label: "Built-in GPU" });
        }
        v.extend(cards.iter().map(|d| Codec { name: n[3], device: d.clone(), label: "Built-in GPU" }));
    }
    v
}

/// GPU encoders that really work on this machine: each one encodes a short clip that is then decoded and checked.
pub fn working_gpu_encoders() -> Vec<Codec> {
    candidates().into_iter().filter(|c| check_encoder(c)).collect()
}

pub fn check_encoder(c: &Codec) -> bool {
    let path = std::env::temp_dir().join(format!("zigframe-check-{}-{}.mkv", std::process::id(), c.name));
    let ok = (|| -> Res<bool> {
        let (w, h) = (1280, 720);
        let mut e = Encoder::open(&path, &EncOpts { w, h, fps: 30, realtime: true, crf: 17, effort: 0, bitrate: None, audio: None, codec: c })?;
        let mut f = Yuv::new(w, h);
        for y in 0..h {
            for x in 0..w {
                f.y[y * w + x] = (40 + x * 160 / w) as u8;
            }
        }
        f.u.fill(100);
        f.v.fill(170);
        for i in 0..20 {
            e.video(&f, i * 33)?;
        }
        e.finish()?;
        let (mut d, _) = Decoder::open(&path)?;
        let Some(v) = d.at(0.5) else { return Ok(false) };
        let near = |a: u8, b: i32| (a as i32 - b).abs() < 12;
        let mid = v.data[0][v.stride[0] * 360 + 640];
        Ok((v.w, v.h) == (w, h) && near(mid, 120) && near(v.data[1][v.stride[1] * 180 + 320], 100) && near(v.data[2][v.stride[2] * 180 + 320], 170))
    })();
    let _ = std::fs::remove_file(&path);
    ok == Ok(true)
}
