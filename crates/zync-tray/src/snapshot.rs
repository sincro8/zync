//! `--snapshot <dir>`: captures the window with the demo data in each screen, state, theme and
//! language (`docs/design/slint/screenshots/`), to compare with the mockup (`docs/design/v2/`). `--capture <dir>`: the main screens with the live data
//! of the daemon, in the user's theme and language (for checking; they hold real names).

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use serde_json::json;
use slint::ComponentHandle;

use crate::demo;
use crate::ui::App;
use crate::window::Controller;

struct Scene {
    name: &'static str,
    route: &'static str,
    dark: bool,
    lang: &'static str,
    /// Something more than the route (a dialog, the login waiting).
    extra: Extra,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Extra {
    None,
    Waiting,
    Onboarding,
    RemoveDialog,
    PinsDialog,
    AboutAtEnd,
    /// Every account in this state, nothing moving.
    State(&'static str),
}

const fn scene(name: &'static str, route: &'static str, dark: bool, lang: &'static str) -> Scene {
    Scene {
        name,
        route,
        dark,
        lang,
        extra: Extra::None,
    }
}

const SCENES: &[Scene] = &[
    scene("login-dark", "login", true, "pt-BR"),
    scene("login-light", "login", false, "pt-BR"),
    scene("login-en-dark", "login", true, "en"),
    scene("login-es-dark", "login", true, "es"),
    Scene {
        extra: Extra::Waiting,
        ..scene("login-waiting-dark", "login", true, "pt-BR")
    },
    Scene {
        extra: Extra::Onboarding,
        ..scene("onboarding-dark", "onboarding", true, "pt-BR")
    },
    scene("home-dark", "home", true, "pt-BR"),
    scene("home-light", "home", false, "pt-BR"),
    scene("home-en-light", "home", false, "en"),
    scene("home-es-light", "home", false, "es"),
    Scene {
        extra: Extra::RemoveDialog,
        ..scene("home-remove-dialog-dark", "home", true, "pt-BR")
    },
    Scene {
        extra: Extra::State("idle"),
        ..scene("home-ok-dark", "home", true, "pt-BR")
    },
    Scene {
        extra: Extra::State("paused"),
        ..scene("home-paused-dark", "home", true, "pt-BR")
    },
    Scene {
        extra: Extra::State("offline"),
        ..scene("home-offline-dark", "home", true, "pt-BR")
    },
    Scene {
        extra: Extra::State("needs_reauth"),
        ..scene("home-reauth-dark", "home", true, "pt-BR")
    },
    Scene {
        extra: Extra::State("needs_reauth"),
        ..scene("home-reauth-es-light", "home", false, "es")
    },
    scene("activity-dark", "activity", true, "pt-BR"),
    scene("activity-light", "activity", false, "pt-BR"),
    scene("activity-en-dark", "activity", true, "en"),
    scene("activity-es-dark", "activity", true, "es"),
    scene("offline-dark", "offline", true, "pt-BR"),
    scene("offline-light", "offline", false, "pt-BR"),
    Scene {
        extra: Extra::PinsDialog,
        ..scene("offline-add-dialog-dark", "offline", true, "pt-BR")
    },
    scene("settings-dark", "settings", true, "pt-BR"),
    scene("settings-light", "settings", false, "pt-BR"),
    Scene {
        extra: Extra::AboutAtEnd,
        ..scene("settings-about-dark", "settings", true, "pt-BR")
    },
];

/// Time for the layout, the images and the first animation frames.
const SETTLE: Duration = Duration::from_millis(700);

pub fn run(controller: &Rc<Controller>, dir: PathBuf, only: Option<String>) {
    if let Err(err) = std::fs::create_dir_all(&dir) {
        eprintln!("zync-tray: {}: {err}", dir.display());
        let _ = slint::quit_event_loop();
        return;
    }
    // A taller window shows whole pages (the end of Preferências, with "Sobre").
    if let Some(height) = std::env::var("ZYNC_SNAPSHOT_HEIGHT")
        .ok()
        .and_then(|h| h.parse::<f32>().ok())
    {
        controller
            .window
            .window()
            .set_size(slint::LogicalSize::new(1000.0, height));
    }
    controller.show("");
    let scenes: Vec<usize> = (0..SCENES.len())
        .filter(|&i| {
            only.as_deref()
                .is_none_or(|name| SCENES[i].name.contains(name))
        })
        .collect();
    step(Rc::downgrade(controller), Rc::new(dir), Rc::new(scenes), 0);
}

fn step(
    controller: std::rc::Weak<Controller>,
    dir: Rc<PathBuf>,
    scenes: Rc<Vec<usize>>,
    at: usize,
) {
    let Some(c) = controller.upgrade() else {
        return;
    };
    let Some(&index) = scenes.get(at) else {
        let _ = slint::quit_event_loop();
        return;
    };
    let scene = &SCENES[index];
    set_up(&c, scene);
    slint::Timer::single_shot(SETTLE, move || {
        if let Some(c) = controller.upgrade() {
            let file = dir.join(format!("{}.png", scene.name));
            match capture(&c, &file) {
                Ok(()) => println!("{}", file.display()),
                Err(err) => eprintln!("zync-tray: {}: {err:#}", file.display()),
            }
        }
        step(controller, dir, scenes, at + 1);
    });
}

const LIVE_ROUTES: [&str; 4] = ["home", "activity", "offline", "settings"];
/// The first poll of the daemon arrives within a second or two.
const FIRST_DATA: Duration = Duration::from_secs(3);

pub fn run_live(controller: &Rc<Controller>, dir: PathBuf) {
    if let Err(err) = std::fs::create_dir_all(&dir) {
        eprintln!("zync-tray: {}: {err}", dir.display());
        let _ = slint::quit_event_loop();
        return;
    }
    controller.show("");
    let weak = Rc::downgrade(controller);
    slint::Timer::single_shot(FIRST_DATA, move || live_step(weak, Rc::new(dir), 0));
}

fn live_step(controller: std::rc::Weak<Controller>, dir: Rc<PathBuf>, at: usize) {
    let Some(c) = controller.upgrade() else {
        return;
    };
    let Some(route) = LIVE_ROUTES.get(at) else {
        let _ = slint::quit_event_loop();
        return;
    };
    c.navigate(route);
    slint::Timer::single_shot(SETTLE, move || {
        if let Some(c) = controller.upgrade() {
            let file = dir.join(format!("live-{route}.png"));
            match capture(&c, &file) {
                Ok(()) => println!("{}", file.display()),
                Err(err) => eprintln!("zync-tray: {}: {err:#}", file.display()),
            }
        }
        live_step(controller, dir, at + 1);
    });
}

fn set_up(c: &Controller, scene: &Scene) {
    c.reset_demo();
    c.apply_settings(json!({
        "theme": if scene.dark { "dark" } else { "light" },
        "language": scene.lang,
    }));
    let app = c.window.global::<App>();
    app.set_settings_at_end(scene.extra == Extra::AboutAtEnd);
    c.navigate(scene.route);
    match scene.extra {
        Extra::None | Extra::AboutAtEnd => {}
        Extra::State(state) => c.demo_state(state),
        Extra::Waiting => c.login_started(""),
        Extra::Onboarding => c.start_onboarding(demo::PRIMARY),
        Extra::RemoveDialog => {
            app.set_dialog_email(demo::PRIMARY.into());
            app.set_dialog_cache(zync_core::fmt::bytes(5_600_000_000, c.lang()).into());
            app.set_dialog("remove".into());
        }
        Extra::PinsDialog => {
            app.invoke_open_pins_dialog();
            // Sincro8 open and "Comercial" checked, as in the prototype capture.
            app.invoke_toggle_folder(2);
            app.invoke_check_folder(3, true);
        }
    }
}

fn capture(c: &Controller, file: &Path) -> anyhow::Result<()> {
    let pixels = c.window.window().take_snapshot()?;
    let out = std::io::BufWriter::new(std::fs::File::create(file)?);
    let mut encoder = png::Encoder::new(out, pixels.width(), pixels.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(pixels.as_bytes())?;
    writer.finish()?;
    Ok(())
}
