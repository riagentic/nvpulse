//! Who uses the GPU: every process, its VRAM and engine shares, sortable,
//! searchable, and endable.
use crate::live::{INFOS, NOW};
use crate::model::{self, Proc};
use aio::kit::{Confirm, Switch, Tone, toast};
use aio::ui::prelude::*;

/// A process row with the GPU it runs on.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub gpu: u32,
    pub p: Proc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Mem,
    Sm,
    Pid,
    Name,
}

/// The rows of GPU `g` (every GPU with `all`), matching `find` (name,
/// command, user or pid), sorted `by`, at most `limit`.
pub fn rows(now: &[crate::model::Sample], g: u32, all: bool, find: &str, by: By, limit: usize) -> Vec<Row> {
    let find = find.trim().to_lowercase();
    let mut out: Vec<Row> = now
        .iter()
        .enumerate()
        .filter(|(i, _)| all || *i as u32 == g)
        .flat_map(|(i, s)| s.procs.iter().map(move |p| Row { gpu: i as u32, p: p.clone() }))
        .filter(|r| {
            find.is_empty()
                || [&r.p.name, &r.p.cmd, &r.p.user].iter().any(|t| t.to_lowercase().contains(&find))
                || r.p.pid.to_string() == find
        })
        .collect();
    match by {
        By::Mem => out.sort_by_key(|r| std::cmp::Reverse(r.p.mem.unwrap_or(0))),
        By::Sm => out.sort_by_key(|r| std::cmp::Reverse(r.p.sm.unwrap_or(0))),
        By::Pid => out.sort_by_key(|r| r.p.pid),
        By::Name => out.sort_by_key(|r| r.p.name.to_lowercase()),
    }
    out.truncate(limit);
    out
}

#[component]
pub fn Processes(g: u32) -> View {
    let all = signal(|| false);
    let find = signal(String::new);
    rsx! {
        div { class: "toolbar",
            input { onkeydown: |e| aio::kit::field_key(&e), class: "search", "data-t": "find", aria_label: "Find a process", r#type: "search", placeholder: "Find a process: name, command, user or pid",
                value: "{find}", oninput: move |e| find.set(e.value()) }
            if INFOS.with(Vec::len) > 1 {
                Switch { "data-t": "all-gpus", label: "All GPUs", checked: all.get(), onchange: move |on| all.set(on) }
            }
        }
        section { class: "panel",
            ProcTable { g, all: all.get(), find: find.get(), limit: usize::MAX, full: true }
        }
        p { class: "note",
            "SM, Mem, Enc and Dec are each process's share of the GPU's engines over the last moments. "
            "End sends the process a polite stop (SIGTERM), as you; it may ignore it, and other users' processes refuse."
        }
    }
}

/// The process table. `full`: every column and the End button.
#[component]
pub fn ProcTable(
    g: u32,
    #[props(default)] all: Prop<bool>,
    #[props(default)] find: Prop<String>,
    limit: usize,
    #[props(default)] full: bool,
) -> View {
    let by = signal(|| By::Mem);
    let ending = signal(|| None::<Row>);
    let find = memo(move || find.get()); // read in two places: a memo copies, a Prop moves
    let list = memo(move || NOW.with(|n| find.with(|f| rows(n, g, all.get(), f, by.get(), limit))));
    let head = move |label: &'static str, b: By| {
        rsx! {
            th { class: if by.get() == b { "sortable on" } else { "sortable" },
                "aria-sort": match (by.get() == b, b) {
                    (false, _) => "none",
                    (true, By::Pid | By::Name) => "ascending",
                    (true, By::Mem | By::Sm) => "descending",
                },
                button { r#type: "button", "data-t": "sort-{label}", onclick: move |_| by.set(b), "{label}" }
            }
        }
    };
    rsx! {
        if list.with(Vec::is_empty) {
            p { class: "empty", "data-t": "no-procs", {match (find.with(|f| f.trim().is_empty()), all.get()) {
                (false, _) => "No process matches.",
                (true, true) => "No process is using any GPU.",
                (true, false) => "No process is using this GPU.",
            }} }
        } else {
            div { class: "table-wrap",
                table { class: "procs", "data-t": "procs",
                    thead { tr {
                        {head("PID", By::Pid)}
                        {head("Name", By::Name)}
                        if all.get() { th { "GPU" } }
                        th { "User" }
                        th { "Type" }
                        {head("VRAM", By::Mem)}
                        {head("SM", By::Sm)}
                        if full { th { "Mem" } th { "Enc" } th { "Dec" } th { "Command" } th {} }
                    } }
                    tbody {
                        for r in list.get() {
                            tr { key: "{r.gpu}-{r.p.pid}",
                                td { class: "mono", "{r.p.pid}" }
                                td { b { "{r.p.name}" } }
                                if all.get() { td { class: "mono", "{r.gpu}" } }
                                td { "{r.p.user}" }
                                td { span { class: "chip small", title: "C compute, G graphics", "{r.p.kind}" } }
                                td { class: "mono num", {model::opt(r.p.mem, model::mib)} }
                                td { class: "num", Pct { v: r.p.sm } }
                                if full {
                                    td { class: "num", Pct { v: r.p.mem_util } }
                                    td { class: "num", Pct { v: r.p.enc } }
                                    td { class: "num", Pct { v: r.p.dec } }
                                    td { class: "cmd mono", title: "{r.p.cmd}", "{r.p.cmd}" }
                                    td { button { class: "link-btn danger", "data-t": "end-{r.p.pid}",
                                        onclick: { let r = r.clone(); move |_| ending.set(Some(r.clone())) }, "End" } }
                                }
                            }
                        }
                    }
                }
            }
        }
        Confirm {
            open: ending.with(Option::is_some),
            title: "End this process?",
            message: ending.with(|r| r.as_ref().map(|r| format!("{} (pid {}) will be asked to stop. Unsaved work in it may be lost.", r.p.name, r.p.pid)).unwrap_or_default()),
            confirm_label: "End process",
            danger: true,
            onconfirm: move |_| {
                if let Some(r) = ending.get() {
                    match crate::tune::terminate(r.p.pid, &r.p.cmd) {
                        Ok(()) => _ = toast(format!("Asked {} to stop", r.p.name), Tone::Success),
                        Err(e) => _ = toast(format!("Could not end {}: {e}", r.p.name), Tone::Error),
                    }
                }
                ending.set(None);
            },
            oncancel: move |_| ending.set(None),
        }
    }
}

/// A share as a small bar and its number.
#[component]
fn Pct(v: Option<u32>) -> View {
    rsx! {
        span { class: "pct",
            i { style: "width: {v.unwrap_or(0).min(100)}%" }
            {model::opt(v, |v| format!("{v}%"))}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Sample;

    fn s(procs: Vec<Proc>) -> Sample {
        Sample { procs, ..Default::default() }
    }

    fn p(pid: u32, name: &str, mem: u64, sm: u32) -> Proc {
        Proc { pid, name: name.into(), cmd: format!("/bin/{name}"), user: "ada".into(), mem: Some(mem), sm: Some(sm), ..Default::default() }
    }

    #[test]
    fn rows_filter_sort_and_span_gpus() {
        let now = [s(vec![p(10, "Xorg", 100, 1), p(11, "blender", 900, 80)]), s(vec![p(20, "python3", 500, 99)])];
        let pids = |v: Vec<Row>| v.into_iter().map(|r| r.p.pid).collect::<Vec<_>>();
        assert_eq!(pids(rows(&now, 0, false, "", By::Mem, 10)), [11, 10]);
        assert_eq!(pids(rows(&now, 0, true, "", By::Sm, 10)), [20, 11, 10]);
        assert_eq!(pids(rows(&now, 0, true, "PYTH", By::Mem, 10)), [20], "by name, any case");
        assert_eq!(pids(rows(&now, 0, true, "10", By::Mem, 10)), [10], "by pid");
        assert_eq!(pids(rows(&now, 1, false, "", By::Name, 10)), [20]);
        assert_eq!(pids(rows(&now, 0, true, "", By::Pid, 2)), [10, 11], "a limit");
        assert_eq!(rows(&now, 0, true, "", By::Pid, 10)[2].gpu, 1);
    }
}
