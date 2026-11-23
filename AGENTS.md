# nvidia

An aio-rs app: Rust, cells and aio::ui views, not aio's TypeScript, React or Next. Code guessed
from those compiles to the wrong thing or not at all.

## Read this first

    ax agent

One page: how aio-rs works, every verb, adding state, UI and tests, debugging, shipping
(`ax agent --min` for a small context, `ax agent --list` for its sections). The guide, every
part with examples: https://github.com/riagentic/aio-rs/blob/v0.4.1/docs/README.md (porting an aio app: https://github.com/riagentic/aio-rs/blob/v0.4.1/docs/migration/README.md).

## Rules

- Never end an app by process match (`pkill -f`, `killall`): `ax stop nvidia`.
- Never take over the person's screen: a window an agent opens goes on a nested display
  (`ax dev` and `ax start` do it with no terminal); `ax build nvidia --smoke` runs headless.
- Never script around `ax`: `ax expect` asserts, `ax state --watch` follows; every verb takes
  `--json` and exits 0 ok, 1 failed, 2 bad usage.
- check → run → test: `cargo check`, then the running app, then tests that prove it.
- Clean up only what you made: a throwaway run gets `AIORT_DATA=<dir>` (the same for every
  verb); done, `ax stop nvidia` and delete that dir.

## The loop

    ax start nvidia                          # in the background (ax dev: hot-patching, foreground)
    ax surface nvidia                        # what is on screen, by name
    ax call nvidia <cell> <method> [arg…]  # change its state
    ax expect nvidia <cell> <path> eq <value>  # assert it
    ax events nvidia --diff                  # what happened, with each change
    ax test nvidia                           # its tests, last
    ax stop nvidia

## This app

- `src/lib.rs` is the app: its cell and its window. `app/` is its launcher; `aio.toml` its one config.
- `ax build nvidia` makes its installable app; ax builds into one build folder per machine
  (plain `cargo` builds its own `target/`). A missing tool: `ax setup --check` names it.
- The same window elsewhere: `ax dev nvidia --web` / `ax build nvidia --web` (a browser: `src/lib.rs`'s
  `web`), `ax build nvidia --android` (`app/src/lib.rs`).
- Styles live in `assets/style.css`, read by `aio::use_css!`: a saved edit shows at once under
  `ax dev`, no compile. Never keep CSS (or anything an edit should change) in `once(..)`: its
  value is made once, so a hot-patched edit never shows (`ax lint` says so).
- Its aio-rs: aio-rs v0.4.1 (`ax pin` says which and moves it).
