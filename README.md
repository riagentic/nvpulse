# nvpulse

All-in-one NVIDIA GPU monitor and tuner for Linux: see everything your GPU is doing, and why.
Every number the driver gives, live and charted, and the settings that change it.
An [aio-rs](https://github.com/riagentic/aio-rs) desktop app: Rust reads the driver (NVML), the
window is the shared Electron runtime.

![Overview: a GPU's gauges and live charts](docs/shots/overview.png)

| CUDA: what each app is made of | Performance: what limits the clocks |
|---|---|
| ![CUDA page](docs/shots/cuda.png) | ![Performance page](docs/shots/performance.png) |
| **Tuning: profiles and limits** | **Events: driver errors, explained** |
| ![Tuning page](docs/shots/tuning.png) | ![Events page](docs/shots/events.png) |

<sub>Screenshots of the built-in demo: simulated GPUs, no real data.</sub>

## Pages

| Page | Shows |
|---|---|
| Overview | gauges (load, VRAM, temperature, power, fan, clock), six live charts, busiest processes |
| Memory | VRAM map by owner (each process, driver reserve, unattributed, free), BAR1, ECC, history |
| Processes | every GPU process: VRAM, SM / memory / encoder / decoder share, user, command; sort, search, end |
| CUDA | each CUDA app's runtime version (checked against the driver), GPU libraries (cuBLAS, cuDNN, TensorRT, PyTorch, ggml…) and CUDA settings, read from `/proc`; accounting mode: every app's run, finished ones too (start, duration, average load, peak VRAM) |
| Performance | clocks vs max, P-state, every clock-limit reason, time held back per reason, GPM counters (SM activity / occupancy, tensor cores, memory bandwidth, FP32/16/64, integer), power, PCIe, video engines |
| Thermals | temperature against slowdown / shutdown / your alert, each fan's % and RPM |
| Hardware | every static fact (IDs, firmware, limits, PCI, supported clocks); copy as text |
| Tuning | profiles (Stock, Quiet, Max, your own) applied in one go or at every boot; power limit, persistence, GPU / memory clock locks, compute mode, fans, clock offsets; change log |
| Events | the driver's Xid errors: from the kernel log (all boots) and live through NVML, each explained |
| History | per-minute averages kept 30 days (`history.db` in the app's data); CSV export of a range or the live window |

All GPUs: every GPU side by side, totals and per-GPU charts.

Keys: `1`–`9` the first nine pages · `0` all GPUs · `[` `]` GPU · `P` pause · `,` settings.

## Notes

- Closing the window hides it to the tray (its tooltip shows each GPU's load, temperature and power).
  Desktop notifications: a GPU over your alert temperature, a hardware slowdown, a new Xid error.

- VRAM *contents* are private to each process; the map shows who owns what, the deepest view the driver gives.
- Every change runs the app's own binary as root through `pkexec` (the desktop asks for the
  password): `nvpulse --apply <GPU-UUID> power-limit=120 fan=60 …`. It parses only known
  settings, checks each against the GPU's own limits and applies it through NVML: X11 or
  Wayland, no Coolbits, no other tool.
- Needs the NVIDIA driver (`libnvidia-ml.so.1`). No driver: the app says so.

## Develop

    ax dev nvpulse      # run, hot-patched
    ax test nvpulse     # tests (simulated GPUs)
    ax lint            # checks + clippy
    ax build nvpulse    # installable app in dist/

## At boot

The app keeps everything in its own data folder. Only "At boot" writes outside it, as root,
since a boot service may only run root-owned files:

- `/usr/local/libexec/nvpulse/nvpulse`: a copy of the program
- `/var/lib/nvpulse/`: `boot.conf` (one `<GPU UUID> <setting>…` line per GPU) and the crash marker
- `/etc/systemd/system/nvpulse-boot.service`: runs `nvpulse --boot`

Crash guard: a marker in `/var/lib/nvpulse/` stays while settings are applied and for two
minutes after. If a boot finds it, the last boot ended within those two minutes (a crash, a
hang, or a restart that quick): every GPU's settings are paused, since any of them may be why.
Saving a GPU's settings again resumes that GPU only; the Tuning page says which are paused.
"Stop applying at boot" removes that GPU's settings; once no GPU has any, it removes the files
above too.

Settings other than persistence last only while the driver stays loaded: the unit starts
`nvidia-persistenced` when it is installed; otherwise add persistence mode to the saved settings.

Uninstalling: press "Stop applying at boot" on every GPU that has boot settings first. Removing
the package leaves the files above, and the copy keeps applying them at every boot.

## Demo

No NVIDIA GPU here? The start screen offers a demo with two simulated GPUs, or start it with
`NVPULSE_DEMO=1 nvpulse`. A "Demo" tag shows, and Tuning changes nothing.

## Energy cost

Settings → "Electricity price, a kWh" (and a currency) shows what the energy costs: since the
driver loaded (Performance, All GPUs) and over a History range.

## License

MIT: see [LICENSE](LICENSE).

## Trademarks

NVIDIA, CUDA and GeForce are trademarks of NVIDIA Corporation. This project is not affiliated
with or endorsed by NVIDIA.
