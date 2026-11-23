# GPU Pulse

Every number an NVIDIA GPU gives on Linux, live and charted, and the settings that change it.
An [aio-rs](https://github.com/riagentic/aio-rs) desktop app: Rust reads the driver (NVML), the
window is the shared Electron runtime.

## Pages

| Page | Shows |
|---|---|
| Overview | gauges (load, VRAM, temperature, power, fan, clock), six live charts, busiest processes |
| Memory | VRAM map by owner (each process, driver reserve, unattributed, free), BAR1, ECC, history |
| Processes | every GPU process: VRAM, SM / memory / encoder / decoder share, user, command; sort, search, end |
| Performance | clocks vs max, P-state, every clock-limit reason, power, PCIe link and traffic, video engines |
| Thermals | temperature against slowdown / shutdown / your alert, each fan's % and RPM |
| Hardware | every static fact (IDs, firmware, limits, PCI, supported clocks); copy as text |
| Tuning | power limit, persistence, GPU / memory clock locks, compute mode, fans, clock offsets; change log |

Keys: `1`–`7` pages · `[` `]` GPU · `Space` pause · `,` settings.

## Notes

- VRAM *contents* are private to each process; the map shows who owns what, the deepest view the driver gives.
- Every change runs the app's own binary as root through `pkexec` (the desktop asks for the
  password): `gpu-pulse --apply <GPU-UUID> power-limit=120 fan=60 …`. It parses only known
  settings, checks each against the GPU's own limits and applies it through NVML: X11 or
  Wayland, no Coolbits, no other tool.
- Needs the NVIDIA driver (`libnvidia-ml.so.1`). No driver: the app says so.

## Develop

    ax dev gpu-pulse      # run, hot-patched
    ax test gpu-pulse     # tests (simulated GPUs)
    ax lint            # checks + clippy
    ax build gpu-pulse    # installable app in dist/
