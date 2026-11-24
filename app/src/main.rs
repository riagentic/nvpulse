// The launcher: the app is the library, so `ax dev` can hot-patch all of it.
// A release build on Windows is a window app: no console opens with it.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
use aio_shell::Start;

/// The tray's menu (Show, Hide and Quit follow).
static MENU: &[aio_shell::desktop::Item] = &[aio_shell::desktop::Item::run("Pause or resume sampling", app::live::toggle_pause)];

fn main() -> std::io::Result<()> {
    // `gpu-pulse --apply …` and the boot flags: the root helper (pkexec, systemd); no window.
    // Lossy: an argument that isn't UTF-8 never panics, it fails to parse.
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    if args.first().is_some_and(|a| app::tune::FLAGS.contains(&a.as_str())) {
        std::process::exit(app::helper::main(&args));
    }
    let cfg = aio::config!();
    let Start::Run(dirs) = aio_shell::start(&cfg, aio::app_version!())? else { return Ok(()) };
    _ = app::SOURCE.set(aio::Source::for_app(&cfg, &dirs)?);
    // Closing hides to the tray: alerts and the error watch keep running.
    // A tray needs a desktop to sit on: with no display (headless) GTK would abort.
    let desktop = ["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|v| std::env::var_os(v).is_some_and(|d| !d.is_empty()));
    let tray = desktop.then_some(aio_shell::desktop::Tray {
        tooltip: Some("GPU Pulse"),
        close_to_tray: true,
        menu: MENU,
    });
    let window = aio_shell::Window { width: 1440, height: 920, tray, ..aio_shell::Window::of(&cfg) };
    aio_shell::run(app::App, window, &dirs)
}
