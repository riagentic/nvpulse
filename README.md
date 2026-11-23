# nvidia

An [aio-rs](https://github.com/riagentic/aio-rs) app (app): a desktop window on a saved cell.

```sh
ax dev nvidia                 # the window; a saved edit hot-patches in
ax test nvidia                # its tests
ax build nvidia               # its installable app (ax build nvidia --list: every kind)
ax dev nvidia --web           # the same window in a browser
ax build nvidia --android     # signed APKs for a phone
ax release nvidia             # a signed release for its users' updates
```

A fresh clone builds as it is: Cargo.toml takes aio-rs from git (aio-rs v0.4.1), Cargo.lock
pins its commit. `ax pin` says which; `ax pin <version>` (or `main`, `latest`,
an aio-rs checkout's folder) moves the app to another.
Needs: `ax` (aio-rs's install script, or `cargo install --locked --git https://github.com/riagentic/aio-rs aio-rs-cli`),
then `ax setup` once per machine.

Its version is `[app] version` (major.minor) in aio.toml; each build is
`major.minor.<commit count>` (`-dirty.<hash>` from uncommitted changes).
More targets in one `ax build`: `[build] targets` in aio.toml.

The app is `src/lib.rs`; `app/` is its launcher; aio.toml its one config.
The guide: https://github.com/riagentic/aio-rs/blob/v0.4.1/docs/README.md
