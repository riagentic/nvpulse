// The launcher: the app is the library, so `ax dev` can hot-patch all of it.
// A release build on Windows is a window app: no console opens with it.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
use aio_shell::Start;

fn main() -> std::io::Result<()> {
    // `gpu-pulse --apply …`: the root helper the app starts through pkexec; no window.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some(app::tune::FLAG) {
        std::process::exit(app::helper::main(&args[1..]));
    }
    let cfg = aio::config!();
    let Start::Run(dirs) = aio_shell::start(&cfg, aio::app_version!())? else { return Ok(()) };
    _ = app::SOURCE.set(aio::Source::for_app(&cfg, &dirs)?);
    aio_shell::run(app::App, aio_shell::Window { width: 1440, height: 920, ..aio_shell::Window::of(&cfg) }, &dirs)
}
