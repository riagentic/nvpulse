# Changelog

## 1.0.45 (2026-11-26)

- Tuning runs the app's own binary as root; it used another app's AppImage when started from one.
- "Save current settings" leaves out settings the GPU reports no range for; "At boot" no longer fails on them.
- "Stop applying at boot" says the settings were removed.
- Narrow windows show the sidebar as a top bar instead of hiding it.
- Settings: the price and currency boxes keep their width; the dialog no longer scrolls sideways.
- Thermals says how far above slowdown a GPU is when past it.
- The tray tooltip follows °F.
- VRAM charts leave a gap when memory can't be read, instead of dropping to 0.

## 1.0.36 (2026-11-26)

- After a crash at boot, saving one GPU's settings resumes that GPU only; the others stay
  paused until their own settings are saved. Tuning shows the pause only on paused GPUs.

## 1.0.34 (2026-11-26)

- Pause is now `P`: Space also pressed the focused button.
- "Stop applying at boot" stops; a failed first boot save removes its files.
- Alerts stay on until their cause has been gone for 30 s, instead of repeating.
- Temperature charts and limits follow °F.
- GPM counters reset after a failed read or a pause instead of freezing.
- Fan and saved settings stay inside the GPU's reported ranges; fan control needs a reported range.
- CUDA: a newer minor runtime than the driver shows as a warning, not an error; odd memory-map names no longer hide an app.
- Xid errors match a GPU by PCI domain too.
- Events says "no GPU errors" only after the kernel log was read.
- History export waits for the new range.
- The demo keeps its history in memory.
- Throttle held-back time stays precise on long driver uptimes; sampling runs at a fixed rate.
- Processes sort arrows, empty-list message, "1 minute" label and button fonts fixed.

## 1.0.16 (2026-11-25)

First release.
