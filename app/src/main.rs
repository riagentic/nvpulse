// The launcher: the app is the library, so `ax dev` can hot-patch all of it.
// A release build on Windows is a window app: no console opens with it.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
use aio_shell::Start;

/// The tray's menu (Show, Hide and Quit follow).
static MENU: &[aio_shell::desktop::Item] = &[aio_shell::desktop::Item::run("Pause or resume sampling", app::live::toggle_pause)];

fn main() -> std::io::Result<()> {
    // `gpu-pulse --apply …`: the root helper the app starts through pkexec; no window.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some(app::tune::FLAG) {
        std::process::exit(app::helper::main(&args[1..]));
    }
    let cfg = aio::config!();
    let Start::Run(dirs) = aio_shell::start(&cfg, aio::app_version!())? else { return Ok(()) };
    _ = app::SOURCE.set(aio::Source::for_app(&cfg, &dirs)?);
    // Closing hides to the tray: alerts and the error watch keep running.
    let tray = aio_shell::desktop::Tray {
        tooltip: Some("GPU Pulse"),
        close_to_tray: true,
        menu: MENU,
    };
    let window = aio_shell::Window { width: 1440, height: 920, tray: Some(tray), ..aio_shell::Window::of(&cfg) };
    aio_shell::run(app::App, window, &dirs)
}
