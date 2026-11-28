//! Bud Office · 牛马办公室: a pixel office on a Gizlet handheld that shows
//! what your AI coding agents are doing. Each Codex or Claude Code session on
//! a paired computer is a character at a desk; hook scripts on the computer
//! send its events to the handheld's web server.
//!
//! Environment:
//! - `GIZLET_LANG=en`: English (Simplified Chinese otherwise).
//! - `GIZLET_SWAP_AB=1`: swap the A and B buttons.
//! - `GIZLET_SAVE_DIR`: where `config.json` is kept (`./save` otherwise).
//! - `BUD_OFFICE_ASSETS`: the assets folder (`./assets` otherwise).
//! - `BUD_OFFICE_WINDOW=WxH`: the desktop window size (default 1280x960).
//! - `BUD_OFFICE_PORT`: the web server's port (8787).
//! - `BUD_OFFICE_DEMO=1`: fill the office with made-up agents.
//! - `BUD_OFFICE_MUTE=1`: no sound.
//! - `BUD_OFFICE_LOG=1`: print each hook event received.
//! - `BUD_OFFICE_MAGPIE=http://HOST:PORT`: also show the agents working
//!   through a Magpie gateway (desktop).
//! - `BUD_OFFICE_CAPTURE=FILE.png`: run the demo for `BUD_OFFICE_AT` seconds
//!   (default 14), with `BUD_OFFICE_VIEW` (`office`, `detail`, `pending`,
//!   `menu`, `pairing`, `about`), `BUD_OFFICE_SCENE` and `BUD_OFFICE_HOUR`,
//!   save one 640×480 frame and exit.

mod app;
mod audio;
mod catalog;
mod config;
#[cfg(all(target_os = "linux", feature = "gizlet-os"))]
mod evdev;
mod gfx;
mod hooks;
mod input;
mod jsonish;
mod magpie;
mod musicbox;
mod net;
mod office;
mod scene;
mod scripts;
mod secret;
mod server;
mod sprites;
mod text;

use raylib_sys::{self as ffi, ConfigFlags as F, Rectangle, Vector2};
use std::sync::{Arc, Mutex};

/// Without a window system: raylib's DRM platform on the whole panel.
const KMS: bool = cfg!(feature = "gizlet-os");

fn env_size(name: &str) -> Option<(i32, i32)> {
    let v = std::env::var(name).ok()?;
    let (w, h) = v.split_once('x')?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
}

fn env_on(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| v == "1")
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        let version = option_env!("GIZLET_APP_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"));
        println!("bud-office {version}");
        return;
    }
    let capture = std::env::var("BUD_OFFICE_CAPTURE").ok();
    let demo = capture.is_some() || env_on("BUD_OFFICE_DEMO");
    let (w, h) = if KMS { (0, 0) } else { env_size("BUD_OFFICE_WINDOW").unwrap_or((1280, 960)) };
    let mut flags = F::FLAG_VSYNC_HINT as u32;
    if !KMS {
        flags |= F::FLAG_WINDOW_RESIZABLE as u32;
    }
    if capture.is_some() {
        flags |= F::FLAG_WINDOW_HIDDEN as u32;
    }
    unsafe {
        ffi::SetTraceLogLevel(if KMS { ffi::TraceLogLevel::LOG_INFO } else { ffi::TraceLogLevel::LOG_WARNING } as i32);
        ffi::SetConfigFlags(flags);
        ffi::InitWindow(w, h, c"Bud Office".as_ptr());
        if !ffi::IsWindowReady() || ffi::rlGetShaderIdDefault() == 0 {
            eprintln!("bud-office: the display could not be opened (is another program using it?)");
            std::process::exit(1);
        }
        ffi::SetExitKey(0);
        ffi::SetTargetFPS(30);
        if !KMS {
            ffi::SetWindowMinSize(320, 240);
        }
    }
    let audio_on = capture.is_none()
        && !env_on("BUD_OFFICE_MUTE")
        && unsafe {
            ffi::InitAudioDevice();
            ffi::IsAudioDeviceReady()
        };
    let lang = text::Lang::from_env();
    let fonts = audio::assets_dir().join("fonts");
    let read =
        |name: &str| std::fs::read(fonts.join(name)).unwrap_or_else(|e| panic!("bud-office: cannot read {name}: {e}"));
    let text = text::Text::new(read("Lato-Regular.ttf"), read("Lato-Bold.ttf"), read("DroidSansFallbackFull.ttf"), 1.0);

    // The demo and captures keep nothing and serve nothing.
    let store = Arc::new(config::Store::from_env(!demo));
    let config = store.load();
    let port = std::env::var("BUD_OFFICE_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(net::PORT);
    let shared = Arc::new(Mutex::new(server::Shared::new(config, net::address(port))));
    if !demo {
        eprintln!("bud-office: pairing code {} on port {port}", shared.lock().unwrap().code);
    }
    let server_error = if demo {
        None
    } else {
        server::start(shared.clone(), store.clone(), port).err().map(|e| match lang {
            text::Lang::Zh => format!("端口 {port} 打不开（{e}）。重启掌机后再试。"),
            text::Lang::En => format!("Port {port} could not be opened ({e}). Restart the handheld and try again."),
        })
    };
    if !demo {
        magpie::start(shared.clone());
    }
    let mut app = app::App::new(lang, shared, store, audio::Audio::new(audio_on), text);
    app.server_error = server_error;
    if std::env::var_os("BUD_OFFICE_MAGPIE").is_some() && !demo {
        app.panel = app::Panel::None;
    }
    if demo {
        app.panel = app::Panel::None;
        if let Ok(scene) = std::env::var("BUD_OFFICE_SCENE") {
            app.settings.scene = scene;
        }
        if let Some(hour) = std::env::var("BUD_OFFICE_HOUR").ok().and_then(|h| h.parse().ok()) {
            app.hour_override = Some(hour);
        }
        if capture.is_some() {
            app.settings.music = "off".into();
        }
        app.refresh_settings();
    }

    let canvas = unsafe { ffi::LoadRenderTexture(gfx::W, gfx::H) };
    unsafe { ffi::SetTextureFilter(canvas.texture, ffi::TextureFilter::TEXTURE_FILTER_POINT as i32) };
    let mut controls = input::Controls::new();

    if let Some(path) = capture {
        let at: f64 = std::env::var("BUD_OFFICE_AT").ok().and_then(|s| s.parse().ok()).unwrap_or(14.0);
        for _ in 0..(at * 30.0) as usize {
            let before = app.t;
            app.update(1.0 / 30.0, &controls);
            app.demo_step(before, app.t);
        }
        app.open_view(&std::env::var("BUD_OFFICE_VIEW").unwrap_or_default());
        // Two frames: the first may add characters to the font atlas.
        for _ in 0..2 {
            unsafe {
                ffi::BeginTextureMode(canvas);
                ffi::ClearBackground(gfx::rgb(0x000000));
            }
            gfx::canvas_blend();
            app.draw();
            unsafe {
                ffi::EndTextureMode();
                ffi::BeginDrawing();
                ffi::EndDrawing();
            }
        }
        unsafe {
            let mut image = ffi::LoadImageFromTexture(canvas.texture);
            ffi::ImageFlipVertical(&mut image);
            if let Some(dir) = std::path::Path::new(&path).parent().filter(|d| !d.as_os_str().is_empty()) {
                let _ = std::fs::create_dir_all(dir);
            }
            let path = std::ffi::CString::new(path.as_str()).unwrap();
            let ok = ffi::ExportImage(image, path.as_ptr());
            ffi::UnloadImage(image);
            ffi::CloseWindow();
            if !ok {
                eprintln!("bud-office: could not write the capture");
                std::process::exit(1);
            }
        }
        return;
    }

    while !unsafe { ffi::WindowShouldClose() } && !app.quit {
        let dt = unsafe { ffi::GetFrameTime() }.min(0.1);
        let now = unsafe { ffi::GetTime() };
        controls.poll(dt, now);
        let before = app.t;
        app.update(dt, &controls);
        if demo {
            app.demo_step(before, app.t);
        }
        unsafe {
            ffi::BeginTextureMode(canvas);
            ffi::ClearBackground(gfx::rgb(0x000000));
        }
        gfx::canvas_blend();
        app.draw();
        unsafe {
            ffi::EndTextureMode();
            let (sw, sh) = (ffi::GetRenderWidth() as f32, ffi::GetRenderHeight() as f32);
            // Whole-pixel scaling keeps the pixel art sharp; letterbox the rest.
            // A window smaller than the canvas shrinks it to fit.
            let fit = (sw / gfx::W as f32).min(sh / gfx::H as f32);
            let k = if fit >= 1.0 { fit.floor() } else { fit };
            let (dw, dh) = (gfx::W as f32 * k, gfx::H as f32 * k);
            let dest = Rectangle { x: ((sw - dw) / 2.0).floor(), y: ((sh - dh) / 2.0).floor(), width: dw, height: dh };
            let source = Rectangle { x: 0.0, y: 0.0, width: gfx::W as f32, height: -(gfx::H as f32) };
            ffi::BeginDrawing();
            ffi::ClearBackground(gfx::rgb(0x000000));
            ffi::DrawTexturePro(canvas.texture, source, dest, Vector2 { x: 0.0, y: 0.0 }, 0.0, gfx::rgb(0xffffff));
            ffi::EndDrawing();
        }
    }
    unsafe {
        if audio_on {
            ffi::CloseAudioDevice();
        }
        ffi::CloseWindow();
    }
}
