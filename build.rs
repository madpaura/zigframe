use std::{env, path::PathBuf};

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap();
    let deps = root.join("deps").join(&os);
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-changed=packaging/zigframe.ico");
    println!("cargo:rerun-if-changed={}", deps.join("lib").display());
    // PCs get a second copy of the speech engine for newer processors; every Apple chip can do the same.
    let mac = os == "macos";
    let speech = deps.join(if mac { "lib/libzrspeech_base.a" } else { "lib/libzrspeech_avx2.a" });
    println!("cargo:rerun-if-changed={}", speech.display());
    if !deps.join("lib/libavcodec.a").exists() {
        panic!("media libraries missing: run scripts/build-deps.sh {os} first");
    }
    if !speech.exists() || !root.join("deps/speech/model.bin").exists() {
        panic!("speech engine missing: run scripts/build-speech.sh {os} first");
    }
    let mut c = cc::Build::new();
    c.file("native/media.c").file("native/scale.c").include(deps.join("include")).opt_level(3).warnings(false);
    if os == "linux" {
        c.file("native/pw.c")
            .include("/usr/include/pipewire-0.3")
            .include("/usr/include/spa-0.2")
            .define("_REENTRANT", None);
    }
    c.compile("zrmedia");
    println!("cargo:rustc-link-search=native={}", deps.join("lib").display());
    for l in ["avdevice", "avfilter", "avformat", "avcodec", "swresample", "swscale", "avutil", "x264", "x265", "SvtAv1Enc", "dav1d"] {
        println!("cargo:rustc-link-lib=static={l}");
    }
    println!("cargo:rustc-link-lib={}z", if mac { "" } else { "static=" });
    if mac {
        println!("cargo:rustc-link-lib=static=zrspeech_base");
        println!("cargo:rustc-link-lib=c++");
        for f in ["Accelerate", "AVFoundation", "AppKit", "AudioToolbox", "CoreAudio", "CoreFoundation", "CoreGraphics", "CoreMedia", "CoreServices", "CoreVideo", "Foundation", "QuartzCore", "ScreenCaptureKit", "VideoToolbox"] {
            println!("cargo:rustc-link-lib=framework={f}");
        }
    } else if os == "linux" {
        for l in ["va-drm", "va"] {
            println!("cargo:rustc-link-lib=static={l}");
        }
        for l in ["zrspeech_avx2", "zrspeech_base", "zrstdcxx"] {
            println!("cargo:rustc-link-lib=static={l}");
        }
        for l in ["m", "dl", "pthread"] {
            println!("cargo:rustc-link-lib={l}");
        }
    } else {
        for l in ["zrspeech_avx2", "zrspeech_base", "zrstdcxx", "winpthread"] {
            println!("cargo:rustc-link-lib=static={l}");
        }
        for l in ["advapi32", "mfplat", "mfuuid", "ole32", "strmiids", "uuid", "oleaut32", "shlwapi", "gdi32", "vfw32", "psapi", "bcrypt", "user32", "d3d11", "dxgi", "dxguid"] {
            println!("cargo:rustc-link-lib={l}");
        }
        let rc = PathBuf::from(env::var("OUT_DIR").unwrap());
        std::fs::write(rc.join("app.rc"), format!("1 ICON \"{}\"\n", root.join("packaging/zigframe.ico").display())).unwrap();
        let ok = std::process::Command::new("x86_64-w64-mingw32-windres")
            .arg(rc.join("app.rc")).arg("-O").arg("coff").arg("-o").arg(rc.join("app.res"))
            .status().map(|s| s.success()).unwrap_or(false);
        if ok {
            println!("cargo:rustc-link-arg={}", rc.join("app.res").display());
        }
    }
}
