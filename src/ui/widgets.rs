//! The pieces every page is built from: a gauge, a meter, a live chart,
//! a key–value list. Drawn in SVG and CSS, coloured by `--c-*` tokens.
use crate::live::{ARCHIVE, hist};
use crate::model::History;
use crate::model::{M, nice_max, path, stats};
use aio::ui::prelude::*;

/// A tone for a share of a limit: calm, warm, hot.
pub fn tone(pct: f64, warn: f64, bad: f64) -> &'static str {
    match pct {
        p if p >= bad => "bad",
        p if p >= warn => "warn",
        _ => "ok",
    }
}

/// A ¾ ring gauge: `value` 0–100 fills it.
#[component]
pub fn Gauge(
    label: &'static str,
    value: Prop<f64>,
    text: Prop<String>,
    #[props(default)] sub: Prop<String>,
    #[props(default)] tone: Prop<&'static str>,
) -> View {
    rsx! {
        div { class: "gauge t-{tone}", "data-t": "gauge-{label}",
            svg { view_box: "0 0 120 120", role: "img", "aria-label": "{label} {text}",
                circle { class: "track", cx: "60", cy: "60", r: "50", "pathLength": "100",
                    "stroke-dasharray": "75 100", transform: "rotate(135 60 60)" }
                circle { class: "fill", cx: "60", cy: "60", r: "50", "pathLength": "100",
                    "stroke-dasharray": "{value.get().clamp(0.0, 100.0) * 0.75:.2} 100", transform: "rotate(135 60 60)" }
            }
            div { class: "gauge-text",
                strong { "{text}" }
                small { "{label}" }
            }
            if !sub.with(String::is_empty) {
                div { class: "gauge-sub", "{sub}" }
            }
        }
    }
}

/// A labelled bar: `value` 0–100, an optional mark (a limit) on it.
#[component]
pub fn Meter(
    label: Prop<String>,
    value: Prop<f64>,
    text: Prop<String>,
    #[props(default)] mark: Prop<Option<f64>>,
    #[props(default)] tone: Prop<&'static str>,
) -> View {
    rsx! {
        div { class: "meter t-{tone}",
            div { class: "meter-head", span { "{label}" } b { "{text}" } }
            div { class: "meter-bar",
                i { style: "width: {value.get().clamp(0.0, 100.0):.2}%" }
                if mark.get().is_some() {
                    u { style: "left: {mark.get().unwrap_or(0.0).clamp(0.0, 100.0):.2}%" }
                }
            }
        }
    }
}

/// A big number with its name and a line under it.
#[component]
pub fn Stat(label: &'static str, value: Prop<String>, #[props(default)] sub: Prop<String>) -> View {
    rsx! {
        div { class: "stat", "data-t": "stat-{label}",
            small { "{label}" }
            strong { "{value}" }
            if !sub.with(String::is_empty) {
                span { "{sub}" }
            }
        }
    }
}

/// Rows of name and value.
#[component]
pub fn Kv(rows: Prop<Vec<(&'static str, String)>>) -> View {
    rsx! {
        dl { class: "kv",
            for (k, v) in rows.get() {
                div { key: "{k}", dt { "{k}" } dd { title: "{v}", "{v}" } }
            }
        }
    }
}

/// A titled panel.
#[component]
pub fn Panel(title: &'static str, #[props(default)] extra: Option<View>, children: View) -> View {
    rsx! {
        section { class: "panel",
            header { h3 { "{title}" } {extra} }
            {children}
        }
    }
}

/// One series of a chart: a metric, its name and its colour token.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub m: M,
    pub label: &'static str,
    pub color: &'static str,
    /// Another GPU than the chart's (a chart comparing GPUs).
    pub gpu: Option<u32>,
}

pub const fn line(m: M, label: &'static str, color: &'static str) -> Line {
    Line { m, label, color, gpu: None }
}

/// A value from the live history of GPU `g`, or from the saved one shown.
fn src<T>(archive: bool, g: u32, f: impl FnOnce(&History) -> T) -> Option<T> {
    if archive { Some(ARCHIVE.with(f)) } else { hist(g, f) }
}

const W: f32 = 1000.0;
const H: f32 = 200.0;

fn last(v: &[f32]) -> Option<f32> {
    v.iter().rev().copied().find(|x| x.is_finite())
}

fn fmt(v: f32, digits: usize, unit: &str) -> String {
    format!("{v:.digits$}{unit}")
}

/// An axis label: at most one decimal, none on whole numbers ("200 W", "23.9 GiB").
fn axis(v: f32, digits: usize, unit: &str) -> String {
    fmt(v, if (v - v.round()).abs() < 0.05 { 0 } else { digits.min(1) }, unit)
}

/// °C as °F.
fn to_f(c: f32) -> f32 {
    c * 9.0 / 5.0 + 32.0
}

/// Metric `m`'s series, in °F when `fahrenheit` (a temperature chart's).
fn vals(h: &History, m: M, fahrenheit: bool) -> std::borrow::Cow<'_, [f32]> {
    match fahrenheit {
        true => h.col(m).iter().map(|c| to_f(*c)).collect(),
        false => h.col(m).into(),
    }
}

/// A live chart of GPU `g`'s history: every line, its now/min/avg/max, a
/// scale that fits (or `top`), dashed `marks` (limits) and a crosshair.
#[component]
pub fn Chart(
    g: u32,
    title: &'static str,
    lines: Vec<Line>,
    unit: &'static str,
    #[props(default)] top: Option<f32>,
    #[props(default)] marks: Prop<Vec<(f32, String)>>,
    #[props(default)] digits: usize,
    #[props(default = 170)] height: u32,
    /// Draw the saved history (`live::ARCHIVE`) instead of the live one.
    #[props(default)] archive: bool,
) -> View {
    // A temperature chart follows the person's unit; its values and marks come in °C.
    let temp = lines.iter().all(|l| l.m == M::Temp);
    let f = move || temp && super::fahrenheit();
    let unit_now = move || if f() { "°F" } else { unit };
    let hover = signal(|| None::<f64>);
    let width = signal(|| 1.0f64);
    let marks = memo(move || marks.get().into_iter().map(|(v, l)| (if f() { to_f(v) } else { v }, l)).collect::<Vec<_>>());
    let ls = lines.clone();
    let scale = memo(move || {
        top.unwrap_or_else(|| {
            let peak = ls.iter().filter_map(|l| src(archive, l.gpu.unwrap_or(g), |h| stats(&vals(h, l.m, f())).map(|s| s.2)).flatten()).fold(0.0, f32::max);
            let mark = marks.with(|m| m.iter().map(|m| m.0).fold(0.0, f32::max));
            nice_max(peak.max(mark))
        })
    });
    let n = memo(move || src(archive, g, |h| h.len()).unwrap_or(0));
    let at = memo(move || hover.get().map(|f| ((f * (n.get().max(1) - 1) as f64).round() as usize).min(n.get().saturating_sub(1))));
    let span_s = memo(move || {
        src(archive, g, |h| match (h.t.first(), h.t.last()) {
            (Some(a), Some(b)) => (b - a) / 1000,
            _ => 0,
        })
        .unwrap_or(0)
    });
    let legend = lines.clone();
    let tip = lines.clone();
    rsx! {
        section { class: "panel chart", "data-t": "chart-{title}",
            header {
                h3 { "{title}" }
                div { class: "legend",
                    for l in legend.clone() {
                        div { key: "{l.label}", class: "lg", style: "--c: var({l.color})",
                            i {}
                            span { "{l.label}" }
                            b { {src(archive, l.gpu.unwrap_or(g), |h| last(&vals(h, l.m, f())).map(|v| fmt(v, digits, unit_now()))).flatten().unwrap_or("—".into())} }
                            small { {src(archive, l.gpu.unwrap_or(g), |h| stats(&vals(h, l.m, f())).map(|(lo, av, hi)| format!("{} · {} · {}", fmt(lo, digits, ""), fmt(av, digits, ""), fmt(hi, digits, "")))).flatten().unwrap_or_default()} }
                        }
                    }
                }
            }
            div { class: "plot", style: "height: {height}px",
                div { class: "axis-y",
                    span { {axis(scale.get(), digits, unit_now())} }
                    span { {axis(scale.get() / 2.0, digits, unit_now())} }
                    span { "0" }
                }
                div { class: "canvas",
                    svg { view_box: "0 0 {W} {H}", "preserveAspectRatio": "none", "aria-hidden": "true",
                        for y in [0.25f32, 0.5, 0.75] {
                            line { key: "{y}", class: "grid", x1: "0", x2: "{W}", y1: "{H * y}", y2: "{H * y}" }
                        }
                        for (i, l) in lines.clone().into_iter().enumerate() {
                            g { key: "{l.label}", style: "--c: var({l.color})",
                                if i == 0 {
                                    path { class: "area", d: {src(archive, l.gpu.unwrap_or(g), |h| path(&vals(h, l.m, f()), scale.get(), W, H, true)).unwrap_or_default()} }
                                }
                                path { class: "stroke", d: {src(archive, l.gpu.unwrap_or(g), |h| path(&vals(h, l.m, f()), scale.get(), W, H, false)).unwrap_or_default()} }
                            }
                        }
                        for (k, (v, label)) in marks.get().into_iter().enumerate() {
                            g { key: "{k}",
                                line { class: "mark", x1: "0", x2: "{W}", y1: "{H - (v / scale.get()).clamp(0.0, 1.0) * H}", y2: "{H - (v / scale.get()).clamp(0.0, 1.0) * H}" }
                                title { "{label}" }
                            }
                        }
                    }
                    for (k, (v, label)) in marks.get().into_iter().enumerate() {
                        span { key: "{k}", class: if k % 2 == 1 { "mark-label alt" } else { "mark-label" }, style: "top: {(1.0 - (v / scale.get()).clamp(0.0, 1.0)) * 100.0}%", "{label}" }
                    }
                    if hover.get().is_some() {
                        div { class: "cross", style: "left: {hover.get().unwrap_or(0.0) * 100.0}%",
                            div { class: if hover.get().unwrap_or(0.0) > 0.6 { "tip left" } else { "tip" },
                                small { {at.get().and_then(|i| src(archive, g, |h| h.t.last().zip(h.t.get(i)).map(|(b, a)| format!("{} ago", crate::model::ago((b - a) / 1000)))).flatten()).unwrap_or_default()} }
                                for l in tip.clone() {
                                    div { key: "{l.label}", style: "--c: var({l.color})",
                                        i {}
                                        span { "{l.label}" }
                                        b { {at.get().and_then(|i| src(archive, l.gpu.unwrap_or(g), |h| vals(h, l.m, f()).get(i).copied()).flatten()).filter(|v| v.is_finite()).map(|v| fmt(v, digits, unit_now())).unwrap_or("—".into())} }
                                    }
                                }
                            }
                        }
                    }
                    div { class: "hit",
                        onresize: move |e| width.set(e.get_border_box_size().map_or(1.0, |s| s.width.max(1.0))),
                        onpointermove: move |e| hover.set(Some((e.element_coordinates().x / width.get()).clamp(0.0, 1.0))),
                        onpointerleave: move |_| hover.set(None),
                    }
                }
            }
            div { class: "axis-x",
                span { "−{crate::model::ago(span_s.get())}" }
                span { "now" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn axis_labels_drop_a_needless_decimal() {
        assert_eq!(super::axis(200.0, 1, " W"), "200 W");
        assert_eq!(super::axis(23.89, 2, " GiB"), "23.9 GiB");
        assert_eq!(super::axis(50.0, 0, "%"), "50%");
        assert_eq!(super::axis(11.94, 2, " GiB"), "11.9 GiB");
    }
}
