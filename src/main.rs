//! Astra Terrain, a node editor for landscapes, built with the Astra GUI framework.
//!
//! ```text
//! astra-terrain                              open a window
//! astra-terrain --frames N                   open a window, exit after N frames
//! astra-terrain --idle SECONDS               open a window, leave it alone, then exit and
//!                                            report how many frames were drawn
//! astra-terrain --screenshot out.png [--size 1918x1031] [--scale 1] [--click X,Y]... [--hover X,Y]
//!                                            render offscreen to a PNG, no window; each
//!                                            --click first clicks at a logical point,
//!                                            then --hover moves the pointer once
//! ```
//!
//! `ASTRA_UI_SCALE` sets the interface scale of the window, for example `1.25`.

mod editor;

use std::path::PathBuf;
use std::process::ExitCode;

use astra::app::{AppOptions, WindowOptions};
use astra::render::{GpuContext, Renderer, wgpu};
use astra::style::{Theme, UiScale};
use astra::text::FontSystem;
use astra::ui::{InputEvent, Ui};
use astra::{Color, FontFamily, Point, PointerButton, Size};

/// The font of Astra Terrain, bundled so that it looks the same on every machine.
const INTER: &[u8] = include_bytes!("../assets/fonts/InterVariable.ttf");

/// The editor look, in the bundled font. The design has no light version.
fn theme() -> Theme {
    Theme::editor_dark().with_font_family(FontFamily::named("Inter Variable"))
}

/// Only the bundled font, so nothing depends on what is installed.
fn fonts() -> FontSystem {
    let mut fonts = FontSystem::without_system_fonts();
    fonts.register_font(INTER.to_vec());
    fonts
}

/// The clear colour behind the interface.
fn background() -> Color {
    theme().anchors.background
}

struct Args {
    screenshot: Option<PathBuf>,
    size: (u32, u32),
    scale: f32,
    frames: Option<u64>,
    idle: Option<f64>,
    clicks: Vec<Point>,
    hover: Option<Point>,
    window_buttons: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        screenshot: None,
        size: (1918, 1031),
        scale: 1.0,
        frames: None,
        idle: None,
        clicks: Vec::new(),
        hover: None,
        window_buttons: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = || it.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--screenshot" => args.screenshot = Some(PathBuf::from(value()?)),
            "--size" => {
                let v = value()?;
                let (w, h) = v
                    .split_once('x')
                    .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                    .ok_or_else(|| format!("--size expects WIDTHxHEIGHT, got {v}"))?;
                args.size = (w, h);
            }
            "--scale" => {
                let v = value()?;
                args.scale = v
                    .parse()
                    .map_err(|_| format!("--scale expects a number, got {v}"))?;
            }
            "--frames" => {
                let v = value()?;
                args.frames = Some(
                    v.parse()
                        .map_err(|_| format!("--frames expects a count, got {v}"))?,
                );
            }
            "--idle" => {
                let v = value()?;
                let secs: f64 = v
                    .parse()
                    .map_err(|_| format!("--idle expects seconds, got {v}"))?;
                if !(secs.is_finite() && secs > 0.0) {
                    return Err(format!(
                        "--idle expects a positive number of seconds, got {v}"
                    ));
                }
                args.idle = Some(secs);
            }
            "--click" | "--hover" => {
                let v = value()?;
                let point = v
                    .split_once(',')
                    .and_then(|(x, y)| Some(Point::new(x.parse().ok()?, y.parse().ok()?)))
                    .ok_or_else(|| format!("{arg} expects X,Y, got {v}"))?;
                if arg == "--hover" {
                    args.hover = Some(point)
                } else {
                    args.clicks.push(point)
                }
            }
            "--window-buttons" => args.window_buttons = true,
            "--help" | "-h" => {
                return Err("usage: astra-terrain [--frames N | --idle SECONDS] \
                            [--screenshot PATH [--size WxH] [--scale S] [--click X,Y]... [--hover X,Y] \
                            [--window-buttons]]"
                    .into());
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(args)
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    let result = match &args.screenshot {
        Some(path) => screenshot(&args, path),
        None => windowed(&args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("astra-terrain: {message}");
            ExitCode::FAILURE
        }
    }
}

fn windowed(args: &Args) -> Result<(), String> {
    let (frames, idle) = (args.frames, args.idle);
    let ui_scale = match std::env::var("ASTRA_UI_SCALE") {
        Ok(v) => {
            let parsed = v.parse::<f32>().unwrap_or(f32::NAN);
            let sanitized = UiScale::sanitize(parsed);
            if sanitized.corrected {
                eprintln!(
                    "ASTRA_UI_SCALE={v} is not in {}..={}; using {}",
                    UiScale::MIN,
                    UiScale::MAX,
                    sanitized.scale.get()
                );
            }
            sanitized.scale
        }
        Err(_) => UiScale::DEFAULT,
    };
    let options = AppOptions {
        window: WindowOptions {
            title: "Astra Terrain".into(),
            size: Size::new(1440.0, 860.0),
            min_size: Some(Size::new(800.0, 500.0)),
            resizable: true,
            custom_title_bar: true,
        },
        ui_scale,
        background: background(),
        text_hinting: false,
        exit_after_frames: frames,
        exit_after: idle.map(std::time::Duration::from_secs_f64),
        theme: theme(),
    };
    let report =
        astra::run_ui(options, fonts, || editor::root(false)).map_err(|e| e.to_string())?;
    println!("adapter: {}", report.adapter);
    println!(
        "frames presented: {}, input events: {}",
        report.frames, report.inputs
    );
    if idle.is_some()
        && let (Some(first), Some(last)) = (report.first_present, report.last_present)
    {
        println!("first presentation {first:.2?}, last presentation {last:.2?} after startup");
        for (step, at) in &report.startup {
            println!("  {:>7.1} ms  {step}", at.as_secs_f64() * 1000.);
        }
    }
    Ok(())
}

fn screenshot(args: &Args, path: &PathBuf) -> Result<(), String> {
    let ((width, height), scale, clicks) = (args.size, args.scale, &args.clicks);
    let gpu = GpuContext::new_headless().map_err(|e| e.to_string())?;
    let mut renderer = Renderer::new(&gpu, wgpu::TextureFormat::Rgba8Unorm);
    let mut ui = Ui::with_theme(
        fonts(),
        theme(),
        // Waits for pictures and terrain instead of filling them in later.
        editor::root(true),
    );
    ui.set_size(Size::new(width as f32 / scale, height as f32 / scale));
    // The title bar as it is on Windows and Linux, which leave the buttons to it.
    ui.set_window_chrome(astra::WindowChrome {
        draws_buttons: args.window_buttons,
        ..Default::default()
    });
    ui.frame(std::time::Duration::ZERO);
    let mut click_frame = None;
    for &position in clicks {
        ui.handle_input(InputEvent::PointerMove(position));
        for pressed in [true, false] {
            ui.handle_input(InputEvent::PointerButton {
                button: PointerButton::Primary,
                pressed,
            });
        }
        let start = std::time::Instant::now();
        ui.frame(std::time::Duration::ZERO);
        click_frame = Some(start.elapsed().as_secs_f64());
    }
    if let Some(point) = args.hover {
        ui.handle_input(InputEvent::PointerMove(point));
        ui.frame(std::time::Duration::ZERO);
    }
    // Late enough for transitions to end, too early for tooltips or a blinking caret.
    let (list, _) = ui.frame(std::time::Duration::from_millis(450));
    if let Some(took) = click_frame {
        println!("frame after the last click: {:.2} ms", took * 1e3);
    }
    let (image, stats) = renderer
        .render_to_image(&gpu, list, width, height, scale, background())
        .map_err(|e| e.to_string())?;

    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut w| w.write_image_data(&image.pixels))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    println!(
        "wrote {} ({}x{}, {} shapes and glyphs, {} draw call) on {}",
        path.display(),
        image.width,
        image.height,
        stats.instances,
        stats.draw_calls,
        gpu.adapter_summary()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use astra::ui::Role;
    use astra::{AccessAction, AccessRequest};

    fn check(ui: &Ui, page: &str, unnamed: &mut Vec<String>) {
        let tree = ui.access_tree();
        assert!(tree.nodes.len() > 20, "{page}: {}", tree.nodes.len());
        let mut ids: Vec<u64> = tree.nodes.iter().map(|n| n.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), tree.nodes.len(), "{page}");
        for n in &tree.nodes {
            // A tab strip is known by its open tab.
            let control = n.focusable && n.role != Role::TabList
                || matches!(n.role, Role::Button | Role::MenuItem);
            if control && n.label.is_none() {
                unnamed.push(format!("{page}: {:?} {:?}", n.role, n.value));
            }
        }
    }

    /// Every control has a name for assistive technology and is listed once.
    #[test]
    fn every_control_has_a_name() {
        let mut unnamed = Vec::new();
        let mut ui = Ui::with_theme(fonts(), theme(), editor::root(true));
        ui.set_size(Size::new(1440.0, 860.0));
        ui.frame(std::time::Duration::ZERO);
        check(&ui, "", &mut unnamed);
        // Every page behind a tab too.
        let tabs = ui.access_tree().nodes;
        for tab in tabs.iter().filter(|n| n.role == Role::Tab) {
            assert!(ui.access(AccessRequest {
                target: tab.id,
                action: AccessAction::Press,
            }));
            ui.frame(std::time::Duration::from_secs(1));
            let page = tab.label.as_deref().unwrap_or_default();
            check(&ui, page, &mut unnamed);
        }
        assert!(unnamed.is_empty(), "{unnamed:#?}");
    }
}
